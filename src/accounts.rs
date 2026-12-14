use air::Secret;
use prism::air::Air;
use prism::drawable::Drawable;
use prism::events::{ChangeHandler, ChildEvent, DynEvent, Event, ListenCallback, ListenFuture};
use prism::hardware::{Data, Hardware};
use ptsd::navigation::NavigationEvent;
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, fmt, marker::PhantomData, rc::Rc};

use crate::air::link::DeviceLink;
use crate::profile::{Profile, PublicProfile};
use crate::{
    Action, App, AvatarPurpose, Bumper, Context, Display, Flow, FormComplete, FormItem, FormValues,
    ListItem, ListWatch, Watch, Offset, Page, Theme,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ProfileVisibility {Private, Public}

#[derive(Clone, Debug)]
pub enum AccountEvent {Switch(usize), Create(ProfileVisibility), Import(DeviceLink)}
impl Event for AccountEvent {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

#[derive(Clone)]
pub struct Accounts(Rc<RefCell<AccountState>>);

impl Accounts {
    pub fn get(ctx: &Context) -> Option<Accounts> {ctx.resource()}

    pub fn can_switch(&self) -> bool {self.0.borrow().profiles.len() > 1}

    pub fn visibility(&self) -> ProfileVisibility {
        let state = self.0.borrow();
        state.profiles[state.selected].visibility
    }

    pub fn badge(&self, ctx: &Context, badge: fn(&Air, &Hardware) -> Watch<bool>) -> Watch<bool> {
        let state = self.0.borrow();
        let badges = state.profiles.iter().enumerate().filter(|(index, _)| *index != state.selected)
            .map(|(_, profile)| RefCell::new(badge(&profile.air, &ctx.hardware)))
            .collect::<Vec<_>>();
        if badges.is_empty() {return false.into();}
        Watch::new(badges, async |badges| {
            let mut waits = badges.iter_mut().map(|badge| Box::pin(badge.get_mut().changed()))
                .collect::<Vec<_>>();
            ChangeHandler::wait(&mut waits).await;
        }, |badges| {
            let mut visible = false;
            for badge in badges {visible |= badge.borrow_mut().value();}
            visible
        })
    }

    pub fn picker(&self, ctx: &Context, badge: fn(&Air, &Hardware) -> Watch<bool>) -> Page {
        let accounts = self.clone();
        let watchers = self.0.borrow().profiles.iter().map(|profile| (
            (ListWatch::new(profile.air.instances::<Profile>()),
             ListWatch::new(profile.air.instances::<PublicProfile>())),
            badge(&profile.air, &ctx.hardware),
        )).collect::<Vec<_>>();
        Page::watching(watchers, move |_: &mut Context, _: &Theme, updates: Vec<(_, bool)>| {
            let state = accounts.0.borrow();
            let items = state.profiles.iter().enumerate().map(|(index, account)| {
                account.item(index, index == state.selected, updates[index].1)
            }).collect();
            let app = state.app.clone();
            drop(state);
            Page::display("Profiles", vec![Display::list(None, items, None)], None,
                Bumper::stack(
                    Some("Create"), Action::flow(Flow::new(vec![Accounts::create_page()])).get(),
                    Some(("Link".into(), Action::deferred_flow(move |_: &mut Context, theme: &Theme| {
                        Flow::new(vec![DeviceLink::scan(app.clone(), theme)])
                    }).get())),
                ), Offset::Start)
        })
    }

    pub fn picker_action(&self, badge: fn(&Air, &Hardware) -> Watch<bool>) -> Action {
        let accounts = self.clone();
        Action::deferred_flow(move |ctx: &mut Context, _: &Theme| Flow::from(accounts.picker(ctx, badge)))
    }

    pub fn link_action(&self) -> Action {
        let accounts = self.clone();
        Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            let state = accounts.0.borrow();
            let visibility = state.profiles[state.selected].visibility;
            let app = state.app.clone();
            drop(state);
            Flow::from(DeviceLink::show(ctx, visibility, app))
        })
    }

    pub fn create_page() -> Page {
        let submit = Box::new(move |_: &mut Context, values: &FormValues| {
            let Some(crate::State::Enumerator(index)) = values.get(0) else {
                return FormComplete::Stay;
            };
            let visibility = [ProfileVisibility::Private, ProfileVisibility::Public][*index];
            FormComplete::Action(Action::custom(
                move |ctx: &mut Context, _: &Theme| ctx.emit(AccountEvent::Create(visibility)),
            ))
        });
        Page::form(vec![FormItem::new("New Profile", crate::Input::enumerator((vec![
            (
                "Private",
                "Your profile details stay private. Others can personalize how you appear to them.",
            ),
            (
                "Public",
                "Anyone can view your profile information. Updates are visible to other people.",
            ),
        ]).into_iter().map(|(title, data)| (title.to_string(), data.to_string())).collect()), crate::InputValidation::optional())], Some(submit))
    }

    pub fn load(ctx: &Context, app: String) -> Accounts {
        let key = format!("chk.accounts.v1.{}", ctx.air.me());
        let stored = match ctx.hardware.get_cache(&key) {
            Some(value) => serde_json::from_str::<StoredAccounts>(
                &String::try_from(value).unwrap(),
            ).unwrap(),
            None => StoredAccounts {profiles: vec![(None, ProfileVisibility::Private)], selected: 0},
        };
        let profiles = stored.profiles.into_iter().map(|(secret, visibility)| {
            let air = match &secret {
                Some(secret) => ctx.air.with_identity(secret.clone()), None => ctx.air.clone(),
            };
            Account {secret, visibility, air}
        }).collect();
        Accounts(Rc::new(RefCell::new(AccountState {key, app, profiles, selected: stored.selected})))
    }

    pub fn active(&self) -> Air {
        let state = self.0.borrow();
        state.profiles[state.selected].air.clone()
    }

    pub fn loading(&self) -> bool {
        let state = self.0.borrow();
        let account = &state.profiles[state.selected];
        account.secret.is_some() && match account.visibility {
            ProfileVisibility::Private => !account.air.instances::<Profile>().list().values()
                .any(|profile| profile.pending().name == Some(account.air.me())),
            ProfileVisibility::Public => PublicProfile::find(&account.air, account.air.me()).is_none(),
        }
    }

    pub fn import(&self, ctx: &Context, link: &DeviceLink) -> Result<(), String> {
        let (secret, visibility) = link.credentials()?;
        self.0.borrow_mut().insert(ctx, secret, visibility)?;
        link.imported();
        Ok(())
    }

    pub fn loading_page() -> Page {
        Page::display("Profile", vec![Display::instructions("Loading profile...")],
            None, Bumper::None, Offset::Center)
    }
}

