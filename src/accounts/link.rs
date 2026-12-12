use air::{DefaultResolver, Response, Secret};
use air::names::secp256k1::{PublicKey, SecretKey};
use prism::air::{Air, Instance, Name};
use prism::events::{ChildEvent, Event};
use prism::service::Service;
use ptsd::navigation::NavigationEvent;

use std::{cell::RefCell, fmt, rc::Rc};

use crate::design_system::{Header, PageCallbacks, PageLifecycle};
use crate::{
    Action, Bumper, Context, Display, FormComplete, Input, Item,
    NavFn, Offset, Page, PageType, Theme, Watcher,
};
use super::{AccountEvent, ProfileVisibility};

mod protocol;
use protocol::{Code, Offer, Session, SessionAction};

#[derive(Clone)]
pub struct DeviceLink(Rc<RefCell<LinkState>>);

impl DeviceLink {
    pub fn error(message: &str) -> PageType {
        PageType::display("Unable to link device", vec![Display::instructions(message)],
            None, Bumper::Done, Offset::Center)
    }

    pub fn show(ctx: &mut Context, visibility: ProfileVisibility, app: String) -> Page {
        let Some(secret) = ctx.air.root_secret() else {
            return Page::from(DeviceLink::error(
                "This profile's credentials are unavailable on this device.",
            ));
        };
        let air = ctx.air.clone();
        let offer = Offer::new(app.clone());
        let location = air::Instance::<Session>::generate_location(&secret, &offer).unwrap();
        let code = Code {key: location.key, instance: location.instance};
        air.instances::<Session>().create(offer);
        DeviceLink(Rc::new(RefCell::new(LinkState::new(
            ctx, air, code, app, LinkRole::Source {secret, visibility},
        )))).page()
    }

    pub fn scan(app: String, theme: &Theme) -> Page {
        let theme = theme.clone();
        let on_find = Box::new(move |ctx: &mut Context, value: String| {
            match Code::parse(&value) {
                Ok(code) => ctx.emit(LinkOpened(DeviceLink(Rc::new(RefCell::new(LinkState::new(
                    ctx, ctx.air.clone(), code, app.clone(), LinkRole::Receiver(SecretKey::new()),
                )))))),
                Err(message) => {
                    let app = app.clone();
                    let retry = Action::custom(move |ctx: &mut Context, theme: &Theme| {
                        FormComplete::Replace(DeviceLink::scan(app.clone(), theme)).run(ctx, theme);
                    });
                    FormComplete::Replace(Page::from(PageType::display(
                        "Unable to link device", vec![Display::instructions(&message)], None,
                        Bumper::custom("Scan again", retry), Offset::Center,
                    ))).run(ctx, &theme);
                }
            }
        });
        Page::from(PageType::content("Link to device", vec![Item::Input(Input::qr_code_scanner(
            "Scan the Link to device code shown in My Profile on your other device.", None, on_find,
        ))], None, Bumper::None, Offset::Center))
    }

    pub fn active(&self) -> bool {
        let state = self.0.borrow();
        !state.cancelled && !state.imported
    }

    pub fn owner(&self) -> Name {self.0.borrow().owner}
    pub fn same(&self, other: &DeviceLink) -> bool {Rc::ptr_eq(&self.0, &other.0)}
    pub fn receiving(&self) -> bool {matches!(self.0.borrow().role, LinkRole::Receiver(_))}

    pub fn cancel(&self) {
        let mut state = self.0.borrow_mut();
        if state.cancelled {return;}
        state.cancelled = true;
        if let LinkRole::Receiver(key) = &state.role {
            state.air.shutdown::<LinkDiscovery>(
                &(state.code.clone(), state.app.clone(), key.public_key()),
            );
        }
        if !state.imported && let Some(mut session) = state.session()
            && (matches!(state.role, LinkRole::Source {..}) || session.confirmed().is_some()) {
            let pending = session.pending();
            let cancel = !pending.completed && !pending.cancelled
                && (pending.source == state.owner
                    || pending.recipient.is_some_and(|(name, _)| name == state.owner));
            drop(pending);
            if cancel {session.send(SessionAction::Cancel);}
        }
    }

