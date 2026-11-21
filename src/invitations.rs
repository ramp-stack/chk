use air::{DefaultResolver, Location, Resolver, Secret};
use air::inbox::{Inbox, RequestType};
use air::names::secp256k1::SecretKey;
use air_server::Client;
use futures::{StreamExt, future::BoxFuture, stream::FuturesUnordered};
use prism::{
    air::{Air, Contract, Id, Instance, Name},
    drawable::{Drawable, Instruction, LayoutTree, Offset, Rect},
    events::{DynEvent, ListenCallback, ListenFuture},
};

use std::{
    any::Any, cell::RefCell, collections::{HashSet, VecDeque}, rc::{Rc, Weak},
    future::poll_fn, task::{Poll, Waker},
    sync::Arc, time::Duration,
};

use crate::{Action, Context, Theme};
use crate::blocking::Block;

type InvitationParser<T> = Rc<dyn Fn(&str) -> Option<T>>;
type InvitationAction<T> = Rc<dyn Fn(&mut Context, T) -> Action>;

#[derive(Clone)]
pub struct Invitations<T> {
    url: Rc<dyn Fn(T) -> String>,
    parse: InvitationParser<T>,
    on_open: InvitationAction<T>,
    inbox: Rc<RefCell<InvitationInbox<T>>>,
}

impl<T> std::fmt::Debug for Invitations<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invitations").finish_non_exhaustive()
    }
}

