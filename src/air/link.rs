use air::{Contract, DefaultResolver, Location, Response, Secret};
use air::names::secp256k1::{PublicKey, SecretKey};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use prism::air::{Air, Id, Instance, Metadata, Name};
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, fmt, rc::Rc};

use crate::accounts::{AccountEvent, ProfileVisibility};
use crate::{Context, Watcher};

#[derive(Clone)]
pub struct DeviceLink(Rc<RefCell<LinkState>>);

impl DeviceLink {
    pub fn offer(air: Air, visibility: ProfileVisibility, app: String) -> Result<DeviceLink, String> {
        let secret = air.root_secret()
            .ok_or("This profile's credentials are unavailable on this device.")?;
        let offer = Offer::new(app.clone());
        let location = air::Instance::<ProfileLink>::generate_location(&secret, &offer).unwrap();
        let contract = Some(air.instances::<ProfileLink>().create(offer));
        Ok(DeviceLink(Rc::new(RefCell::new(LinkState {
            air, location, app, role: LinkRole::Source {secret, visibility},
            contract, result: None, closed: false,
        }))))
    }

    pub fn receive(air: Air, value: &str, app: String) -> Result<DeviceLink, String> {
        let invalid = "This linking code is invalid. Show a new code and try again.";
        let bytes: [u8; 64] = URL_SAFE_NO_PAD.decode(value.trim().strip_prefix("chk-link-v3:")
            .ok_or_else(|| "Scan a Link to device QR code.".to_string())?)
            .map_err(|_| invalid.to_string())?.try_into().map_err(|_| invalid.to_string())?;
        let location = Location {
            server: Name::orange_me(), contract: ProfileLink::id(),
            key: SecretKey::from_array(bytes[..32].try_into().unwrap())
                .map_err(|_| invalid.to_string())?,
            instance: Id::from(<[u8; 32]>::try_from(&bytes[32..]).unwrap()),
        };
        Ok(DeviceLink(Rc::new(RefCell::new(LinkState {
            air, location, app, role: LinkRole::Receiver(SecretKey::new()),
            contract: None, result: None, closed: false,
        }))))
    }

    pub fn active(&self, ctx: &Context) -> bool {
        let state = self.0.borrow();
        !state.closed && state.air.me() == ctx.air.me()
    }

    pub fn receiving(&self) -> bool {matches!(self.0.borrow().role, LinkRole::Receiver(_))}

    pub fn cancel(&self) {self.0.borrow_mut().cancel();}

    pub fn credentials(&self) -> Result<(Secret, ProfileVisibility), String> {
        self.0.borrow().result.clone().unwrap()
    }

    pub fn imported(&self) {
        let mut state = self.0.borrow_mut();
        state.closed = true;
        state.contract.as_mut().unwrap().send(ProfileLinkAction::Complete);
    }

    pub fn activate(&self, ctx: &mut Context) {
        if !self.active(ctx) {return;}
        if self.completed() {ctx.emit(ptsd::navigation::NavigationEvent::Pop);}
        else if self.0.borrow().result.as_ref().is_some_and(Result::is_ok) {
            ctx.emit(AccountEvent::Import(self.clone()));
        }
    }

