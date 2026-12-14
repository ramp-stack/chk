use prism::{Context, air::{Air, Metadata, Contract, Id, Name, Instance}};
use ptsd::Invitations;
use rand::{seq::SliceRandom, Rng};
use serde::{Deserialize, Serialize};

use crate::blocking::Block;
use crate::design_system::AvatarContent;

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ProfileAction {
    ChangeUsername(String), ChangeAbout(String), ChangeAvatar(AvatarContent),
    Initialize(String),
    AcceptTermsOfService,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Profile {
    pub name: Name,
    pub username: String,
    pub about: String,
    pub avatar: AvatarContent,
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
            avatar: AvatarContent::default(), init: false, terms_of_service_accepted: false,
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

impl Profile {
    pub fn create(ctx: &mut Context, name: Name) -> Instance<Profile> {
        let mut profile = ctx.air.instances::<Profile>().create(name);
        profile.send(ProfileAction::Initialize(Username::generate()));
        profile
    }

    pub fn me(ctx: &mut Context) -> Instance<Profile> {
        let my_name = ctx.air.me();
        Profile::from_name(ctx, my_name)
    }

    pub fn from_name(ctx: &mut Context, name: Name) -> Instance<Profile> {
        Profile::for_air(&ctx.air, name)
    }

    pub fn for_air(air: &Air, name: Name) -> Instance<Profile> {
        air.instances::<Profile>().list().into_values()
            .find(|profile| profile.pending().name == name).unwrap_or_else(|| {
                let mut profile = air.instances::<Profile>().create(name);
                profile.send(ProfileAction::Initialize(Username::generate()));
                profile
            })
    }

    pub fn visible(&self, ctx: &mut Context) -> Profile {
        let mut profile = self.clone();
        if let Some(public) = PublicProfile::find(&ctx.air, self.name) {
            let public = public.pending();
            profile.username = public.username.clone();
            profile.avatar = public.avatar.clone();
            profile.about = public.about.clone();
        }
        profile
    }

}

#[derive(Clone, Debug, Default)]
pub struct ContactInvitations {
    invitations: Option<Invitations<Name>>,
}

impl ContactInvitations {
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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PublicProfile {
    pub name: Name,
    pub username: String,
    pub about: String,
    pub avatar: AvatarContent,
    initialized: bool,
}

impl Contract for PublicProfile {
    type Message = ProfileAction;
    type Init = ();
    type Result = Result<(), String>;

    fn id() -> Id {Id::hash("PublicProfile.Shared.v1")}

    fn init(_: (), metadata: Metadata) -> Self {
        PublicProfile {
            name: metadata.signer, username: String::new(), about: String::new(),
            avatar: AvatarContent::default(), initialized: false,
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

impl PublicProfile {
    pub fn find(air: &Air, name: Name) -> Option<Instance<PublicProfile>> {
        air.instances::<PublicProfile>().list().into_values().find(|profile| {
            let profile = profile.pending();
            profile.name == name && profile.initialized
        })
    }

    pub fn me(air: &Air) -> Instance<PublicProfile> {
        let mut profile = PublicProfile::find(air, air.me())
            .unwrap_or_else(|| air.instances::<PublicProfile>().create(()));
        if !profile.pending().initialized {
            profile.send(ProfileAction::Initialize(Username::generate()));
        }
        profile
    }

    pub fn share(air: &Air, recipient: Name) {
        if let Some(profile) = PublicProfile::find(air, air.me()) {profile.share(recipient);}
    }
}
