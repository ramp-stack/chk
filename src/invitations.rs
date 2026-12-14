pub use prism::service::ContractDelivery;
use prism::{
    air::Name,
    drawable::Drawable,
    events::{ListenCallback, ListenFuture},
};

use std::{
    cell::RefCell, collections::{HashSet, VecDeque}, rc::Rc,
};

use crate::{Action, Context, Theme, Watch};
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
                queue: VecDeque::new(), pending: HashSet::new(), changed: Watch::shared(()),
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
        inbox.changed.set(());
        true
    }

    pub fn attach(&self, ctx: &Context) -> bool {
        let invitations = self.clone();
        ctx.hardware.listen_app_links(move |url| invitations.receive(url))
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

impl<T: Clone + std::fmt::Debug + 'static> crate::Controller for InvitationLinks<T> {
    fn view(&self) -> &dyn Drawable {self.inner.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.inner.as_mut()}
    fn changed(&mut self) -> ListenFuture<'_, dyn crate::Controller> {
        Box::pin(async move {
            let inbox = self.inbox.clone();
            let received = async move {
                let mut changed = inbox.borrow().changed.clone();
                while inbox.borrow().queue.is_empty() {changed.next().await;}
                let mut inbox = inbox.borrow_mut();
                let (url, payload) = inbox.queue.pop_front().unwrap();
                inbox.pending.remove(&url);
                (url, payload)
            };
            tokio::select! {
                biased;
                (_, payload) = received => Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                    let target = target.downcast_mut::<InvitationLinks<T>>().unwrap();
                    ((target.on_open)(ctx, payload).get())(ctx, &target.theme);
                }) as ListenCallback<dyn crate::Controller>,
                callback = self.inner.as_mut().changed() => {
                    Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                        callback(target.downcast_mut::<InvitationLinks<T>>().unwrap().inner.as_mut().as_any_mut(), ctx);
                    }) as ListenCallback<dyn crate::Controller>
                }
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ContactInvitations {
    invitations: Option<Invitations<Name>>,
}

impl ContactInvitations {
    pub fn field(invitations: &ContactInvitations, input_id: uuid::Uuid, excluded: Vec<Name>, allow_self: bool) -> crate::FormItem {
        let invitations = invitations.clone();
        crate::FormItem {
            title: "New contact".into(),
            input: crate::Input::text(input_id, "AirName", None, false, None, Some(vec![
                crate::ActionItem::new_with_active(
                    crate::Action::Paste {id: input_id}, "Paste clipboard", "Pasted", crate::Icons::Paste,
                ),
                crate::ActionItem::new(
                    crate::Action::scan_qr("Scan an AirName QR code", input_id), "Scan QR code", crate::Icons::QrCode,
                ),
            ])),
            validation: Box::new(crate::InputValidation::new(move |ctx: &mut Context, value: String| {
                if value.trim().is_empty() {return crate::FormValidState::Invalid;}
                match invitations.validate_contact(ctx, &value, &excluded, allow_self) {
                    Ok(_) => crate::FormValidState::Valid,
                    Err(error) => crate::FormValidState::InvalidWithData(error.into()),
                }
            })),
        }
    }

    pub fn new(invitations: Invitations<Name>) -> Self {
        ContactInvitations {invitations: Some(invitations)}
    }

    pub fn contact_url(&self, name: Name) -> String {
        self.invitations.as_ref()
            .map_or_else(|| name.to_string(), |invitations| invitations.url(name))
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
    changed: Watch<()>,
}
