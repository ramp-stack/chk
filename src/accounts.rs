use air::Secret;
use futures::{StreamExt, stream::FuturesUnordered};
use prism::air::Air;
use prism::drawable::{Drawable, Instruction, LayoutTree, Offset as DrawOffset, Rect};
use prism::events::{ChildEvent, DynEvent, Event, ListenCallback, ListenFuture};
use prism::hardware::{Data, Hardware};
use ptsd::navigation::NavigationEvent;
use serde::{Deserialize, Serialize};

use std::{any::Any, cell::RefCell, fmt, marker::PhantomData, rc::Rc};

use crate::design_system::Footer;
use crate::profiles::{Profile, PublicProfile};
use crate::{
    Action, App, AvatarPurpose, Bumper, Context, Display, Flow, FormComplete, FormItem, FormValues,
    ListItem, ListWatch, Value, Offset, Page, PageType, Theme,
};

mod link;
use link::{DeviceLink, LinkOpened};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ProfileVisibility {Private, Public}

#[derive(Clone)]
pub struct Accounts(Rc<RefCell<AccountState>>);

impl Accounts {
    pub fn get(ctx: &Context) -> Option<Accounts> {ctx.resource()}

    pub fn can_switch(&self) -> bool {self.0.borrow().profiles.len() > 1}

    pub fn visibility(&self) -> ProfileVisibility {
        let state = self.0.borrow();
        state.profiles[state.selected].visibility
    }

    pub fn badge(&self, ctx: &Context, badge: fn(&Air, &Hardware) -> Value<bool>) -> Value<bool> {
        let state = self.0.borrow();
        let badges = state.profiles.iter().enumerate().filter(|(index, _)| *index != state.selected)
            .map(|(_, profile)| RefCell::new(badge(&profile.air, &ctx.hardware)))
            .collect::<Vec<_>>();
        if badges.is_empty() {return false.into();}
        Value::watch(badges, async |badges| {
            let mut waits = badges.iter_mut().map(|badge| Box::pin(badge.get_mut().changed()))
                .collect::<FuturesUnordered<_>>();
            waits.next().await;
        }, |badges, _| badges.iter().fold(false, |visible, badge| badge.borrow_mut().value() || visible))
    }

