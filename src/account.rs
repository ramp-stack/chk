use air::{Secret, live::Air};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, fmt, rc::Rc};
use crate::{Display, link::ProfileVisibility, profile::{Profile, PublicProfile}};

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
}
impl fmt::Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts").field("count", &self.0.borrow().profiles.len()).finish()
    }
}

pub struct TermsOfService;
impl TermsOfService {
    pub fn accepted(profile: &crate::profile::Profile, owner: crate::Name) -> bool {
        profile.name == owner && profile.terms_of_service_accepted
    }
    pub fn content(terms: Vec<(String, String)>) -> Vec<Display> {
        terms.into_iter().flat_map(|(title, text)| [Display::Label(title), Display::Text(text)]).collect()
    }
    pub fn accept(air: &Air, owner: crate::Name) -> bool {
        if air.me() != owner {return false;}
        let profile = crate::profile::Profile::open(air, owner);
        profile.clone().send(crate::profile::ProfileAction::AcceptTermsOfService);
        true
    }
}
