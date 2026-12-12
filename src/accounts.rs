use air::Secret;
use futures::{StreamExt, stream::FuturesUnordered};
use prism::air::Air;
use prism::drawable::{Drawable, Instruction, LayoutTree, Offset as DrawOffset, Rect};
use prism::events::{ChildEvent, DynEvent, Event, ListenCallback, ListenFuture};
use prism::hardware::Data;
use ptsd::navigation::NavigationEvent;
use serde::{Deserialize, Serialize};

use std::{any::Any, cell::RefCell, fmt, marker::PhantomData, rc::Rc};

use crate::blocking::Block;
use crate::design_system::Footer;
use crate::messages::{
    ChatRoom, ContactNotificationState, MessageRequest, RoomNotificationState, RoomReadState, VideoClip,
};
use crate::profiles::{Profile, PublicProfile};
use crate::typing::TypingState;
use crate::{
    Action, App, AvatarPurpose, Bumper, Context, Display, Flow, FormComplete, FormItem, FormValues,
    ListItem, ListWatch, Number, Offset, Page, PageType, Theme, Watcher,
};

mod link;
use link::{DeviceLink, LinkOpened};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum ProfileVisibility {Private, Public}

#[derive(Clone)]
pub struct Accounts(Rc<RefCell<AccountState>>);

impl Accounts {
    pub fn get(ctx: &Context) -> Option<Accounts> {ctx.resource::<Option<Accounts>>().flatten()}

    pub fn can_switch(&self) -> bool {self.0.borrow().profiles.len() > 1}

    pub fn register(air: &Air) {
        air.instances::<Profile>();
        air.instances::<PublicProfile>();
        air.instances::<ChatRoom>();
        air.instances::<RoomReadState>();
        air.instances::<Block>();
        air.instances::<MessageRequest>();
        air.instances::<ContactNotificationState>();
        air.instances::<RoomNotificationState>();
        air.instances::<TypingState>();
        air.instances::<VideoClip>();
    }

    pub fn visibility(&self) -> ProfileVisibility {
        let state = self.0.borrow();
        state.profiles[state.selected].visibility
    }

    pub fn badge(&self, ctx: &Context) -> Number {
        let state = self.0.borrow();
        let badges = state.profiles.iter().enumerate().filter(|(index, _)| *index != state.selected)
            .map(|(_, profile)| RefCell::new(RoomReadState::badge(&profile.air, &ctx.hardware)))
            .collect::<Vec<_>>();
        if badges.is_empty() {return 0.0.into();}
        Number::watch(badges, async |badges| {
            let mut waits = badges.iter_mut().map(|badge| Box::pin(badge.get_mut().changed()))
                .collect::<FuturesUnordered<_>>();
            waits.next().await;
        }, |badges, _| badges.iter().map(|badge| badge.borrow_mut().value()).sum())
    }

