use air::{Id, Name, Secret};
use maverick_os::{Data, Hardware};
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, rc::Rc};

use crate::{Action, Context, ListItem, Outcome, Visual};
use super::{
    link::DeviceLink, messages::ChatRoom,
    profile::{Profile, ProfileVisibility, PublicProfile},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub secret: Option<Secret>,
    pub visibility: ProfileVisibility,
}

#[derive(Clone)]
pub struct Accounts(Rc<RefCell<AccountState>>);
impl Accounts {
    pub fn initialize(base: Name, hardware: &Hardware, visibility: ProfileVisibility) {
        let key = format!("chk.accounts.v1.{base}");
        if hardware.get_cache(&key).is_some() {return;}
        let stored = StoredAccounts {profiles: vec![Account {secret: None, visibility}], selected: 0};
        hardware.set_cache(&key, &Data::Text(serde_json::to_string(&stored).unwrap())).unwrap();
    }

    pub fn load(base: Name, hardware: &Hardware) -> Accounts {
        let key = format!("chk.accounts.v1.{base}");
        let stored = match hardware.get_cache(&key) {
            Some(Data::Text(text)) => serde_json::from_str::<StoredAccounts>(&text).unwrap(),
            _ => StoredAccounts {
                profiles: vec![Account {secret: None, visibility: ProfileVisibility::Public}],
                selected: 0,
            },
        };
        Accounts(Rc::new(RefCell::new(AccountState {
            key, profiles: stored.profiles, selected: stored.selected, link: None,
        })))
    }
    pub fn current(&self) -> Account {
        let s = self.0.borrow();
        s.profiles[s.selected].clone()
    }
    pub fn profiles(&self) -> Vec<Account> {self.0.borrow().profiles.clone()}
    pub fn visibility(&self) -> ProfileVisibility {self.current().visibility}
    pub fn switch(&self, index: usize, hardware: &Hardware) {
        self.0.borrow_mut().update(index, None, hardware);
    }
    pub fn create(&self, ctx: &Context, visibility: ProfileVisibility) {
        let secret = Secret::new();
        let air = ctx.air_for(&Account {secret: Some(secret.clone()), visibility});
        match visibility {
            ProfileVisibility::Private => {Profile::open(&air, air.me());}
            ProfileVisibility::Public => {PublicProfile::own(&air);}
        }
        self.insert(ctx, secret, visibility);
    }
    pub fn insert(&self, ctx: &Context, secret: Secret, visibility: ProfileVisibility) {
        let mut state = self.0.borrow_mut();
        let name = secret.name();
        let index = state.profiles.iter()
            .position(|a| a.secret.as_ref().map_or_else(|| ctx.base_name(), Secret::name) == name)
            .unwrap_or(state.profiles.len());
        let add = (index == state.profiles.len()).then_some(Account {secret: Some(secret), visibility});
        state.update(index, add, &ctx.hardware);
    }
    pub fn set_link(&self, link: DeviceLink) {self.0.borrow_mut().link = Some(link);}
    pub fn link(&self) -> Option<DeviceLink> {self.0.borrow().link.clone()}
    pub fn take_link(&self) -> Option<DeviceLink> {self.0.borrow_mut().link.take()}
    pub fn has_other_unread(&self, ctx: &Context) -> bool {
        let state = self.0.borrow();
        state.profiles.iter().enumerate().any(|(i, a)| {
            i != state.selected && ChatRoom::has_unread_air(&ctx.air_for(a))
        })
    }
    pub fn profile_items(&self, ctx: &Context) -> Vec<ListItem> {
        let state = self.0.borrow();
        state.profiles.iter().enumerate().map(|(i, a)| {
            let air = ctx.air_for(a);
            if a.visibility == ProfileVisibility::Public {PublicProfile::own(&air);}
            let p = Profile::for_air(&air, air.me());
            let (active, accounts) = (i == state.selected, self.clone());
            let subtitle = match a.visibility {ProfileVisibility::Private => "Private", ProfileVisibility::Public => "Public"};
            ListItem {
                id: Id::hash(&p.name), title: p.username.clone(),
                subtitle: Some(subtitle.into()),
                secondary: active.then(|| "Current".into()),
                visual: Some(p.avatar_image().map(Visual::Image).unwrap_or_else(|| Visual::Icon("profile".into()))),
                badge: ChatRoom::has_unread_air(&air), flair: None,
                action: (!active).then(|| Action::run("Switch profile", move |ctx| {
                    accounts.switch(i, &ctx.hardware);
                    Ok(Outcome::None)
                })),
            }
        }).collect()
    }
}

#[derive(Serialize, Deserialize)]
struct StoredAccounts {
    profiles: Vec<Account>,
    selected: usize,
}

struct AccountState {
    key: String,
    profiles: Vec<Account>,
    selected: usize,
    link: Option<DeviceLink>,
}
impl AccountState {
    fn update(&mut self, selected: usize, add: Option<Account>, hardware: &Hardware) {
        if let Some(account) = add {self.profiles.push(account);}
        let stored = StoredAccounts {profiles: self.profiles.clone(), selected};
        let _ = hardware.set_cache(&self.key, &Data::Text(serde_json::to_string(&stored).unwrap()));
        self.selected = selected;
        self.link = None;
    }
}
