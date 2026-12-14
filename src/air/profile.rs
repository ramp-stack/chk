use air::{Contract, Id, Metadata, Name};
use serde::{Deserialize, Serialize};
use rand::{seq::SliceRandom, Rng};

use std::{fmt::Debug, rc::Rc};

use crate::{Attachment, RgbaImage};
use serde_with::serde_as;
use air::live::{Air, Instance};

#[serde_as]
#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ProfileAction {
    ChangeUsername(String), ChangeAbout(String), ChangeAvatar(#[serde_as(as = "Option<Attachment>")] Option<RgbaImage>),
    Initialize(String),
    AcceptTermsOfService,
}

#[serde_as]
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Profile {
    pub name: Name,
    pub username: String,
    pub about: String,
    #[serde_as(as = "Option<Attachment>")]
    pub avatar: Option<RgbaImage>,
    init: bool,
    pub terms_of_service_accepted: bool,
}

impl Contract for Profile {
    type Message = ProfileAction;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Profile")}

    fn init(init: Name, _metadata: Metadata) -> Self {
        Profile {
            name: init, username: "Orange Profile".to_string(), about: String::new(),
            avatar: None, init: false, terms_of_service_accepted: false,
        }
    }

    fn apply(&mut self, message: ProfileAction, metadata: Metadata) {
        match message {
            ProfileAction::ChangeUsername(content) => self.username = content.to_string(),
            ProfileAction::ChangeAbout(content) => self.about = content.to_string(),
            ProfileAction::ChangeAvatar(content) => self.avatar = content.clone(),
            ProfileAction::Initialize(content) => {
                if !self.init {
                    self.init = true;
                    self.username = content.to_string();
                }
            }
            ProfileAction::AcceptTermsOfService => {
                if self.name == metadata.signer {self.terms_of_service_accepted = true;}
            }
        }
    }
}


#[serde_as]
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PublicProfile {
    pub name: Name,
    pub username: String,
    pub about: String,
    #[serde_as(as = "Option<Attachment>")]
    pub avatar: Option<RgbaImage>,
    pub initialized: bool,
}

impl Contract for PublicProfile {
    type Message = ProfileAction;
    type Init = ();
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("PublicProfile.Shared.v1")}

    fn init(_: (), metadata: Metadata) -> Self {
        PublicProfile {
            name: metadata.signer, username: String::new(), about: String::new(),
            avatar: None, initialized: false,
        }
    }

    fn apply(&mut self, message: ProfileAction, metadata: Metadata) -> Result<(), String> {
        if metadata.signer != self.name {
            return Err("Only the profile owner can edit this profile.".into());
        }
        match message {
            ProfileAction::ChangeUsername(username) => {
                let username = username.trim();
                if username.is_empty() {return Err("Username cannot be empty".into());}
                self.username = username.into();
                self.initialized = true;
            }
            ProfileAction::ChangeAbout(about) => self.about = about,
            ProfileAction::ChangeAvatar(avatar) => self.avatar = avatar,
            ProfileAction::AcceptTermsOfService => {
                return Err("Terms acceptance belongs to the local profile.".into());
            }
            ProfileAction::Initialize(username) => {
                if self.initialized {return Ok(());}
                let username = username.trim();
                if username.is_empty() {return Err("Username cannot be empty".into());}
                self.username = username.into();
                self.initialized = true;
            }
        }
        Ok(())
    }
}


pub struct Username;
impl Username {
    pub fn generate() -> String {
        let parse = |s: &str| {
            s.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| l.to_string())
                .collect::<Vec<_>>()
        };
        let mut rng = rand::thread_rng();

        let prefix = parse(if rng.gen_bool(0.5) {
            include_str!("../../usernames/adjectives.txt")
        } else {
            include_str!("../../usernames/verbs.txt")
        });
        let noun = parse(if rng.gen_bool(0.5) {
            include_str!("../../usernames/animals.txt")
        } else {
            include_str!("../../usernames/foods.txt")
        });

        let f = |s: &str| {
            let mut o = String::with_capacity(s.len());
            let mut cap = true;
            for c in s.chars() {
                if c == ' ' || c == '-' {
                    cap = true;
                    continue;
                }
                if cap {
                    for u in c.to_uppercase() {o.push(u);}
                    cap = false;
                } else {o.push(c);}
            }
            o
        };

