use air::{Contract, Id, Location, Metadata, Name, Secret};
use air::names::secp256k1::{PublicKey, SecretKey};
use serde::{Deserialize, Serialize};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use std::{cell::RefCell, fmt, rc::Rc};
use air::live::{Air, Instance};
use air_server::ContractDelivery;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileVisibility {Private, Public}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileLinkAction {Join(PublicKey), Deliver(Vec<u8>), Cancel, Complete}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct ProfileLink {
    pub app: String,
    pub nonce: Id,
    pub source: Name,
    pub recipient: Option<(Name, PublicKey)>,
    pub credentials: Option<Vec<u8>>,
    pub cancelled: bool,
    pub completed: bool,
}

impl Contract for ProfileLink {
    type Message = ProfileLinkAction;
    type Init = (String, Id);
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("CHK.ProfileLink.Session.v3")}

    fn init((app, nonce): (String, Id), metadata: Metadata) -> ProfileLink {
        ProfileLink {
            app, nonce, source: metadata.signer, recipient: None, credentials: None,
            cancelled: false, completed: false,
        }
    }

    fn apply(&mut self, action: ProfileLinkAction, metadata: Metadata) -> Result<(), String> {
        if self.cancelled {return Err("This device link was cancelled.".into());}
        match action {
            ProfileLinkAction::Complete if self.credentials.is_some()
                && self.recipient.is_some_and(|(name, _)| name == metadata.signer) => self.completed = true,
            _ if self.completed => return Err("This device link has already been completed.".into()),
            ProfileLinkAction::Join(key) if self.recipient.is_none()
                || self.recipient == Some((metadata.signer, key)) => {
                self.recipient = Some((metadata.signer, key));
            }
            ProfileLinkAction::Deliver(credentials) if metadata.signer == self.source
                && self.recipient.is_some()
                && self.credentials.as_ref().is_none_or(|saved| *saved == credentials) => {
                self.credentials = Some(credentials);
            }
            ProfileLinkAction::Cancel if metadata.signer == self.source
                || self.recipient.is_some_and(|(name, _)| name == metadata.signer) => self.cancelled = true,
            _ => return Err("This action is not allowed for this device link.".into()),
        }
        Ok(())
    }
}

impl ProfileLink {
    pub fn matches(&self, location: &Location, app: &str) -> bool {
        location.instance == Id::hash(&((&self.app, self.nonce), self.source)) && app == self.app
            && !self.cancelled && !self.completed
    }

    pub fn credentials(&self, id: Id, receiver: Name, key: &SecretKey) -> Result<Option<(Secret, ProfileVisibility)>, String> {
        let Some(encrypted) = &self.credentials else {return Ok(None);};
        let (session, secret, visibility): (Id, Secret, ProfileVisibility) =
            serde_json::from_slice(&key.decrypt(encrypted.clone()).unwrap()).unwrap();
        if self.cancelled || self.completed || self.recipient != Some((receiver, key.public_key()))
            || session != id || secret.name() != self.source || !secret.path().is_empty()
            || secret.name().to_string() != secret.public(None).public_key().to_string() {
            return Err("Invalid device link credentials.".into());
        }
        Ok(Some((secret, visibility)))
    }
}

#[derive(Clone)]
pub struct DeviceLink(Rc<RefCell<LinkState>>);

impl DeviceLink {
    pub fn offer(air: Air, visibility: ProfileVisibility, app: String) -> DeviceLink {
        let secret = air.root_secret().unwrap();
        let offer = (app.clone(), Id::random());
        let location = air::Instance::<ProfileLink>::generate_location(&secret, &offer).unwrap();
        let contract = Some(air.instances::<ProfileLink>().create(offer));
        DeviceLink(Rc::new(RefCell::new(LinkState {
            air, location, app, role: LinkRole::Source {secret, visibility},
            contract, credentials: None, closed: false,
        })))
    }

    pub fn receive(air: Air, value: &str, app: String) -> DeviceLink {
        let bytes: [u8; 64] = URL_SAFE_NO_PAD.decode(
            value.trim().strip_prefix("chk-link-v3:").unwrap(),
        ).unwrap().try_into().unwrap();
        DeviceLink(Rc::new(RefCell::new(LinkState {
            air, app, role: LinkRole::Receiver(SecretKey::new()),
            location: Location {
                server: Name::orange_me(), contract: ProfileLink::id(),
                key: SecretKey::from_array(bytes[..32].try_into().unwrap()).unwrap(),
                instance: Id::from(<[u8; 32]>::try_from(&bytes[32..]).unwrap()),
            },
            contract: None, credentials: None, closed: false,
        })))
    }

    pub fn active(&self, account: Name) -> bool {
        let state = self.0.borrow();
        !state.closed && state.air.me() == account
    }

    pub fn cancel(&self) {self.0.borrow_mut().cancel();}

    pub fn credentials(&self) -> Option<(Secret, ProfileVisibility)> {
        self.0.borrow().credentials.clone()
    }