    pub fn credentials(&self, ctx: &Context) -> Result<(Secret, ProfileVisibility), String> {
        let state = self.0.borrow();
        if state.cancelled || state.imported || state.owner != ctx.air.me() {
            return Err("This device link is no longer active.".into());
        }
        let LinkRole::Receiver(key) = &state.role else {
            return Err("Only the receiving device can import this profile.".into());
        };
        let session = state.session().ok_or("The linking session is unavailable.")?;
        let session = session.confirmed().ok_or("The linking session is not ready yet.")?;
        if !state.code.validate_session(&session, &state.app) {
            return Err("This device link is no longer active. Show a new code.".into());
        }
        session.credentials(state.code.id(), state.owner, key)?
            .ok_or_else(|| "The profile is still being transferred.".into())
    }

    pub fn imported(&self) {
        let mut state = self.0.borrow_mut();
        state.imported = true;
        if let Some(mut session) = state.session() {session.send(SessionAction::Complete);}
    }

    pub fn page(&self) -> Page {
        Page::watching(self.clone(), |ctx: &mut Context, theme: &Theme, link: DeviceLink| {
            let lifecycle = (!link.receiving()).then(|| {
                let link = link.clone();
                Box::new(move |
                    _: &mut Context, _: &Theme, _: Option<NavFn>, _: usize,
                | -> PageCallbacks {
                    let link = link.clone();
                    let on_show = Box::new(move |ctx: &mut Context| {
                        if !link.active() || link.owner() != ctx.air.me() {return;}
                        if link.0.borrow().session().is_some_and(|session| {
                            session.confirmed().is_some_and(|session| session.completed)
                        }) {
                            ctx.emit(NavigationEvent::Pop);
                            return;
                        }
                        ctx.emit(LinkOpened(link.clone()));
                    });
                    (None, Some(on_show), None)
                }) as Box<dyn PageLifecycle>
            });
            link.view(ctx, theme, lifecycle)
        })
    }

    pub fn loading_page(theme: &Theme) -> PageType {
        let mut items = Vec::new();
        if theme.image("device-linking").is_some() {
            items.push(Item::Display(Display::image("device-linking", 280.0)));
        }
        items.push(Item::Display(Display::instructions("Linking profile...")));
        PageType::Content {
            header: Header::home("Link to device", None), items,
            bumper: Bumper::None, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn view(&self, ctx: &mut Context, theme: &Theme, lifecycle: Option<Box<dyn PageLifecycle>>) -> PageType {
        let (title, items, bumper) = 'content: {
            let state = self.0.borrow();
            if state.cancelled || state.owner != ctx.air.me() {
                break 'content ("Link to device", vec![
                    Display::instructions("This device link was cancelled."),
                ], Bumper::Done);
            }
            let mut session = state.session();
            let confirmed = session.as_ref().and_then(Instance::confirmed);
            if let Some(session) = &confirmed
                && (!session.completed || matches!(state.role, LinkRole::Receiver(_)))
                && !state.code.validate_session(session, &state.app) {
                break 'content ("Unable to link device", vec![Display::instructions(
                    "This linking request is no longer valid. Show a new code.",
                )], Bumper::Done);
            }
            let recipient = confirmed.as_deref().and_then(|session| session.recipient);
            let completed = confirmed.as_ref().is_some_and(|session| session.completed);
            if let LinkRole::Receiver(key) = &state.role {
                if recipient.is_some_and(|(name, _)| name != state.owner) {
                    break 'content ("Unable to link device", vec![Display::instructions(
                        "Another device is already linking. Show a new code and try again.",
                    )], Bumper::Done);
                }
                if let Some(session) = &confirmed {
                    match session.credentials(state.code.id(), state.owner, key) {
                        Ok(Some(_)) => ctx.emit(AccountEvent::Import(self.clone())),
                        Ok(None) => {}
                        Err(message) => break 'content ("Unable to link device", vec![
                            Display::instructions(&message),
                        ], Bumper::Done),
                    }
                }
                return DeviceLink::loading_page(theme);
            }
            drop(confirmed);
            if !completed && let Some((_, key)) = recipient
                && let LinkRole::Source {secret, visibility} = &state.role
                && let Some(session) = &mut session && session.pending().credentials.is_none() {
                let payload = serde_json::to_vec(&(state.code.id(), secret, visibility)).unwrap();
                session.send(SessionAction::Deliver(key.encrypt(payload)));
            }
            ("Link to device", vec![Display::qr_code(
                &state.code.encode(), "Scan to link your profile.",
            )], Bumper::None)
        };
        PageType::Content {
            header: Header::stack(title, None), items: items.into_iter().map(Item::Display).collect(),
            bumper, offset: Offset::Center, lifecycle,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}