        format!("{}{}", f(prefix.choose(&mut rng).unwrap()), f(noun.choose(&mut rng).unwrap()))
    }
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum BlockAction {Block, Unblock}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Block {
    pub blocker: Name, // if this is me, then i blocked someone else
    pub blocked: Name, // if this is me, then i have been blocked
    pub is_blocked: bool, // so the user can be unblocked
}
impl Contract for Block {
    type Message = BlockAction;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Block")}

    fn init(init: Name, metadata: Metadata) -> Self {
        Block {
            blocker: metadata.signer,
            blocked: init,
            is_blocked: true,
        }
    }

    fn apply(&mut self, message: BlockAction, metadata: Metadata) {
        if metadata.signer != self.blocker {return;}
        match message {
            BlockAction::Block => self.is_blocked = true,
            BlockAction::Unblock => self.is_blocked = false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFeature {Message, Mute, Block, Report}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileMode {Single, Multiple}

impl Profile {
    pub fn open(air: &Air, name: Name) -> Instance<Profile> {
        air.instances::<Profile>().list().into_values().find(|profile| profile.pending().name == name)
            .unwrap_or_else(|| {
                let profile = air.instances::<Profile>().create(name);
                profile.clone().send(ProfileAction::Initialize(Username::generate()));
                profile
            })
    }
    pub fn resolved(&self, air: &Air) -> Profile {
        let mut profile = self.clone();
        if let Some(public) = PublicProfile::lookup(air, self.name) {
            let public = public.pending();
            profile.username = public.username.clone();
            profile.avatar = public.avatar.clone();
            profile.about = public.about.clone();
        }
        profile
    }
}

impl PublicProfile {
    pub fn lookup(air: &Air, name: Name) -> Option<Instance<PublicProfile>> {
        air.instances::<PublicProfile>().list().into_values().find(|profile| {
            let profile = profile.pending();
            profile.name == name && profile.initialized
        })
    }
    pub fn own(air: &Air) -> Instance<PublicProfile> {
        let profile = PublicProfile::lookup(air, air.me())
            .unwrap_or_else(|| air.instances::<PublicProfile>().create(()));
        if !profile.pending().initialized {
            profile.clone().send(ProfileAction::Initialize(Username::generate()));
        }
        profile
    }
    pub fn share_with(air: &Air, recipient: Name) {
        if let Some(profile) = PublicProfile::lookup(air, air.me()) {
            profile.share(recipient);
        }
    }
}

impl Block {
    pub fn open(air: &Air, name: Name) -> Instance<Block> {
        air.instances::<Block>().list().into_values().find(|block| {
            let block = block.pending();
            block.blocker == air.me() && block.blocked == name
        }).unwrap_or_else(|| {
            let block = air.instances::<Block>().create(name);
            if name != air.me() {block.share(name);}
            block
        })
    }
    pub fn blocked(air: &Air, blocker: Name, blocked: Name) -> bool {
        air.instances::<Block>().list().into_values().any(|instance| {
            let block = instance.pending();
            block.blocker == blocker && block.blocked == blocked && block.is_blocked
        })
    }
}

pub trait ContactLinks: Debug {
    fn url(&self, name: Name) -> String;
    fn parse(&self, value: &str) -> Option<Name>;
}
#[derive(Clone, Debug)]
pub struct ContactInvitations {
    pub links: Option<Rc<dyn ContactLinks>>,
}
impl Default for ContactInvitations {
    fn default() -> Self {ContactInvitations {links: None}}
}
impl ContactInvitations {
    pub fn new(links: impl ContactLinks + 'static) -> Self {ContactInvitations {links: Some(Rc::new(links))}}
    pub fn contact_url(&self, name: Name) -> String {
        self.links.as_ref().map_or_else(|| name.to_string(), |links| links.url(name))
    }
    pub fn parse_contact(&self, value: &str) -> Option<Name> {
        self.links.as_ref().and_then(|links| links.parse(value)).or_else(|| value.trim().parse().ok())
    }
    pub fn validate_contact(
        &self, air: &Air, value: &str, excluded: &[Name], allow_self: bool,
    ) -> Result<Name, &'static str> {
        let name = self.parse_contact(value).ok_or("Enter a valid AirName or contact link.")?;
        if !allow_self && name == air.me() {return Err("You cannot add yourself as a contact.");}
        if excluded.contains(&name) {return Err("Already in this group.");}
        if Block::blocked(air, name, air.me()) {
            return Err("This user blocked you. You cannot add them as a contact.");
        }
        Ok(name)
    }
}
