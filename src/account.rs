use air::{Secret, live::Air};
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, rc::Rc};

use crate::{
    Action, Data, Hardware, ListItem,
    link::ProfileVisibility,
    messages::ChatRoom,
    profile::{Profile, PublicProfile},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StoredAccounts {
    pub profiles: Vec<(Option<Secret>, ProfileVisibility)>,
    pub selected: usize,
}

#[derive(Clone, Debug)]
pub struct Account {
    pub secret: Option<Secret>,
    pub visibility: ProfileVisibility,
    pub air: Air,
}

#[derive(Clone, Debug)]
pub struct AccountState {
    pub key: String,
    pub app: String,
    pub profiles: Vec<Account>,
    pub selected: usize,
}
impl AccountState {
    pub fn load(
        base: Air, app: String, read: impl FnOnce(&str) -> Option<String>,
    ) -> Self {
        let key = format!("chk.accounts.v1.{}", base.me());
        let stored = read(&key).map(|value| serde_json::from_str::<StoredAccounts>(&value).unwrap())
            .unwrap_or(StoredAccounts {profiles: vec![(None, ProfileVisibility::Private)], selected: 0});
        AccountState {
            key, app, selected: stored.selected,
            profiles: stored.profiles.into_iter().map(|(secret, visibility)| Account {
                air: secret.as_ref().map_or_else(|| base.clone(), |secret| base.with_identity(secret.clone())),
                secret, visibility,
            }).collect(),
        }
    }
    pub fn update(
        &mut self, selected: usize, addition: Option<(Secret, ProfileVisibility)>,
        persist: impl FnOnce(&str, String),
    ) {
        let mut profiles = self.profiles.iter().map(|profile| (profile.secret.clone(), profile.visibility)).collect::<Vec<_>>();
        if let Some((secret, visibility)) = &addition {profiles.push((Some(secret.clone()), *visibility));}
        persist(&self.key, serde_json::to_string(&StoredAccounts {profiles, selected}).unwrap());
        if let Some((secret, visibility)) = addition {
            self.profiles.push(Account {air: self.profiles[self.selected].air.with_identity(secret.clone()), secret: Some(secret), visibility});
        }
        self.selected = selected;
    }
    pub fn insert_with(
        &mut self, secret: Secret, visibility: ProfileVisibility,
        persist: impl FnOnce(&str, String),
    ) {
        let index = self.profiles.iter().position(|profile| profile.air.me() == secret.name())
            .unwrap_or(self.profiles.len());
        self.update(index, (index == self.profiles.len()).then_some((secret, visibility)), persist);
    }
    pub fn create_with(
        &mut self, visibility: ProfileVisibility, persist: impl FnOnce(&str, String),
    ) {
        let secret = Secret::new();
        let air = self.profiles[self.selected].air.with_identity(secret.clone());
        match visibility {
            ProfileVisibility::Private => {Profile::open(&air, air.me());}
            ProfileVisibility::Public => {PublicProfile::own(&air);}
        }
        self.insert_with(secret, visibility, persist);
    }
}

#[derive(Clone)]
pub struct Accounts(pub Rc<RefCell<AccountState>>);
impl Accounts {
    pub fn can_switch(&self) -> bool {self.0.borrow().profiles.len() > 1}
    pub fn visibility(&self) -> ProfileVisibility {
        let state = self.0.borrow();
        state.profiles[state.selected].visibility
    }
    pub fn active(&self) -> Air {
        let state = self.0.borrow();
        state.profiles[state.selected].air.clone()
    }
    pub fn loading(&self) -> bool {
        let state = self.0.borrow();
        let account = &state.profiles[state.selected];
        account.secret.is_some() && match account.visibility {
            ProfileVisibility::Private => !account.air.instances::<Profile>().list().into_values()
                .any(|profile| profile.pending().name == account.air.me()),
            ProfileVisibility::Public => PublicProfile::lookup(&account.air, account.air.me()).is_none(),
        }
    }
    pub fn load(air: &Air, app: impl Into<String>, hardware: &Hardware) -> Accounts {
        let state = AccountState::load(air.clone(), app.into(), |key| {
            match hardware.get_cache(key) {
                Some(Data::Text(text)) => Some(text),
                _ => None,
            }
        });
        Accounts(Rc::new(RefCell::new(state)))
    }
    pub fn switch(&self, index: usize, hardware: &Hardware) -> Result<(), String> {
        let len = {self.0.borrow().profiles.len()};
        if index >= len {return Err("Profile not found".into());}
        self.0.borrow_mut().update(index, None, |key, value| {
            let _ = hardware.set_cache(key, &Data::Text(value));
        });
        Ok(())
    }
    pub fn create(&self, visibility: ProfileVisibility, hardware: &Hardware) {
        self.0.borrow_mut().create_with(visibility, |key, value| {
            let _ = hardware.set_cache(key, &Data::Text(value));
        });
    }
    pub fn insert(&self, secret: Secret, visibility: ProfileVisibility, hardware: &Hardware) {
        self.0.borrow_mut().insert_with(secret, visibility, |key, value| {
            let _ = hardware.set_cache(key, &Data::Text(value));
        });
    }
    pub fn profiles(&self, hardware: &Hardware) -> Vec<(usize, Profile, bool, bool)> {
        let state = self.0.borrow();
        state.profiles.iter().enumerate().map(|(index, account)| {
            let profile = Profile::get(&account.air, account.air.me());
            (index, profile, index == state.selected, ChatRoom::has_unread(&account.air, hardware))
        }).collect()
    }
    pub fn has_other_unread(&self, hardware: &Hardware) -> bool {
        let state = self.0.borrow();
        state.profiles.iter().enumerate().any(|(index, account)| {
            index != state.selected && ChatRoom::has_unread(&account.air, hardware)
        })
    }
    pub fn profile_items(&self, hardware: &Hardware) -> Vec<ListItem> {
        self.profiles(hardware).into_iter().map(|(index, profile, active, unread)| {
            let switch_accounts = self.clone();
            ListItem {
                title: profile.username.clone(),
                subtitle: Some(if active {"Active".into()} else {Profile::short_name(profile.name)}),
                secondary: None,
                avatar: profile.avatar_image(),
                badge: unread,
                action: Some(Action::run("Switch profile", move |ctx| {
                    switch_accounts.switch(index, &ctx.hardware)?;
                    Ok(None)
                })),
            }
        }).collect()
    }
}
pub struct TermsOfService;
impl TermsOfService {
    pub fn accepted(profile: &crate::profile::Profile, owner: crate::Name) -> bool {
        profile.name == owner && profile.terms_of_service_accepted
    }
    pub fn accept(air: &Air, owner: crate::Name) -> bool {
        if air.me() != owner {return false;}
        let profile = crate::profile::Profile::open(air, owner);
        profile.clone().send(crate::profile::ProfileAction::AcceptTermsOfService);
        true
    }
}
