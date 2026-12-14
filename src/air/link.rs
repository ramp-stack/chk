use air::{Contract, DefaultResolver, Location, Response, Secret};
use air::names::secp256k1::{PublicKey, SecretKey};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use prism::air::{Air, Id, Instance, Metadata, Name};
use prism::events::{ChildEvent, Event};
use prism::service::Service;
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, fmt, rc::Rc};

use crate::accounts::ProfileVisibility;
use crate::{Context, Watcher};

#[derive(Clone)]
pub struct DeviceLink(Rc<RefCell<LinkState>>);

impl DeviceLink {
    pub fn offer(air: Air, visibility: ProfileVisibility, app: String) -> Result<DeviceLink, String> {
        let secret = air.root_secret()
            .ok_or("This profile's credentials are unavailable on this device.")?;
        let offer = Offer::new(app.clone());
        let location = air::Instance::<ProfileLink>::generate_location(&secret, &offer).unwrap();
        air.instances::<ProfileLink>().create(offer);
        Ok(DeviceLink(Rc::new(RefCell::new(LinkState {
            owner: air.me(), air, location,
            app, role: LinkRole::Source {secret, visibility}, cancelled: false, imported: false,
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
        let key = SecretKey::new();
        air.start::<LinkDiscovery>((location, app.clone(), key.public_key()));
        Ok(DeviceLink(Rc::new(RefCell::new(LinkState {
            owner: air.me(), air, location, app, role: LinkRole::Receiver(key),
            cancelled: false, imported: false,
        }))))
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
                &(state.location, state.app.clone(), key.public_key()),
            );
        }
        if !state.imported && let Some(mut session) = state.contract()
            && (matches!(state.role, LinkRole::Source {..}) || session.confirmed().is_some()) {
            let pending = session.pending();
            let cancel = !pending.completed && !pending.cancelled
                && (pending.source == state.owner
                    || pending.recipient.is_some_and(|(name, _)| name == state.owner));
            drop(pending);
            if cancel {session.send(ProfileLinkAction::Cancel);}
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
        let session = state.contract().ok_or("The linking session is unavailable.")?;
        let session = session.confirmed().ok_or("The linking session is not ready yet.")?;
        if !session.matches(&state.location, &state.app) {
            return Err("This device link is no longer active. Show a new code.".into());
        }
        session.credentials(Id::hash(&state.location), state.owner, key)?
            .ok_or_else(|| "The profile is still being transferred.".into())
    }

    pub fn imported(&self) {
        let mut state = self.0.borrow_mut();
        state.imported = true;
        if let Some(mut session) = state.contract() {session.send(ProfileLinkAction::Complete);}
    }

    pub fn code(&self) -> String {
        let state = self.0.borrow();
        let mut bytes = [0; 64];
        bytes[..32].copy_from_slice(&state.location.key.to_array());
        bytes[32..].copy_from_slice(state.location.instance.as_ref());
        format!("chk-link-v3:{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn completed(&self) -> bool {
        self.0.borrow().contract().is_some_and(|session| {
            session.confirmed().is_some_and(|session| session.completed)
        })
    }

    pub fn transfer(&self, ctx: &Context) -> Result<bool, String> {
        let state = self.0.borrow();
        if state.cancelled || state.owner != ctx.air.me() {
            return Err("This device link was cancelled.".into());
        }
        let Some(mut session) = state.contract() else {return Ok(false);};
        let Some(confirmed) = session.confirmed() else {return Ok(false);};
        if (!confirmed.completed || matches!(state.role, LinkRole::Receiver(_)))
            && !confirmed.matches(&state.location, &state.app) {
            return Err("This linking request is no longer valid. Show a new code.".into());
        }
        if let LinkRole::Receiver(key) = &state.role {
            return confirmed.credentials(Id::hash(&state.location), state.owner, key)
                .map(|credentials| credentials.is_some());
        }
        let recipient = confirmed.recipient;
        let completed = confirmed.completed;
        drop(confirmed);
        if !completed && let Some((_, key)) = recipient
            && let LinkRole::Source {secret, visibility} = &state.role
            && session.pending().credentials.is_none() {
            session.send(ProfileLinkAction::Deliver(key.encrypt(
                serde_json::to_vec(&(Id::hash(&state.location), secret, visibility)).unwrap(),
            )));
        }
        Ok(false)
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
            (state.air.instances::<ProfileLink>(), Id::hash(&state.location))
        };
        if let Some(mut session) = sessions.list().remove(&id) {
            // Linking needs the first confirmation, before coalesced snapshots are published.
            session.next().await;
            return Some(());
        }
        while sessions.next().await.id() != id {}
        Some(())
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


enum LinkRole {
    Source {secret: Secret, visibility: ProfileVisibility},
    Receiver(SecretKey),
}

struct LinkState {
    owner: Name,
    air: Air,
    location: Location,
    app: String,
    role: LinkRole,
    cancelled: bool,
    imported: bool,
}
impl LinkState {
    pub fn contract(&self) -> Option<Instance<ProfileLink>> {
        self.air.instances::<ProfileLink>().list().remove(&Id::hash(&self.location))
    }
}

struct LinkDiscovery;
impl Service for LinkDiscovery {
    type Init = (Location, String, PublicKey);
    type Predicate = ();

    async fn init(air: Air, (location, app, key): (Location, String, PublicKey)) -> LinkDiscovery {
        let client = crate::ContractDelivery::connect().await;
        let sender = Secret::new();
        let mut verification = air::Instance::<ProfileLink>::receive(sender.clone(), location).unwrap();
        let responses = client.send(verification.start()).await;
        while verification.confirmed().is_none() {
            let response = responses.recv().await.expect("Device link verification transport stopped");
            // A code can be scanned before its source has finished publishing the session.
            if matches!(response, Response::Read(_, None)) {continue;}
            verification.response(&mut DefaultResolver::default(), response).await;
            let Some(session) = verification.confirmed() else {return LinkDiscovery;};
            if !session.matches(&location, &app) {return LinkDiscovery;}
        }
        drop(responses);
        let mut session = crate::ContractDelivery::receive_location::<ProfileLink>(
            air, client, sender, location,
        ).await;
        while session.confirmed().is_none() {session.next().await;}
        if !session.confirmed().unwrap().matches(&location, &app) {return LinkDiscovery;}
        session.send(ProfileLinkAction::Join(key));
        LinkDiscovery
    }
    async fn predicate(&mut self) {std::future::pending().await}
    async fn handle(&mut self, _: ()) {}
}
