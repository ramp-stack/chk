use ::air::names::secp256k1::{PublicKey, SecretKey};
use ::air::{Contract, Location, Secret};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use prism::air::{Id, Metadata, Name};
use serde::{Deserialize, Serialize};

use std::fmt;

use crate::accounts::ProfileVisibility;

#[derive(Clone, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionAction {Join(PublicKey), Deliver(Vec<u8>), Cancel, Complete}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct Offer {
    pub app: String,
    pub nonce: Id,
}

impl Offer {
    pub fn new(app: String) -> Offer {Offer {app, nonce: Id::random()}}
}

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct Session {
    pub offer: Offer,
    pub source: Name,
    pub recipient: Option<(Name, PublicKey)>,
    pub credentials: Option<Vec<u8>>,
    pub cancelled: bool,
    pub completed: bool,
}

impl Contract for Session {
    type Message = SessionAction;
    type Init = Offer;
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("CHK.ProfileLink.Session.v3")}

    fn init(offer: Offer, metadata: Metadata) -> Session {
        Session {
            offer, source: metadata.signer, recipient: None, credentials: None,
            cancelled: false, completed: false,
        }
    }

    fn apply(&mut self, action: SessionAction, metadata: Metadata) -> Result<(), String> {
        if self.cancelled {return Err("This device link was cancelled.".into());}
        if self.completed {
            return if action == SessionAction::Complete
                && self.recipient.is_some_and(|(name, _)| name == metadata.signer) {
                Ok(())
            } else {Err("This device link has already been completed.".into())};
        }
        match action {
            SessionAction::Join(key) => match self.recipient {
                None => {self.recipient = Some((metadata.signer, key)); Ok(())},
                Some(recipient) if recipient == (metadata.signer, key) => Ok(()),
                Some(_) => Err("Another device is already linking. Show a new code to start again.".into()),
            },
            SessionAction::Deliver(credentials) => {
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
            SessionAction::Cancel => {
                if metadata.signer != self.source
                    && !self.recipient.is_some_and(|(name, _)| name == metadata.signer) {
                    return Err("Only a device in this link can cancel it.".into());
                }
                self.cancelled = true;
                Ok(())
            }
            SessionAction::Complete => {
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

impl Session {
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
        let plaintext = key.decrypt(encrypted.clone()).map_err(|_| invalid.to_string())?;
        let (session, secret, visibility): (Id, Secret, ProfileVisibility) =
            serde_json::from_slice(&plaintext).map_err(|_| invalid.to_string())?;
        if session != id || secret.name() != self.source || !secret.path().is_empty()
            || secret.name().to_string() != secret.public(None).public_key().to_string() {
            return Err(invalid.into());
        }
        Ok(Some((secret, visibility)))
    }
}

#[derive(Clone, Hash)]
pub struct Code {
    pub key: SecretKey,
    pub instance: Id,
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Code").field("instance", &self.instance).finish_non_exhaustive()
    }
}

impl Code {
    pub fn encode(&self) -> String {
        let mut bytes = [0; 64];
        bytes[..32].copy_from_slice(&self.key.to_array());
        bytes[32..].copy_from_slice(self.instance.as_ref());
        format!("chk-link-v3:{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn parse(value: &str) -> Result<Code, String> {
        let encoded = value.trim().strip_prefix("chk-link-v3:")
            .ok_or_else(|| "Scan a Link to device QR code.".to_string())?;
        let invalid = "This linking code is invalid. Show a new code and try again.";
        let bytes: [u8; 64] = URL_SAFE_NO_PAD.decode(encoded)
            .map_err(|_| invalid.to_string())?.try_into().map_err(|_| invalid.to_string())?;
        let key = SecretKey::from_array(bytes[..32].try_into().unwrap())
            .map_err(|_| invalid.to_string())?;
        let instance = Id::from(<[u8; 32]>::try_from(&bytes[32..]).unwrap());
        Ok(Code {key, instance})
    }

    pub fn location(&self) -> Location {
        Location {
            server: Name::orange_me(), key: self.key, contract: Session::id(), instance: self.instance,
        }
    }

    pub fn id(&self) -> Id {Id::hash(&self.location())}

    pub fn validate_session(&self, session: &Session, app: &str) -> bool {
        self.instance == Id::hash(&(&session.offer, session.source)) && app == session.offer.app
            && !session.cancelled && !session.completed
    }
}