impl fmt::Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts").field("count", &self.0.borrow().profiles.len()).finish()
    }
}

pub struct AccountHost<A: App> {
    inner: Box<dyn Drawable>,
    accounts: Accounts,
    theme: Theme,
    loading: Option<Air>,
    prepared: Option<Box<dyn Drawable>>,
    app: PhantomData<A>,
}

impl<A: App> AccountHost<A> {
    pub fn new(ctx: &mut Context) -> AccountHost<A> {
        let accounts = Accounts::load(ctx, A::name());
        ctx.air = accounts.active();
        ctx.set_resource(accounts.clone());
        let loading = accounts.loading().then(|| ctx.air.clone());
        let (inner, theme) = if loading.is_some() {
            let theme = A::new(ctx).theme();
            (Accounts::loading_page().build(ctx, &theme, None, 1) as Box<dyn Drawable>, theme)
        } else {(A::new(ctx).build(ctx), ctx.resource::<Theme>().unwrap())};
        AccountHost {inner, accounts, theme, loading, prepared: None, app: PhantomData}
    }

    pub fn reload(&mut self, ctx: &mut Context) {
        ctx.hardware.keyboard().hide();
        // Events queued by the previous page must not act on the new account.
        drop(ctx.events());
        ctx.air = self.accounts.active();
        self.loading = self.accounts.loading().then(|| ctx.air.clone());
        self.prepared = None;
        self.inner = if self.loading.is_some() {
            Accounts::loading_page().build(ctx, &self.theme, None, 1)
        } else {A::new(ctx).build(ctx)};
        if self.loading.is_none() {self.theme = ctx.resource::<Theme>().unwrap();}
    }
}