impl fmt::Debug for DeviceLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.write_str("DeviceLink")}
}

impl Watcher for DeviceLink {
    type Output = DeviceLink;
    async fn next(&mut self) -> Option<()> {
        let (mut sessions, id) = {
            let state = self.0.borrow();
            if state.cancelled || state.imported {return None;}
            (state.air.instances::<Session>(), state.code.id())
        };
        if let Some(mut session) = sessions.list().remove(&id) {
            // Linking needs the first confirmation, before coalesced snapshots are published.
            session.next().await;
            return Some(());
        }
        loop {
            if sessions.next().await.id() == id {return Some(());}
        }
    }
    fn get(&mut self, _: &mut Context) -> DeviceLink {self.clone()}
}

#[derive(Clone, Debug)]
pub struct LinkOpened(pub DeviceLink);
impl Event for LinkOpened {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, LinkOpened>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

enum LinkRole {
    Source {secret: Secret, visibility: ProfileVisibility},
    Receiver(SecretKey),
}

struct LinkState {
    owner: Name,
    air: Air,
    code: Code,
    app: String,
    role: LinkRole,
    cancelled: bool,
    imported: bool,
}
impl LinkState {
    pub fn new(ctx: &Context, air: Air, code: Code, app: String, role: LinkRole) -> LinkState {
        if let LinkRole::Receiver(key) = &role {
            air.start::<LinkDiscovery>((code.clone(), app.clone(), key.public_key()));
        }
        LinkState {
            owner: ctx.air.me(), air, code, app, role, cancelled: false, imported: false,
        }
    }
    pub fn session(&self) -> Option<Instance<Session>> {
        self.air.instances::<Session>().list().remove(&self.code.id())
    }
}

struct LinkDiscovery;
impl Service for LinkDiscovery {
    type Init = (Code, String, PublicKey);
    type Predicate = ();

    async fn init(air: Air, (code, app, key): (Code, String, PublicKey)) -> LinkDiscovery {
        let client = crate::ContractDelivery::connect().await;
        let sender = Secret::new();
        let location = code.location();
        let mut verification = air::Instance::<Session>::receive(sender.clone(), location).unwrap();
        let responses = client.send(verification.start()).await;
        loop {
            let response = responses.recv().await.expect("Device link verification transport stopped");
            // A code can be scanned before its source has finished publishing the session.
            if matches!(response, Response::Read(_, None)) {continue;}
            verification.response(&mut DefaultResolver::default(), response).await;
            let Some(session) = verification.confirmed() else {return LinkDiscovery;};
            if !code.validate_session(session, &app) {return LinkDiscovery;}
            break;
        }
        drop(responses);
        let mut session = crate::ContractDelivery::receive_location::<Session>(
            air, client, sender, location,
        ).await;
        loop {
            if let Some(confirmed) = session.confirmed() {
                if !code.validate_session(&confirmed, &app) {return LinkDiscovery;}
                break;
            }
            session.next().await;
        }
        session.send(SessionAction::Join(key));
        LinkDiscovery
    }
    async fn predicate(&mut self) {std::future::pending().await}
    async fn handle(&mut self, _: ()) {}
}