    pub fn picker(&self, ctx: &Context, badge: fn(&Air, &Hardware) -> Value<bool>) -> Page {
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
            let create = Action::flow(Flow::new(vec![Accounts::create_page()]));
            let link = Action::deferred_flow(move |_: &mut Context, theme: &Theme| {
                Flow::new(vec![DeviceLink::scan(app.clone(), theme)])
            });
            PageType::display("Profiles", vec![Display::list(None, items, None)], None,
                Bumper::Footer(Footer::stack(
                    Some("Create"), create.get(), Some(("Link".into(), link.get())),
                )), Offset::Start)
        })
    }

    pub fn picker_action(&self, badge: fn(&Air, &Hardware) -> Value<bool>) -> Action {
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
        let item = FormItem::enumerator("New Profile", vec![
            (
                "Private",
                "Your profile details stay private. Others can personalize how you appear to them.",
            ),
            (
                "Public",
                "Anyone can view your profile information. Updates are visible to other people.",
            ),
        ]);
        let submit = Box::new(move |_: &mut Context, values: &FormValues| {
            let Some(crate::State::Enumerator(index)) = values.get(0) else {
                return FormComplete::Stay;
            };
            let visibility = [ProfileVisibility::Private, ProfileVisibility::Public][*index];
            FormComplete::Action(Action::custom(
                move |ctx: &mut Context, _: &Theme| ctx.emit(AccountEvent::Create(visibility)),
            ))
        });
        Page::from(PageType::form(vec![item], Some(submit)))
    }

    pub fn load(ctx: &Context, app: String) -> Accounts {
        let key = format!("chk.accounts.v1.{}", ctx.air.me());
        let stored = match ctx.hardware.get_cache(&key) {
            Some(Data::Text(value)) => serde_json::from_str::<StoredAccounts>(&value)
                .expect("Invalid saved profiles"),
            None => StoredAccounts {profiles: vec![(None, ProfileVisibility::Private)], selected: 0},
            Some(_) => panic!("Invalid saved profile data"),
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

    pub fn linking(&self, ctx: &Context) -> bool {
        let state = self.0.borrow();
        match ctx.hardware.get_cache(&format!("{}.linking", state.key)) {
            Some(Data::Text(name)) => name == state.profiles[state.selected].air.me().to_string(),
            None => false,
            Some(_) => panic!("Invalid profile linking state"),
        }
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
    link: Option<DeviceLink>,
    loading: Option<Air>,
    prepared: Option<Box<dyn Drawable>>,
    app: PhantomData<A>,
}

impl<A: App> AccountHost<A> {
    pub fn new(ctx: &mut Context) -> AccountHost<A> {
        let accounts = Accounts::load(ctx, A::name());
        ctx.air = accounts.active();
        ctx.set_resource(accounts.clone());
        let loading = accounts.linking(ctx).then(|| ctx.air.clone());
        let (inner, theme) = if loading.is_some() {
            let app = A::new(ctx);
            let theme = app.theme();
            (DeviceLink::loading_page(&theme).build(ctx, &theme, None, 1), theme)
        } else {
            let inner = A::new(ctx).build(ctx);
            (inner, ctx.resource::<Theme>().unwrap())
        };
        AccountHost {inner, accounts, theme, link: None, loading, prepared: None, app: PhantomData}
    }

    pub fn reload(&mut self, ctx: &mut Context) {
        ctx.hardware.keyboard().hide();
        // Events queued by the previous page must not act on the new account.
        drop(ctx.events());
        ctx.air = self.accounts.active();
        self.loading = self.accounts.linking(ctx).then(|| ctx.air.clone());
        self.prepared = None;
        self.inner = if self.loading.is_some() {
            DeviceLink::loading_page(&self.theme).build(ctx, &self.theme, None, 1)
        } else {A::new(ctx).build(ctx)};
        if self.loading.is_none() {self.theme = ctx.resource::<Theme>().unwrap();}
    }
}

impl<A: App> Clone for AccountHost<A> {
    fn clone(&self) -> Self {
        AccountHost {
            inner: self.inner.clone(), accounts: self.accounts.clone(), theme: self.theme.clone(),
            link: self.link.clone(), loading: self.loading.clone(),
            prepared: self.prepared.clone(), app: PhantomData,
        }
    }
}
impl<A: App> fmt::Debug for AccountHost<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.debug_struct("AccountHost").finish()}
}
impl<A: App> Drawable for AccountHost<A> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn viewport(&mut self, layout: &LayoutTree, offset: DrawOffset, bound: Rect) {
        self.inner.viewport(layout, offset, bound);
    }
    fn draw(&self, layout: &LayoutTree, offset: DrawOffset, bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        if self.loading.is_some() && (event.downcast_ref::<NavigationEvent>().is_some()
            || event.downcast_ref::<AccountEvent>().is_some()
            || event.downcast_ref::<LinkOpened>().is_some()) {return;}
        if let Some(LinkOpened(link)) = event.downcast_ref::<LinkOpened>() {
            if !link.active() || link.owner() != ctx.air.me() {
                link.cancel();
                return;
            }
            if let Some(previous) = self.link.take() && !previous.same(link) {previous.cancel();}
            self.link = Some(link.clone());
            if link.receiving() {
                ctx.hardware.keyboard().hide();
                drop(ctx.events());
                self.inner = link.page().build(ctx, &self.theme, None, 1);
                return;
            }
            self.inner.event(ctx, layout, event);
            return;
        }
        if event.downcast_ref::<NavigationEvent>().is_some() && let Some(link) = self.link.take() {
            link.cancel();
            if link.receiving() {
                self.reload(ctx);
                return;
            }
        }
        if let Some(change) = event.downcast_ref::<AccountEvent>() {
            let result = match change {
                AccountEvent::Import(link) => {
                    if !self.link.as_ref().is_some_and(|active| active.same(link)) {return;}
                    link.credentials(ctx).and_then(|(secret, visibility)| {
                        self.accounts.0.borrow_mut().import(ctx, secret, visibility)
                    }).map(|()| link.imported())
                }
                AccountEvent::Switch(index) => self.accounts.0.borrow_mut().save(ctx, *index, None),
                AccountEvent::Create(visibility) => {
                    self.accounts.0.borrow_mut().insert(ctx, Secret::new(), *visibility)
                }
            };
            if let Err(error) = result {
                if let Some(link) = &self.link && link.receiving() {
                    link.cancel();
                    self.inner = DeviceLink::error(&error).build(ctx, &self.theme, None, 1);
                } else {ctx.emit(NavigationEvent::Error(error));}
                return;
            }
            if let Some(link) = self.link.take() {link.cancel();}
            self.reload(ctx);
        } else {self.inner.event(ctx, layout, event);}
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            if let Some(air) = &self.loading {
                if self.prepared.is_none() {
                    air.instances::<Profile>();
                    air.instances::<PublicProfile>();
                }
                air.loaded().await;
                return Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                    let target = target.downcast_mut::<AccountHost<A>>().unwrap();
                    let Some(interface) = target.prepared.take() else {
                        // Building requests the contracts used by this app's features.
                        // Keep the loading page until those requests finish too.
                        target.prepared = Some(A::new(ctx).build(ctx));
                        target.theme = ctx.resource::<Theme>().unwrap();
                        return;
                    };
                    target.inner = interface;
                    let key = format!("{}.linking", target.accounts.0.borrow().key);
                    ctx.hardware.set_cache(&key, &Data::Text(String::new()))
                        .expect("Could not save completed profile link");
                    target.loading = None;
                }) as ListenCallback;
            }
            let callback = self.inner.as_mut().changed().await;
            Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                let target = target.downcast_mut::<AccountHost<A>>().unwrap();
                callback(target.inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback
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
        let public = match self.visibility {
            ProfileVisibility::Public => PublicProfile::find(&self.air, self.air.me()),
            ProfileVisibility::Private => None,
        };
        let (label, avatar) = match public {
            Some(profile) => {
                let profile = profile.pending();
                (profile.username.clone(), profile.avatar.clone())
            }
            None => {
                let profile = Profile::for_air(&self.air, self.air.me());
                let profile = profile.pending();
                (profile.username.clone(), profile.avatar.clone())
            }
        };
        let visibility = match self.visibility {
            ProfileVisibility::Private => "Private", ProfileVisibility::Public => "Public",
        };
        let action = (!current).then(|| {
            let switch = Action::custom(move |ctx: &mut Context, _: &Theme| {
                ctx.emit(AccountEvent::Switch(index));
            });
            Action::flow(Flow::from(Page::from(PageType::display("Switch profile", vec![
                Display::avatar(avatar.clone(), AvatarPurpose::None),
                Display::confirmation_message(&format!("Switch to {label}?")),
            ], None, Bumper::double("Switch", switch, "Cancel", Action::None), Offset::Center))))
        });
        ListItem::avatar(avatar, &label, visibility,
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
        let stored = StoredAccounts {profiles, selected};
        ctx.hardware.set_cache(&self.key, &Data::Text(serde_json::to_string(&stored).unwrap()))?;
        if let Some((secret, visibility)) = addition {
            let air = self.profiles[0].air.with_identity(secret.clone());
            self.profiles.push(Account {secret: Some(secret), visibility, air});
        }
        self.selected = selected;
        Ok(())
    }

    pub fn insert(&mut self, ctx: &Context, secret: Secret, visibility: ProfileVisibility) -> Result<(), String> {
        let index = self.profiles.iter().position(|profile| profile.air.me() == secret.name())
            .unwrap_or(self.profiles.len());
        let addition = (index == self.profiles.len()).then_some((secret, visibility));
        self.save(ctx, index, addition)
    }

    pub fn import(&mut self, ctx: &Context, secret: Secret, visibility: ProfileVisibility) -> Result<(), String> {
        let key = format!("{}.linking", self.key);
        let previous = ctx.hardware.get_cache(&key).unwrap_or(Data::Text(String::new()));
        ctx.hardware.set_cache(&key, &Data::Text(secret.name().to_string()))?;
        if let Err(error) = self.insert(ctx, secret, visibility) {
            ctx.hardware.set_cache(&key, &previous).expect("Could not restore profile linking state");
            return Err(error);
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
enum AccountEvent {Switch(usize), Create(ProfileVisibility), Import(DeviceLink)}
impl Event for AccountEvent {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