    pub fn picker(&self, ctx: &Context) -> Page {
        let accounts = self.clone();
        let watchers = self.0.borrow().profiles.iter().map(|profile| (
            (ListWatch::new(profile.air.instances::<Profile>()),
             ListWatch::new(profile.air.instances::<PublicProfile>())),
            RoomReadState::badge(&profile.air, &ctx.hardware),
        )).collect();
        Page::watching(AccountList(watchers), move |_: &mut Context, _: &Theme, badges: Vec<bool>| {
            let state = accounts.0.borrow();
            let items = state.profiles.iter().enumerate().map(|(index, account)| {
                let local = Profile::for_air(&account.air, account.air.me())
                    .coalesced().pending().clone();
                let public = PublicProfile::find(&account.air, account.air.me());
                let (label, avatar) = match (account.visibility, public) {
                    (ProfileVisibility::Public, Some(public)) => {
                        let public = public.coalesced();
                        let public = public.pending();
                        (public.username.clone(), public.avatar.clone())
                    }
                    _ => (local.username, local.avatar),
                };
                let visibility = match account.visibility {
                    ProfileVisibility::Private => "Private", ProfileVisibility::Public => "Public",
                };
                let current = index == state.selected;
                let action = (!current).then(|| {
                    let switch = Action::custom(move |ctx: &mut Context, _: &Theme| {
                        ctx.emit(AccountEvent::Switch(index));
                    });
                    let page = PageType::display("Switch profile", vec![
                        Display::avatar(avatar.clone(), AvatarPurpose::None),
                        Display::confirmation_message(&format!("Switch to {}?", label)),
                    ], None, Bumper::double("Switch", switch, "Cancel", Action::None), Offset::Center);
                    Action::flow(Flow::from(Page::from(page)))
                });
                ListItem::avatar(avatar, &label, visibility,
                    current.then_some("Current"), action, badges[index], None)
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

    pub fn link_action(&self) -> Action {
        let accounts = self.clone();
        Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            let state = accounts.0.borrow();
            let selected = &state.profiles[state.selected];
            let name = selected.air.me();
            let secret = selected.secret.clone().or_else(|| {
                match ctx.hardware.get_cache("ramp.air.identity") {
                    Some(Data::Text(value)) => serde_json::from_str::<Secret>(&value).ok(),
                    _ => None,
                }
            }).filter(|secret| secret.name() == name && secret.path().is_empty()
                && secret.name().to_string() == secret.public(None).public_key().to_string());
            let visibility = selected.visibility;
            let app = state.app.clone();
            drop(state);
            let page = match secret {
                Some(secret) => DeviceLink::show(ctx, secret, visibility, app),
                None => Page::from(PageType::display("Unable to link", vec![
                    Display::instructions("This profile's credentials are unavailable on this device."),
                ], None, Bumper::Done, Offset::Center)),
            };
            Flow::new(vec![page])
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
        let visibility_field = item.clone();
        let submit = Box::new(move |_: &mut Context, values: &FormValues| {
            let visibility = [ProfileVisibility::Private, ProfileVisibility::Public]
                [values.enumerator(&visibility_field).unwrap()];
            FormComplete::Action(Action::custom(
                move |ctx: &mut Context, _: &Theme| ctx.emit(AccountEvent::Create(visibility)),
            ))
        });
        Page::from(PageType::form(item, Some(submit)))
    }

    pub fn load(ctx: &Context, app: String) -> Accounts {
        let key = format!("chk.accounts.v1.{}", ctx.air.me());
        let stored = match ctx.hardware.get_cache(&key) {
            Some(Data::Text(value)) => serde_json::from_str::<StoredAccounts>(&value)
                .expect("Invalid saved profiles"),
            None => StoredAccounts {profiles: vec![(None, ProfileVisibility::Private)], selected: 0},
            Some(_) => panic!("Invalid saved profile data"),
        };
        assert!(!stored.profiles.is_empty() && stored.selected < stored.profiles.len());
        assert!(stored.profiles[0].0.is_none());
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
    app: PhantomData<A>,
}

impl<A: App> AccountHost<A> {
    pub fn new(ctx: &mut Context) -> AccountHost<A> {
        let accounts = Accounts::load(ctx, A::name());
        ctx.air = accounts.active();
        let loading = accounts.linking(ctx).then(|| ctx.air.clone());
        let (inner, theme) = if loading.is_some() {
            let app = A::new(ctx);
            let theme = app.theme();
            (AccountHost::<A>::loading_page(ctx, &theme), theme)
        } else {
            let inner = A::new(ctx).build_with_accounts(ctx, Some(accounts.clone()));
            (inner, ctx.resource::<Theme>().unwrap())
        };
        AccountHost {inner, accounts, theme, link: None, loading, app: PhantomData}
    }

    pub fn loading_page(ctx: &mut Context, theme: &Theme) -> Box<dyn Drawable> {
        DeviceLink::loading_page(theme).build(ctx, theme, None, 1)
    }
}

impl<A: App> Clone for AccountHost<A> {
    fn clone(&self) -> Self {
        AccountHost {
            inner: self.inner.clone(), accounts: self.accounts.clone(), theme: self.theme.clone(),
            link: self.link.clone(), loading: self.loading.clone(), app: PhantomData,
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
                self.inner = A::new(ctx).build_with_accounts(ctx, Some(self.accounts.clone()));
                self.theme = ctx.resource::<Theme>().unwrap();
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
                change => {
                    if let Some(link) = self.link.take() {link.cancel();}
                    self.accounts.0.borrow_mut().change(ctx, change.clone())
                }
            };
            if let Err(error) = result {
                if let Some(link) = &self.link && link.receiving() {
                    link.cancel();
                    self.inner = PageType::display("Unable to link device", vec![
                        Display::instructions(&error),
                    ], None, Bumper::Done, Offset::Center).build(ctx, &self.theme, None, 1);
                } else {ctx.emit(NavigationEvent::Error(error));}
                return;
            }
            if let Some(link) = self.link.take() {link.cancel();}
            ctx.hardware.keyboard().hide();
            // Events queued by the previous page must not act on the new account.
            drop(ctx.events());
            ctx.air = self.accounts.active();
            self.loading = self.accounts.linking(ctx).then(|| ctx.air.clone());
            self.inner = if self.loading.is_some() {AccountHost::<A>::loading_page(ctx, &self.theme)}
                else {A::new(ctx).build_with_accounts(ctx, Some(self.accounts.clone()))};
            if self.loading.is_none() {self.theme = ctx.resource::<Theme>().unwrap();}
        } else {self.inner.event(ctx, layout, event);}
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            if let Some(air) = &self.loading {
                Accounts::register(air);
                air.loaded().await;
                return Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                    let target = target.downcast_mut::<AccountHost<A>>().unwrap();
                    target.inner = A::new(ctx).build_with_accounts(ctx, Some(target.accounts.clone()));
                    target.theme = ctx.resource::<Theme>().unwrap();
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

struct AccountState {
    key: String,
    app: String,
    profiles: Vec<Account>,
    selected: usize,
}
impl AccountState {
    pub fn change(&mut self, ctx: &Context, event: AccountEvent) -> Result<(), String> {
        let previous = self.selected;
        let created = matches!(event, AccountEvent::Create(_));
        match event {
            AccountEvent::Switch(index) => {
                if index >= self.profiles.len() {return Err("This profile is unavailable.".into());}
                self.selected = index;
            }
            AccountEvent::Create(visibility) => {
                let secret = Secret::new();
                let air = self.profiles[0].air.with_identity(secret.clone());
                self.profiles.push(Account {secret: Some(secret), visibility, air});
                self.selected = self.profiles.len() - 1;
            }
            AccountEvent::Import(_) => unreachable!("Imports require a confirmed device link"),
        }
        let stored = StoredAccounts {
            profiles: self.profiles.iter().map(|p| (p.secret.clone(), p.visibility)).collect(),
            selected: self.selected,
        };
        let data = Data::Text(serde_json::to_string(&stored).unwrap());
        if let Err(error) = ctx.hardware.set_cache(&self.key, &data) {
            self.selected = previous;
            if created {self.profiles.pop();}
            return Err(error);
        }
        Ok(())
    }

    pub fn import(&mut self, ctx: &Context, secret: Secret, visibility: ProfileVisibility) -> Result<(), String> {
        ctx.hardware.set_cache(
            &format!("{}.linking", self.key), &Data::Text(secret.name().to_string()),
        )?;
        let previous = self.selected;
        let existing = self.profiles.iter().position(|profile| profile.air.me() == secret.name());
        if let Some(index) = existing {
            self.selected = index;
        } else {
            let air = self.profiles[0].air.with_identity(secret.clone());
            self.profiles.push(Account {secret: Some(secret), visibility, air});
            self.selected = self.profiles.len() - 1;
        }
        let stored = StoredAccounts {
            profiles: self.profiles.iter().map(|profile| (profile.secret.clone(), profile.visibility))
                .collect(),
            selected: self.selected,
        };
        let data = Data::Text(serde_json::to_string(&stored).unwrap());
        if let Err(error) = ctx.hardware.set_cache(&self.key, &data) {
            self.selected = previous;
            if existing.is_none() {self.profiles.pop();}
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

#[derive(Clone, Debug)]
struct AccountList(Vec<((ListWatch<Profile>, ListWatch<PublicProfile>), Number)>);
impl Watcher for AccountList {
    type Output = Vec<bool>;
    async fn next(&mut self) -> Option<()> {
        let mut waits = self.0.iter_mut().map(|(profiles, badge)| Box::pin(async move {
            tokio::select! {
                _ = profiles.next() => {},
                _ = badge.changed() => {},
            }
            Some(())
        })).collect::<FuturesUnordered<_>>();
        waits.next().await.flatten()
    }
    fn get(&mut self, ctx: &mut Context) -> Vec<bool> {
        self.0.iter_mut().map(|(profiles, badge)| {
            profiles.get(ctx);
            badge.value() > 0.0
        }).collect()
    }
}