    pub fn code(&self) -> String {
        let state = self.0.borrow();
        let mut bytes = [0; 64];
        bytes[..32].copy_from_slice(&state.location.key.to_array());
        bytes[32..].copy_from_slice(state.location.instance.as_ref());
        format!("chk-link-v3:{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn completed(&self) -> bool {
        self.0.borrow().contract.as_ref().is_some_and(|session| {
            session.confirmed().is_some_and(|session| session.completed)
        })
    }

    pub fn error(&self) -> Option<String> {
        self.0.borrow().result.as_ref().and_then(|result| result.as_ref().err()).cloned()
    }

    pub async fn progress(&self) -> Result<(), String> {
        let (air, location, app, role, contract) = {
            let state = self.0.borrow();
            (state.air.clone(), state.location, state.app.clone(), state.role.clone(), state.contract.clone())
        };
        if contract.is_none() && let LinkRole::Receiver(key) = &role {
            let Some(session) = self.discover(air.clone(), location, &app, key.public_key()).await? else {
                return Ok(());
            };
            self.0.borrow_mut().contract = Some(session);
        }
        if self.0.borrow().closed {return Ok(());}
        let mut session = self.0.borrow().contract.clone().unwrap();
        let Some(confirmed) = session.confirmed() else {
            session.next().await;
            return Ok(());
        };
        if confirmed.completed && matches!(role, LinkRole::Source {..}) {return Ok(());}
        if !confirmed.matches(&location, &app) {
            return Err("This linking request is no longer valid. Show a new code.".into());
        }
        match role {
            LinkRole::Receiver(key) => {
                if let Some(credentials) = confirmed.credentials(Id::hash(&location), air.me(), &key)? {
                    self.0.borrow_mut().result = Some(Ok(credentials));
                    return Ok(());
                }
                drop(confirmed);
            }
            LinkRole::Source {secret, visibility} => {
                let recipient = confirmed.recipient;
                drop(confirmed);
                if let Some((_, key)) = recipient && session.pending().credentials.is_none() {
                    session.send(ProfileLinkAction::Deliver(key.encrypt(
                        serde_json::to_vec(&(Id::hash(&location), secret, visibility)).unwrap(),
                    ))).confirmed().await?;
                    return Ok(());
                }
            }
        }
        session.next().await;
        Ok(())
    }

    pub async fn discover(
        &self, air: Air, location: Location, app: &str, key: PublicKey,
    ) -> Result<Option<Instance<ProfileLink>>, String> {
        let client = crate::ContractDelivery::connect().await;
        let sender = Secret::new();
        let mut verification = air::Instance::<ProfileLink>::receive(sender.clone(), location).unwrap();
        let responses = client.send(verification.start()).await;
        while verification.confirmed().is_none() {
            let response = responses.recv().await
                .map_err(|_| "The connection stopped before the device link could be verified.")?;
            // A code can be scanned before its source has finished publishing the session.
            if matches!(response, Response::Read(_, None)) {continue;}
            verification.response(&mut DefaultResolver::default(), response).await;
            if verification.confirmed().is_none() {
                return Err("This linking code could not be verified. Show a new code.".into());
            }
        }
        if !verification.confirmed().unwrap().matches(&location, app) {
            return Err("This linking request is no longer valid. Show a new code.".into());
        }
        drop(responses);
        if self.0.borrow().closed {return Ok(None);}
        let mut session = crate::ContractDelivery::receive_location::<ProfileLink>(
            air, client, sender, location,
        ).await;
        while session.confirmed().is_none() {session.next().await;}
        if !session.confirmed().unwrap().matches(&location, app) {
            return Err("This linking request is no longer valid. Show a new code.".into());
        }
        if self.0.borrow().closed {return Ok(None);}
        self.0.borrow_mut().contract = Some(session.clone());
        session.send(ProfileLinkAction::Join(key)).confirmed().await?;
        Ok(Some(session))
    }
}
impl PartialEq for DeviceLink {
    fn eq(&self, other: &DeviceLink) -> bool {Rc::ptr_eq(&self.0, &other.0)}
}
impl Eq for DeviceLink {}
impl fmt::Debug for DeviceLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.write_str("DeviceLink")}
}
impl Watcher for DeviceLink {
    type Output = DeviceLink;
    async fn next(&mut self) -> Option<()> {
        if self.0.borrow().closed || self.0.borrow().result.is_some() || self.completed() {return None;}
        let result = self.progress().await;
        let mut state = self.0.borrow_mut();
        if state.closed {return None;}
        if let Err(error) = result {state.result = Some(Err(error));}
        Some(())
    }
    fn get(&mut self, _: &mut Context) -> DeviceLink {self.clone()}
}

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileLinkAction {Join(PublicKey), Deliver(Vec<u8>), Cancel, Complete}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct Offer {
    pub app: String,
    pub nonce: Id,
}

