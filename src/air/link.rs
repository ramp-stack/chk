use air::{
    Contract, DefaultResolver, Id, Location, Metadata, Name, Response, Secret,
    live::{Air, Instance},
    names::secp256k1::{PublicKey, SecretKey},
};
use air_server::ContractDelivery;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, fmt, rc::Rc};

use crate::Context;
use super::profile::ProfileVisibility;

#[derive(Clone)]
pub struct DeviceLink(Rc<RefCell<LinkState>>);
impl fmt::Debug for DeviceLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.write_str("DeviceLink")}
}
impl DeviceLink {
    pub fn offer(ctx: &Context, app: impl Into<String>) -> String {
        let (air, visibility, app) = (ctx.air(), ctx.accounts.visibility(), app.into());
        let (secret, offer) = (air.root_secret().unwrap(), (app.clone(), Id::random()));
        let location = air::Instance::<ProfileLink>::generate_location(&secret, &offer).unwrap();
        let contract = Some(air.instances::<ProfileLink>().create(offer));
        let mut bytes = [0; 64];
        bytes[..32].copy_from_slice(&location.key.to_array());
        bytes[32..].copy_from_slice(location.instance.as_ref());
        ctx.accounts.set_link(DeviceLink(Rc::new(RefCell::new(LinkState {
            air, location, app, role: LinkRole::Source {secret, visibility},
            contract, credentials: None, closed: false,
        }))));
        format!("chk-link-v3:{}", URL_SAFE_NO_PAD.encode(bytes))
    }
    pub fn receive(ctx: &Context, value: &str, app: impl Into<String>) -> Result<(), String> {
        let err = || "Scan a valid Link to device QR code.".to_string();
        let bytes: [u8; 64] = value.trim().strip_prefix("chk-link-v3:")
            .and_then(|rest| URL_SAFE_NO_PAD.decode(rest.trim()).ok())
            .and_then(|bytes| bytes.try_into().ok()).ok_or_else(err)?;
        let key = SecretKey::from_array(bytes[..32].try_into().unwrap()).map_err(|_| err())?;
        let location = Location {
            server: Name::orange_me(), contract: ProfileLink::id(), key,
            instance: Id::from(<[u8; 32]>::try_from(&bytes[32..]).unwrap()),
        };
        ctx.accounts.set_link(DeviceLink(Rc::new(RefCell::new(LinkState {
            air: ctx.air(), app: app.into(), role: LinkRole::Receiver(SecretKey::new()),
            location, contract: None, credentials: None, closed: false,
        }))));
        Ok(())
    }
    pub fn credentials(&self) -> Option<(Secret, ProfileVisibility)> {self.0.borrow().credentials.clone()}
    pub fn complete(&self) {
        let mut state = self.0.borrow_mut();
        state.closed = true;
        state.contract.as_ref().unwrap().clone().send(ProfileLinkAction::Complete);
    }
    pub fn completed(&self) -> bool {
        self.0.borrow().contract.as_ref().is_some_and(|s| s.confirmed().is_some_and(|s| s.completed))
    }
    pub async fn next(&mut self) -> Option<()> {
        if self.completed() {return None;}
        let (air, location, app, role, contract) = {
            let state = self.0.borrow();
            if state.closed || state.credentials.is_some() {return None;}
            (state.air.clone(), state.location, state.app.clone(), state.role.clone(), state.contract.clone())
        };
        let mut session = match contract {
            Some(s) => s,
            None => {
                let LinkRole::Receiver(key) = &role else {return None;};
                let (client, sender) = (ContractDelivery::connect().await, Secret::new());
                let mut check = air::Instance::<ProfileLink>::receive(sender.clone(), location).unwrap();
                let responses = client.send(check.start()).await;
                let mut res = responses.recv().await.unwrap();
                while matches!(res, Response::Read(_, None)) {res = responses.recv().await.unwrap();}
                check.response(&mut DefaultResolver::default(), res).await;
                if !check.confirmed().unwrap().matches(&location, &app) {return None;}
                drop(responses);
                let mut session = ContractDelivery::receive_location::<ProfileLink>(
                    air.clone(), client, sender, location,
                ).await;
                if self.0.borrow().closed {return None;}
                while session.confirmed().is_none() {session.next().await;}
                if self.0.borrow().closed {return None;}
                self.0.borrow_mut().contract = Some(session.clone());
                session.send(ProfileLinkAction::Join(key.public_key())).confirmed().await;
                session
            }
        };
        if self.0.borrow().closed {return None;}
        let Some(confirmed) = session.confirmed() else {session.next().await; return Some(());};
        if confirmed.completed && matches!(role, LinkRole::Source {..}) {return Some(());}
        if !confirmed.matches(&location, &app) {return None;}
        match role {
            LinkRole::Receiver(key) => {
                if let Some(creds) = confirmed.credentials(Id::hash(&location), air.me(), &key) {
                    self.0.borrow_mut().credentials = Some(creds);
                    return Some(());
                }
                drop(confirmed);
            }
            LinkRole::Source {secret, visibility} => {
                let recipient = confirmed.recipient;
                drop(confirmed);
                if let Some((_, key)) = recipient && session.pending().credentials.is_none() {
                    let payload = serde_json::to_vec(&(Id::hash(&location), secret, visibility)).unwrap();
                    session.send(ProfileLinkAction::Deliver(key.encrypt(payload))).confirmed().await;
                    return Some(());
                }
            }
        }
        session.next().await;
        Some(())
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
enum ProfileLinkAction {Join(PublicKey), Deliver(Vec<u8>), Cancel, Complete}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
struct ProfileLink {
    app: String,
    nonce: Id,
    source: Name,
    recipient: Option<(Name, PublicKey)>,
    credentials: Option<Vec<u8>>,
    cancelled: bool,
    completed: bool,
}
impl Contract for ProfileLink {
    type Message = ProfileLinkAction;
    type Init = (String, Id);
    type Result = ();

    fn id() -> Id {Id::hash("CHK.ProfileLink.Session.v4")}
    fn init((app, nonce): (String, Id), metadata: Metadata) -> ProfileLink {
        ProfileLink {
            app, nonce, source: metadata.signer, recipient: None, credentials: None,
            cancelled: false, completed: false,
        }
    }
    fn apply(&mut self, action: ProfileLinkAction, metadata: Metadata) {
        if self.cancelled {return;}
        match action {
            ProfileLinkAction::Complete if self.credentials.is_some()
                && self.recipient.is_some_and(|(n, _)| n == metadata.signer) => self.completed = true,
            _ if self.completed => {}
            ProfileLinkAction::Join(key) if self.recipient.is_none()
                || self.recipient == Some((metadata.signer, key)) => self.recipient = Some((metadata.signer, key)),
            ProfileLinkAction::Deliver(creds) if metadata.signer == self.source
                && self.recipient.is_some() && self.credentials.as_ref().is_none_or(|c| *c == creds) => {
                self.credentials = Some(creds);
            }
            ProfileLinkAction::Cancel if metadata.signer == self.source
                || self.recipient.is_some_and(|(n, _)| n == metadata.signer) => self.cancelled = true,
            _ => {}
        }
    }
}
impl ProfileLink {
    fn matches(&self, location: &Location, app: &str) -> bool {
        location.instance == Id::hash(&((&self.app, self.nonce), self.source))
            && app == self.app && !self.cancelled && !self.completed
    }
    fn credentials(&self, id: Id, receiver: Name, key: &SecretKey) -> Option<(Secret, ProfileVisibility)> {
        let (session, secret, visibility): (Id, Secret, ProfileVisibility) =
            serde_json::from_slice(&key.decrypt(self.credentials.clone()?).unwrap()).unwrap();
        let valid = !self.cancelled && !self.completed && self.recipient == Some((receiver, key.public_key()))
            && session == id && secret.name() == self.source && secret.path().is_empty()
            && secret.name().to_string() == secret.public(None).public_key().to_string();
        valid.then_some((secret, visibility))
    }
}

#[derive(Clone)]
enum LinkRole {
    Source {
        secret: Secret,
        visibility: ProfileVisibility,
    },
    Receiver(SecretKey),
}

struct LinkState {
    air: Air,
    location: Location,
    app: String,
    role: LinkRole,
    contract: Option<Instance<ProfileLink>>,
    credentials: Option<(Secret, ProfileVisibility)>,
    closed: bool,
}
impl Drop for LinkState {
    fn drop(&mut self) {
        if self.closed {return;}
        self.closed = true;
        if let Some(session) = &mut self.contract {
            let cancel = {
                let p = session.pending();
                !p.completed && !p.cancelled
                    && (p.source == self.air.me() || p.recipient.is_some_and(|(n, _)| n == self.air.me()))
            };
            if cancel {session.send(ProfileLinkAction::Cancel);}
        }
    }
}