impl<T: Clone + std::fmt::Debug + 'static> Invitations<T> {
    pub fn new(
        url: impl Fn(T) -> String + 'static, parse: impl Fn(&str) -> Option<T> + 'static,
        on_open: impl Fn(&mut Context, T) -> Action + 'static,
    ) -> Self {
        Self {
            url: Rc::new(url), parse: Rc::new(parse), on_open: Rc::new(on_open),
            inbox: Rc::new(RefCell::new(InvitationInbox {
                queue: VecDeque::new(), pending: HashSet::new(), waiters: Vec::new(),
            })),
        }
    }

    pub fn url(&self, payload: T) -> String {(self.url)(payload)}
    pub fn parse_invite(&self, input: &str) -> Option<T> {(self.parse)(input.trim())}
    pub fn share_action(&self, payload: T) -> Action {Action::share(&self.url(payload))}

    pub fn receive(&self, url: &str) -> bool {
        let url = url.trim();
        let Some(payload) = self.parse_invite(url) else {return false;};
        let mut inbox = self.inbox.borrow_mut();
        if inbox.pending.contains(url) {return true;}
        if inbox.queue.len() == 16 {return false;}
        inbox.queue.push_back((url.to_owned(), payload));
        inbox.pending.insert(url.to_owned());
        let waiters = std::mem::take(&mut inbox.waiters);
        drop(inbox);
        for waiter in waiters.into_iter().filter_map(|waiter| waiter.upgrade()) {
            let waker = waiter.borrow_mut().take();
            if let Some(waker) = waker {waker.wake();}
        }
        true
    }

    pub fn attach(&self, ctx: &Context) -> bool {
        let invitations = self.clone();
        ctx.hardware.listen_app_links(move |url| invitations.receive(url))
    }

    pub fn mailbox(token: Id) -> Secret {
        let key = SecretKey::from_array(*Id::hash(&("CHK.Invitation.Mailbox.v1", token))).unwrap();
        serde_json::from_value(serde_json::json!({
            "name": key.public_key().to_string(), "temporary": key, "path": [],
        })).unwrap()
    }

    pub async fn publish<C: Contract>(mut instance: Instance<C>, publisher: Name, token: Id) {
        while instance.confirmed().is_none() {instance.next().await;}
        let mailbox = Invitations::<T>::mailbox(token);
        instance.share(mailbox.name());
        let client = Invitations::<T>::connect().await;
        let id = instance.id();
        Invitations::<T>::discover::<C>(client, publisher, mailbox,
            move |location| Id::hash(location) == id).await;
    }

    pub async fn receive_contract<C: Contract>(air: Air, sender: Name, token: Id, id: Id) -> Instance<C> {
        if let Some(instance) = air.instances::<C>().list().remove(&id) {return instance;}
        let delivery = async {
            let client = Invitations::<T>::connect().await;
            Invitations::<T>::receive_from::<C>(air.clone(), client, sender,
                Invitations::<T>::mailbox(token), move |location| Id::hash(location) == id).await
        };
        tokio::select! {
            instance = Invitations::<T>::observed::<C>(&air, id) => instance,
            instance = delivery => instance,
        }
    }

    pub async fn connect() -> Arc<Client> {
        let identity = DefaultResolver::default().resolve(Name::orange_me(), None).await;
        let mut delay = Duration::from_millis(250);
        loop {
            match Client::new((*identity).clone(), "wss").await {
                Ok(client) => return Arc::new(client),
                Err(error) => log::warn!("Shared invitation connection failed: {error}"),
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(10));
        }
    }

    pub async fn receive_from<C: Contract>(
        air: Air, client: Arc<Client>, sender: Name, mailbox: Secret,
        accepts: impl Fn(&Location) -> bool + Send + 'static,
    ) -> Instance<C> {
        let location = Invitations::<T>::discover::<C>(
            client.clone(), sender, mailbox.clone(), accepts,
        ).await;
        let delivery = async {
            Invitations::<T>::relay(client, mailbox, air.me(), location).await;
            std::future::pending::<()>().await;
        };
        tokio::select! {
            instance = Invitations::<T>::observed::<C>(&air, Id::hash(&location)) => instance,
            _ = delivery => unreachable!("Delivery waits for the received contract"),
        }
    }

    async fn observed<C: Contract>(air: &Air, id: Id) -> Instance<C> {
        let mut instances = air.instances::<C>();
        loop {
            if let Some(instance) = instances.list().remove(&id) {return instance;}
            instances.next().await;
        }
    }

    async fn discover<C: Contract>(
        client: Arc<Client>, sender: Name, mailbox: Secret,
        accepts: impl Fn(&Location) -> bool + Send + 'static,
    ) -> Location {
        let mut resolver = DefaultResolver::default();
        let mut inbox = Inbox::new(mailbox.clone()).unwrap();
        inbox.process_notification(&mut resolver, sender).await;
        let route = RequestType::Channel(sender);
        let request = inbox.requests().remove(&route).unwrap();
        let mut responses = client.send(request).await;
        let mut seen = HashSet::new();
        let mut candidates: FuturesUnordered<BoxFuture<'static, Option<Location>>> =
            FuturesUnordered::new();
        loop {
            tokio::select! {
                response = responses.recv(), if candidates.len() < 8 => {
                    let response = response.expect("Shared invitation discovery transport stopped");
                    if let Some((_, location)) = inbox.response(&mut resolver, route, response).await
                        && location.server == Name::orange_me()
                        && location.contract == C::id() && accepts(&location) && seen.insert(location)
                    {
                        candidates.push(Box::pin(Invitations::<T>::authenticate::<C>(
                            client.clone(), mailbox.clone(), location,
                        )));
                    }
                    if let Some(request) = inbox.requests().remove(&route) {
                        responses = client.send(request).await;
                    }
                }
                candidate = candidates.next(), if !candidates.is_empty() => {
                    if let Some(Some(location)) = candidate {return location;}
                }
            }
        }
    }

    async fn authenticate<C: Contract>(
        client: Arc<Client>, mailbox: Secret, location: Location,
    ) -> Option<Location> {
        let mut instance = air::Instance::<C>::receive(mailbox, location).unwrap();
        let responses = client.send(instance.start()).await;
        let response = responses.recv().await.expect("Shared invitation verification transport stopped");
        instance.response(&mut DefaultResolver::default(), response).await;
        // Publishers confirm initialization before advertising a location; an empty first record is invalid.
        instance.confirmed().is_some().then_some(location)
    }

    async fn relay(client: Arc<Client>, mailbox: Secret, recipient: Name, location: Location) {
        let mut resolver = DefaultResolver::default();
        let mut inbox = Inbox::new(mailbox).unwrap();
        inbox.send(&mut resolver, recipient, location).await;
        let mut pending = FuturesUnordered::new();
        loop {
            for (route, request) in inbox.requests().into_iter().filter(|(route, _)| {
                matches!(route, RequestType::Channel(name) | RequestType::Notifying(name)
                    if *name == recipient)
            }) {
                let client = client.clone();
                pending.push(async move {
                    let responses = client.send(request).await;
                    let response = responses.recv().await.expect("Shared invitation relay transport stopped");
                    (route, response)
                });
            }
            let Some((route, response)) = pending.next().await else {return;};
            inbox.response(&mut resolver, route, response).await;
        }
    }
}

