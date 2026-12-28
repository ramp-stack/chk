use air::{Contract, Id, Metadata, Name};
use air_live::{Air, Instance};
use maverick_os::{Data, Image};
use rand::{seq::IteratorRandom, Rng};
use serde::{Deserialize, Serialize};

use std::{collections::BTreeSet, rc::Rc};

use crate::{Action, Activity, Context, ListItem, Outcome, Tone, Value, Visual};
use super::{media::Media, messages::ChatRoom};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProfileVisibility {Private, Public}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ProfileAction {
    ChangeUsername(String), ChangeAbout(String), ChangeAvatar(Option<Media>),
    Initialize(String), AcceptTermsOfService,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Profile {
    pub name: Name,
    pub username: String,
    pub about: String,
    pub avatar: Option<Media>,
    init: bool,
    pub terms_of_service_accepted: bool,
}
impl Contract for Profile {
    type Message = ProfileAction;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Profile.v2")}
    fn init(name: Name, _: Metadata) -> Profile {
        Profile {
            name, username: "Orange Profile".into(), about: String::new(),
            avatar: None, init: false, terms_of_service_accepted: false,
        }
    }
    fn apply(&mut self, message: ProfileAction, metadata: Metadata) {
        match message {
            ProfileAction::ChangeUsername(u) => self.username = u,
            ProfileAction::ChangeAbout(a) => self.about = a,
            ProfileAction::ChangeAvatar(a) => self.avatar = a,
            ProfileAction::Initialize(u) if !self.init => {(self.init, self.username) = (true, u);}
            ProfileAction::AcceptTermsOfService if self.name == metadata.signer => {
                self.terms_of_service_accepted = true;
            }
            _ => {}
        }
    }
}
impl Profile {
    pub fn open(air: &Air, name: Name) -> Instance<Profile> {
        air.instances::<Profile>().list().into_values().find(|p| p.pending().name == name)
            .unwrap_or_else(|| {
                let p = air.instances::<Profile>().create(name);
                p.clone().send(ProfileAction::Initialize(Username::generate()));
                p
            })
    }
    pub fn short_name(name: Name) -> String {
        let s = name.to_string();
        if s.len() <= 20 {s} else {format!("{}...{}", &s[..14], &s[s.len() - 4..])}
    }
    pub fn for_air(air: &Air, name: Name) -> Profile {
        if let Some(q) = PublicProfile::lookup(air, name) {
            let q = q.pending();
            return Profile {
                name: q.name, username: q.username.clone(), about: q.about.clone(),
                avatar: q.avatar.clone(), init: q.initialized,
                terms_of_service_accepted: q.terms_of_service_accepted,
            };
        }
        Profile::open(air, name).pending().clone()
    }
    pub fn get(ctx: &Context, name: Name) -> Profile {Profile::for_air(&ctx.air(), name)}
    pub fn is_public(ctx: &Context, name: Name) -> bool {PublicProfile::lookup(&ctx.air(), name).is_some()}
    pub fn me(ctx: &Context) -> Profile {
        let air = ctx.air();
        if ctx.accounts.visibility() == ProfileVisibility::Public {PublicProfile::own(&air);}
        Profile::for_air(&air, air.me())
    }
    pub fn username(air: &Air, name: Name) -> String {Profile::for_air(air, name).username}
    pub fn avatar_image(&self) -> Option<Image> {self.avatar.as_ref().and_then(Media::image)}
    pub fn is_blocked(&self, ctx: &Context) -> bool {Block::is_blocked(&ctx.air(), self.name)}
    fn contacts(air: &Air) -> Vec<Profile> {
        let mut names: BTreeSet<Name> = air.instances::<ChatRoom>().list().into_values()
            .flat_map(|i| i.pending().members.clone()).collect();
        names.extend(air.instances::<PublicProfile>().list().into_values()
            .filter_map(|i| {let p = i.pending(); p.initialized.then_some(p.name)}));
        names.extend(air.instances::<Profile>().list().into_values().map(|i| i.pending().name));
        names.remove(&air.me());
        let mut contacts: Vec<Profile> = names.into_iter().map(|n| Profile::for_air(air, n)).collect();
        contacts.sort_by_key(|p| (p.username.to_lowercase(), p.name));
        contacts
    }
    fn send_action(air: &Air, vis: ProfileVisibility, target: Name, action: ProfileAction) {
        if target == air.me() && vis == ProfileVisibility::Public {
            PublicProfile::own(air).send(action);
        } else {
            Profile::open(air, target).send(action);
        }
    }
    pub fn save(ctx: &Context, target: Name, values: &[Value]) -> Result<(), String> {
        let (air, vis) = (ctx.air(), ctx.accounts.visibility());
        if target != air.me() && PublicProfile::lookup(&air, target).is_some() {return Ok(());}
        let cur = if target == air.me() {Profile::me(ctx)} else {Profile::for_air(&air, target)};
        let avatar = match values.first() {
            Some(Value::Data(Some(Data::Image(img)))) => Some(Some(Media::new(Data::Image(img.clone())))),
            Some(Value::Data(None)) => Some(None),
            _ => None,
        };
        if let Some(a) = avatar && a != cur.avatar {
            Profile::send_action(&air, vis, target, ProfileAction::ChangeAvatar(a));
        }
        if let Some(Value::String(u)) = values.get(1) && *u != cur.username {
            Profile::send_action(&air, vis, target, ProfileAction::ChangeUsername(u.clone()));
        }
        if let Some(Value::String(a)) = values.get(2) && *a != cur.about {
            Profile::send_action(&air, vis, target, ProfileAction::ChangeAbout(a.clone()));
        }
        Ok(())
    }
    fn map_contacts(ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static, sub: impl Fn(&Profile) -> Option<String>) -> Vec<ListItem> {
        let (air, open) = (ctx.air(), Rc::new(open));
        Profile::contacts(&air).into_iter().map(|p| {
            let (target, open) = (p.name, open.clone());
            ListItem {
                id: Id::hash(&target), title: p.username.clone(), subtitle: sub(&p),
                secondary: None, visual: Some(Visual::Identity(target)), badge: false,
                flair: Block::is_blocked(&air, target).then(|| ("block".into(), Tone::Danger)),
                action: Some(Action::run("Open", move |ctx| Ok(Outcome::Open(open(ctx, target))))),
            }
        }).collect()
    }
    pub fn contact_items(ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static) -> Vec<ListItem> {
        Profile::map_contacts(ctx, open, |p| Some(Profile::short_name(p.name)))
    }
    pub fn search_items(ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static) -> Vec<ListItem> {
        Profile::map_contacts(ctx, open, |p| Some(Profile::short_name(p.name)))
    }
    pub fn selectable_contacts(ctx: &Context, excluded: &[Name]) -> Vec<ListItem> {
        let air = ctx.air();
        Profile::contacts(&air).into_iter()
            .filter(|p| !excluded.contains(&p.name) && !Block::is_blocked(&air, p.name)
                && !Block::blocked(&air, p.name, air.me()))
            .map(|p| ListItem {
                id: Id::hash(&p.name), title: p.username.clone(),
                subtitle: Some(Profile::short_name(p.name)), secondary: None,
                visual: Some(Visual::Identity(p.name)), badge: false, flair: None, action: None,
            }).collect()
    }
    pub fn selected(ctx: &Context, ids: &[Id]) -> Vec<Name> {
        Profile::contacts(&ctx.air()).into_iter()
            .filter(|p| ids.contains(&Id::hash(&p.name))).map(|p| p.name).collect()
    }
    pub fn validate_contact(ctx: &Context, target: Name) -> Result<Name, String> {
        let air = ctx.air();
        if target == air.me() {return Err("You cannot add yourself as a contact.".into());}
        if Block::blocked(&air, target, air.me()) {
            return Err("This user blocked you. You cannot add them as a contact.".into());
        }
        Ok(target)
    }
    pub fn accept_terms(ctx: &Context) {
        let air = ctx.air();
        Profile::send_action(&air, ctx.accounts.visibility(), air.me(), ProfileAction::AcceptTermsOfService);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PublicProfile {
    pub name: Name,
    pub username: String,
    pub about: String,
    pub avatar: Option<Media>,
    pub initialized: bool,
    pub terms_of_service_accepted: bool,
}
impl Contract for PublicProfile {
    type Message = ProfileAction;
    type Init = ();
    type Result = ();

    fn id() -> Id {Id::hash("PublicProfile.Shared.v2")}
    fn init(_: (), metadata: Metadata) -> PublicProfile {
        PublicProfile {
            name: metadata.signer, username: String::new(), about: String::new(),
            avatar: None, initialized: false, terms_of_service_accepted: false,
        }
    }
    fn apply(&mut self, message: ProfileAction, metadata: Metadata) {
        if metadata.signer != self.name {return;}
        match message {
            ProfileAction::ChangeUsername(u) => {(self.username, self.initialized) = (u, true);}
            ProfileAction::ChangeAbout(a) => self.about = a,
            ProfileAction::ChangeAvatar(a) => self.avatar = a,
            ProfileAction::Initialize(u) if !self.initialized => {
                (self.username, self.initialized) = (u, true);
            }
            ProfileAction::AcceptTermsOfService => self.terms_of_service_accepted = true,
            _ => {}
        }
    }
}
impl PublicProfile {
    pub fn lookup(air: &Air, name: Name) -> Option<Instance<PublicProfile>> {
        air.instances::<PublicProfile>().list().into_values()
            .find(|p| {let p = p.pending(); p.name == name && p.initialized})
    }
    pub fn own(air: &Air) -> Instance<PublicProfile> {
        let p = PublicProfile::lookup(air, air.me())
            .unwrap_or_else(|| air.instances::<PublicProfile>().create(()));
        if !p.pending().initialized {p.clone().send(ProfileAction::Initialize(Username::generate()));}
        p
    }
    pub fn share_with(air: &Air, recipient: Name) {
        PublicProfile::share_of(air, air.me(), recipient);
    }
    pub fn share_of(air: &Air, owner: Name, recipient: Name) {
        if recipient == air.me() || recipient == owner {return;}
        if let Some(p) = PublicProfile::lookup(air, owner) {p.share(recipient);}
    }
    pub fn share_group(air: &Air, owners: &[Name], recipients: &[Name]) {
        let me = air.me();
        for &owner in owners {
            let Some(profile) = PublicProfile::lookup(air, owner) else {continue;};
            for &recipient in recipients {
                if recipient != me && recipient != owner {profile.share(recipient);}
            }
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Block {
    pub blocker: Name, // if this is me, then i blocked someone else
    pub blocked: Name, // if this is me, then i have been blocked
    pub is_blocked: bool, // so the user can be unblocked
}
impl Contract for Block {
    type Message = bool;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Block.v2")}
    fn init(blocked: Name, metadata: Metadata) -> Block {
        Block {blocker: metadata.signer, blocked, is_blocked: true}
    }
    fn apply(&mut self, blocked: bool, metadata: Metadata) {
        if metadata.signer == self.blocker {self.is_blocked = blocked;}
    }
}
impl Block {
    pub fn blocked(air: &Air, blocker: Name, blocked: Name) -> bool {
        air.instances::<Block>().list().into_values()
            .any(|i| {let b = i.pending(); b.blocker == blocker && b.blocked == blocked && b.is_blocked})
    }
    fn is_blocked(air: &Air, recipient: Name) -> bool {Block::blocked(air, air.me(), recipient)}
    pub fn set(ctx: &Context, recipient: Name, blocked: bool) {
        let air = ctx.air();
        air.instances::<Block>().list().into_values()
            .find(|i| {let b = i.pending(); b.blocker == air.me() && b.blocked == recipient})
            .unwrap_or_else(|| {
                let b = air.instances::<Block>().create(recipient);
                if recipient != air.me() {b.share(recipient);}
                b
            }).send(blocked);
    }
}

struct Username;
impl Username {
    fn generate() -> String {
        let mut rng = rand::thread_rng();
        [
            if rng.gen_bool(0.5) {include_str!("../../usernames/adjectives.txt")}
            else {include_str!("../../usernames/verbs.txt")},
            if rng.gen_bool(0.5) {include_str!("../../usernames/animals.txt")}
            else {include_str!("../../usernames/foods.txt")},
        ].into_iter()
            .map(|s| s.lines().map(str::trim).filter(|l| !l.is_empty()).choose(&mut rng).unwrap())
            .flat_map(|w| w.split([' ', '-']).filter(|p| !p.is_empty()))
            .flat_map(|p| {let mut c = p.chars(); c.next().unwrap().to_uppercase().chain(c)})
            .collect()
    }
}