    pub fn complete(&self) {
        let mut state = self.0.borrow_mut();
        state.closed = true;
        state.contract.as_ref().unwrap().clone().send(ProfileLinkAction::Complete);
    }

    pub fn code(&self) -> Option<String> {
        let state = self.0.borrow();
        if matches!(state.role, LinkRole::Receiver(_)) {return None;}
        let mut bytes = [0; 64];
        bytes[..32].copy_from_slice(&state.location.key.to_array());
        bytes[32..].copy_from_slice(state.location.instance.as_ref());
        Some(format!("chk-link-v3:{}", URL_SAFE_NO_PAD.encode(bytes)))
    }

    pub fn is_valid(code: &str) -> bool {
        code.trim().strip_prefix("chk-link-v3:")
            .and_then(|rest| URL_SAFE_NO_PAD.decode(rest.trim()).ok())
            .is_some_and(|bytes| bytes.len() == 64)
    }

    pub fn try_receive(air: Air, value: &str, app: String) -> Result<DeviceLink, String> {
        if !DeviceLink::is_valid(value) {return Err("Scan a valid Link to device QR code.".into());}
        Ok(DeviceLink::receive(air, value.trim(), app))
    }

    pub fn completed(&self) -> bool {
        let state = self.0.borrow();
        state.contract.as_ref().is_some_and(|session| {
            session.confirmed().is_some_and(|session| session.completed)
        })
    }
}
impl PartialEq for DeviceLink {
    fn eq(&self, other: &DeviceLink) -> bool {Rc::ptr_eq(&self.0, &other.0)}
}
impl Eq for DeviceLink {}
impl fmt::Debug for DeviceLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.write_str("DeviceLink")}
}
impl DeviceLink {
    pub async fn next(&mut self) -> Option<()> {
        let (air, location, app, role, contract) = {
            let state = self.0.borrow();
            if state.closed || state.credentials.is_some() || self.completed() {return None;}
            (state.air.clone(), state.location, state.app.clone(), state.role.clone(), state.contract.clone())
        };
        let mut session = match contract {
            Some(session) => session,
            None => {
                let LinkRole::Receiver(key) = &role else {return None;};
                let client = ContractDelivery::connect().await;
                let sender = Secret::new();
                let mut verification = air::Instance::<ProfileLink>::receive(sender.clone(), location).unwrap();
                let responses = client.send(verification.start()).await;
                let mut response = responses.recv().await.unwrap();
                while matches!(response, air::Response::Read(_, None)) {response = responses.recv().await.unwrap();}
                verification.response(&mut air::DefaultResolver::default(), response).await;
                if !verification.confirmed().unwrap().matches(&location, &app) {return None;}
                drop(responses);
                let mut session = ContractDelivery::receive_location::<ProfileLink>(
                    air.clone(), client, sender, location,
                ).await;
                if self.0.borrow().closed {return None;}
                while session.confirmed().is_none() {session.next().await;}
                if self.0.borrow().closed {return None;}
                self.0.borrow_mut().contract = Some(session.clone());
                session.send(ProfileLinkAction::Join(key.public_key())).confirmed().await.unwrap();
                session
            }
        };
        if self.0.borrow().closed {return None;}
        let Some(confirmed) = session.confirmed() else {
            session.next().await;
            return Some(());
        };
        if confirmed.completed && matches!(role, LinkRole::Source {..}) {return Some(());}
        if !confirmed.matches(&location, &app) {return None;}
        match role {
            LinkRole::Receiver(key) => {
                if let Some(credentials) = confirmed.credentials(Id::hash(&location), air.me(), &key).unwrap() {
                    self.0.borrow_mut().credentials = Some(credentials);
                    return Some(());
                }
                drop(confirmed);
            }
            LinkRole::Source {secret, visibility} => {
                let recipient = confirmed.recipient;
                drop(confirmed);
                if let Some((_, key)) = recipient && session.pending().credentials.is_none() {
                    session.send(ProfileLinkAction::Deliver(key.encrypt(
                        serde_json::to_vec(&(Id::hash(&location), secret, visibility)).unwrap(),
                    ))).confirmed().await.unwrap();
                    return Some(());
                }
            }
        }
        session.next().await;
        Some(())
    }
}

#[derive(Clone)]
enum LinkRole {
    Source {secret: Secret, visibility: ProfileVisibility},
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
impl LinkState {
    pub fn cancel(&mut self) {
        if self.closed {return;}
        self.closed = true;
        if let Some(session) = &mut self.contract {
            let pending = session.pending();
            let cancel = !pending.completed && !pending.cancelled
                && (pending.source == self.air.me()
                    || pending.recipient.is_some_and(|(name, _)| name == self.air.me()));
            drop(pending);
            if cancel {session.send(ProfileLinkAction::Cancel);}
        }
    }
}
impl Drop for LinkState {
    fn drop(&mut self) {self.cancel();}
}