#[derive(Clone)]
pub struct InvitationLinks<T> {
    inner: Box<dyn Drawable>,
    theme: Theme,
    on_open: InvitationAction<T>,
    inbox: Rc<RefCell<InvitationInbox<T>>>,
}

impl<T> InvitationLinks<T> {
    pub fn new(inner: impl Drawable, theme: Theme, invitations: Invitations<T>) -> Self {
        Self {
            inner: Box::new(inner), theme, on_open: invitations.on_open, inbox: invitations.inbox,
        }
    }
}

impl<T> std::fmt::Debug for InvitationLinks<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InvitationLinks").field("inner", &self.inner).finish_non_exhaustive()
    }
}

impl<T: Clone + std::fmt::Debug + 'static> Drawable for InvitationLinks<T> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn draw(&self, layout: &LayoutTree, offset: Offset, bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            let mut inner = self.inner.as_mut().changed();
            let waiter = Rc::new(RefCell::new(None::<Waker>));
            poll_fn(|cx| {
                let mut inbox = self.inbox.borrow_mut();
                if let Some((url, payload)) = inbox.queue.pop_front() {
                    inbox.pending.remove(&url);
                    return Poll::Ready(Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        let target = target.downcast_mut::<Self>().unwrap();
                        let action = (target.on_open)(ctx, payload);
                        (action.get())(ctx, &target.theme);
                    }) as ListenCallback);
                }
                *waiter.borrow_mut() = Some(cx.waker().clone());
                inbox.waiters.retain(|waiter| waiter.strong_count() > 0);
                if !inbox.waiters.iter().any(|existing| existing.ptr_eq(&Rc::downgrade(&waiter))) {
                    inbox.waiters.push(Rc::downgrade(&waiter));
                }
                drop(inbox);
                inner.as_mut().poll(cx).map(|callback| {
                    Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        let target = target.downcast_mut::<Self>().unwrap();
                        callback(target.inner.as_mut().as_any_mut(), ctx);
                    }) as ListenCallback
                })
            }).await
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContactInvitations {
    invitations: Option<Invitations<Name>>,
}

impl ContactInvitations {
    pub fn new(invitations: Invitations<Name>) -> Self {Self {invitations: Some(invitations)}}

    pub fn contact_url(&self, name: Name) -> String {
        self.invitations.as_ref()
            .map_or_else(|| name.to_string(), |invitations| invitations.url(name))
    }

    pub fn selected_recipients(keys: &[String]) -> Result<Vec<Name>, &'static str> {
        if keys.is_empty() {return Err("Choose at least one contact.");}
        let mut recipients = Vec::new();
        let mut seen = HashSet::new();
        for key in keys {
            let name = key.parse::<Name>().map_err(|_| {
                "One of the selected contacts is invalid. Choose your contacts again."
            })?;
            if seen.insert(name) {recipients.push(name);}
        }
        Ok(recipients)
    }

    pub fn parse_contact(&self, value: &str) -> Option<Name> {
        match &self.invitations {
            Some(invitations) => invitations.parse_invite(value)
                .or_else(|| value.trim().parse().ok()),
            None => value.trim().parse().ok(),
        }
    }

    pub fn validate_contact(&self, ctx: &mut Context, value: &str, excluded: &[Name], allow_self: bool) -> Result<Name, &'static str> {
        let name = self.parse_contact(value).ok_or("Enter a valid AirName or contact link.")?;
        if !allow_self && name == ctx.air.me() {return Err("You cannot add yourself as a contact.");}
        if excluded.contains(&name) {return Err("Already in this group.");}
        if Block::am_i_blocked(ctx, name) {
            return Err("This user blocked you. You cannot add them as a contact.");
        }
        Ok(name)
    }
}

struct InvitationInbox<T> {
    queue: VecDeque<(String, T)>,
    pending: HashSet<String>,
    waiters: Vec<Weak<RefCell<Option<Waker>>>>,
}