impl Offer {
    pub fn new(app: String) -> Offer {Offer {app, nonce: Id::random()}}
}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct ProfileLink {
    pub offer: Offer,
    pub source: Name,
    pub recipient: Option<(Name, PublicKey)>,
    pub credentials: Option<Vec<u8>>,
    pub cancelled: bool,
    pub completed: bool,
}

impl Contract for ProfileLink {
    type Message = ProfileLinkAction;
    type Init = Offer;
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("CHK.ProfileLink.Session.v3")}

    fn init(offer: Offer, metadata: Metadata) -> ProfileLink {
        ProfileLink {
            offer, source: metadata.signer, recipient: None, credentials: None,
            cancelled: false, completed: false,
        }
    }

    fn apply(&mut self, action: ProfileLinkAction, metadata: Metadata) -> Result<(), String> {
        if self.cancelled {return Err("This device link was cancelled.".into());}
        if self.completed {
            return if action == ProfileLinkAction::Complete
                && self.recipient.is_some_and(|(name, _)| name == metadata.signer) {
                Ok(())
            } else {Err("This device link has already been completed.".into())};
        }
        match action {
            ProfileLinkAction::Join(key) => match self.recipient {
                None => {self.recipient = Some((metadata.signer, key)); Ok(())},
                Some(recipient) if recipient == (metadata.signer, key) => Ok(()),
                Some(_) => Err("Another device is already linking. Show a new code to start again.".into()),
            },
            ProfileLinkAction::Deliver(credentials) => {
                if metadata.signer != self.source {
                    return Err("Only the source device can send this profile.".into());
                }
                if self.recipient.is_none() {
                    return Err("No device has joined this link.".into());
                }
                if let Some(saved) = &self.credentials {
                    return if *saved == credentials {Ok(())}
                        else {Err("This profile has already been sent.".into())};
                }
                self.credentials = Some(credentials);
                Ok(())
            }
            ProfileLinkAction::Cancel => {
                if metadata.signer != self.source
                    && !self.recipient.is_some_and(|(name, _)| name == metadata.signer) {
                    return Err("Only a device in this link can cancel it.".into());
                }
                self.cancelled = true;
                Ok(())
            }
            ProfileLinkAction::Complete => {
                if !self.recipient.is_some_and(|(name, _)| name == metadata.signer) {
                    return Err("Only the receiving device can complete this link.".into());
                }
                if self.credentials.is_none() {
                    return Err("The profile has not been sent yet.".into());
                }
                self.completed = true;
                Ok(())
            }
        }
    }
}

impl ProfileLink {
    pub fn matches(&self, location: &Location, app: &str) -> bool {
        location.instance == Id::hash(&(&self.offer, self.source)) && app == self.offer.app
            && !self.cancelled && !self.completed
    }

    pub fn credentials(&self, id: Id, receiver: Name, key: &SecretKey) -> Result<Option<(Secret, ProfileVisibility)>, String> {
        if self.cancelled || self.completed {
            return Err("This device link is no longer active. Show a new code.".into());
        }
        let Some(recipient) = self.recipient else {return Ok(None);};
        if recipient != (receiver, key.public_key()) {
            return Err("Another device is already linking. Show a new code and try again.".into());
        }
        let Some(encrypted) = &self.credentials else {return Ok(None);};
        let invalid = "The linked profile could not be verified. Show a new code and try again.";
        let (session, secret, visibility): (Id, Secret, ProfileVisibility) =
            serde_json::from_slice(&key.decrypt(encrypted.clone())
                .map_err(|_| invalid.to_string())?).map_err(|_| invalid.to_string())?;
        if session != id || secret.name() != self.source || !secret.path().is_empty()
            || secret.name().to_string() != secret.public(None).public_key().to_string() {
            return Err(invalid.into());
        }
        Ok(Some((secret, visibility)))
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
    result: Option<Result<(Secret, ProfileVisibility), String>>,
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