impl<A: App> Clone for AccountHost<A> {
    fn clone(&self) -> Self {
        AccountHost {
            inner: self.inner.clone(), accounts: self.accounts.clone(), theme: self.theme.clone(),
            loading: self.loading.clone(),
            prepared: self.prepared.clone(), app: PhantomData,
        }
    }
}
impl<A: App> fmt::Debug for AccountHost<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.debug_struct("AccountHost").finish()}
}
impl<A: App> crate::Controller for AccountHost<A> {
    fn view(&self) -> &dyn Drawable {self.inner.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.inner.as_mut()}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if self.loading.is_some() && (event.is::<NavigationEvent>() || event.is::<AccountEvent>()) {
            return vec![];
        }
        if let Some(change) = event.downcast_ref::<AccountEvent>() {
            let result = match change {
                AccountEvent::Import(link) => {
                    if !link.active(ctx) {return vec![];}
                    self.accounts.import(ctx, link)
                }
                AccountEvent::Switch(index) => self.accounts.0.borrow_mut().save(ctx, *index, None),
                AccountEvent::Create(visibility) => self.accounts.0.borrow_mut().create(ctx, *visibility),
            };
            if let Err(error) = result {
                ctx.emit(NavigationEvent::Error(error));
                return vec![];
            }
            self.reload(ctx);
        } else {return vec![event];}
        vec![]
    }
    fn changed(&mut self) -> ListenFuture<'_, dyn crate::Controller> {
        Box::pin(async move {
            if let Some(air) = &self.loading {
                if self.prepared.is_none() {
                    air.instances::<Profile>();
                    air.instances::<PublicProfile>();
                }
                air.loaded().await;
                return Box::new(|target: &mut dyn crate::Controller, ctx: &mut Context| {
                    let target = target.downcast_mut::<AccountHost<A>>().unwrap();
                    let Some(interface) = target.prepared.take() else {
                        // Building requests the contracts used by this app's features.
                        // Keep the loading page until those requests finish too.
                        target.prepared = Some(A::new(ctx).build(ctx));
                        target.theme = ctx.resource::<Theme>().unwrap();
                        return;
                    };
                    target.inner = interface;
                    target.loading = None;
                }) as ListenCallback<dyn crate::Controller>;
            }
            let callback = self.inner.as_mut().changed().await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.downcast_mut::<AccountHost<A>>().unwrap().inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback<dyn crate::Controller>
        })
    }
}

#[derive(Serialize, Deserialize)]
struct StoredAccounts {
    profiles: Vec<(Option<Secret>, ProfileVisibility)>,
    selected: usize,
}

struct Account {
    secret: Option<Secret>,
    visibility: ProfileVisibility,
    air: Air,
}
impl Account {
    pub fn item(&self, index: usize, current: bool, badge: bool) -> ListItem {
        let (label, avatar) = match self.visibility {
            ProfileVisibility::Public => {
                let profile = PublicProfile::me(&self.air);
                let profile = profile.pending();
                (profile.username.clone(), profile.avatar.clone())
            }
            ProfileVisibility::Private => {
                let profile = Profile::for_air(&self.air, self.air.me());
                let profile = profile.pending();
                (profile.username.clone(), profile.avatar.clone())
            }
        };
        let action = (!current).then(|| {
            Action::flow(Flow::action_target(
                ("Switch profile", &format!("Switch to {label}?")),
                Display::avatar(avatar.clone(), AvatarPurpose::None),
                ("Switch", Action::custom(move |ctx: &mut Context, _: &Theme| {
                    ctx.emit(AccountEvent::Switch(index));
                })), ("Cancel", Action::None), None,
            ))
        });
        ListItem::avatar(avatar, &label, match self.visibility {
            ProfileVisibility::Private => "Private", ProfileVisibility::Public => "Public",
        },
            current.then_some("Current"), action, badge, None)
    }
}

struct AccountState {
    key: String,
    app: String,
    profiles: Vec<Account>,
    selected: usize,
}
impl AccountState {
    pub fn save(&mut self, ctx: &Context, selected: usize, addition: Option<(Secret, ProfileVisibility)>) -> Result<(), String> {
        let mut profiles = self.profiles.iter().map(|profile| {
            (profile.secret.clone(), profile.visibility)
        }).collect::<Vec<_>>();
        if let Some((secret, visibility)) = &addition {
            profiles.push((Some(secret.clone()), *visibility));
        }
        if selected >= profiles.len() {return Err("This profile is unavailable.".into());}
        ctx.hardware.set_cache(&self.key, &Data::Text(
            serde_json::to_string(&StoredAccounts {profiles, selected}).unwrap(),
        ))?;
        if let Some((secret, visibility)) = addition {
            let air = self.profiles[0].air.with_identity(secret.clone());
            self.profiles.push(Account {secret: Some(secret), visibility, air});
        }
        self.selected = selected;
        Ok(())
    }

    pub fn create(&mut self, ctx: &Context, visibility: ProfileVisibility) -> Result<(), String> {
        let secret = Secret::new();
        let air = ctx.air.with_identity(secret.clone());
        match visibility {
            ProfileVisibility::Private => {Profile::for_air(&air, air.me());}
            ProfileVisibility::Public => {PublicProfile::me(&air);}
        }
        self.insert(ctx, secret, visibility)
    }

    pub fn insert(&mut self, ctx: &Context, secret: Secret, visibility: ProfileVisibility) -> Result<(), String> {
        let index = self.profiles.iter().position(|profile| profile.air.me() == secret.name())
            .unwrap_or(self.profiles.len());
        self.save(ctx, index, (index == self.profiles.len()).then_some((secret, visibility)))
    }
}
