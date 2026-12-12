#![doc(html_logo_url = "https://raw.githubusercontent.com/ramp-stack/chk/main/logo.png")]

pub use prism::{Context, events::{DynEvent, Event, OnEvent}};
use prism::air::Instance;
use prism::drawable::{Drawable, Instruction, LayoutTree, Offset as DrawOffset, Rect};
use prism::events::{ListenCallback, ListenFuture};
use ptsd::navigation::AppPage;
pub use ptsd::{Validate, Validator, Watched, layout::Offset, utils::{Timestamp, Assets}};

use std::{any::Any, rc::Rc};

extern crate self as chk;

pub mod design_system;
pub use design_system::{DesignSystem, Theme, Color, Icons, image};
use design_system::AvatarValue;

#[cfg(feature = "pelican_ui")]
pub mod pelican_ui;
#[cfg(feature = "pelican_ui")]
pub use pelican_ui::PelicanUi;

pub mod invitations;
pub use invitations::{Invitations, InvitationLinks, ContactInvitations, ContractDelivery};

pub mod messaging;
pub use messaging::{Messaging, MessagingCheck, MessagingPolicy};

pub mod moderation;
pub use moderation::{Moderation, ModerationConfig};

pub mod listener;
pub use listener::*;
pub mod closure;
pub use closure::*;
pub mod flow;
pub use flow::*;
pub mod form;
pub use form::*;
pub mod items;
pub use items::*;
pub mod page_type;
pub mod page;
pub use page::*;
pub mod air;
pub use air::*;
use messages::{ChatRoom, MessageRequest, RoomReadState};
use profiles::{Profile, ProfileAction};

pub mod accounts;
pub use accounts::{Accounts, ProfileVisibility};

pub mod design;
pub use design::{
    InputControl, Control, PageSurface, PageView, AvatarSurface, AvatarView, CameraSurface,
    CameraView, PlaybackSurface, VideoView, ComposerDraft,
};

#[path = "typing.rs"]
mod typing_ui;

pub enum RootIcon {Icon(Icons), Avatar(AvatarValue)}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileMode {Single, Multiple}

pub trait App: Sized + 'static {
    type DesignSystem: crate::DesignSystem;
    type Invitation: Clone + std::fmt::Debug + 'static;

    fn name() -> String;
    fn new(ctx: &mut Context) -> Self;
    fn roots(&self, ctx: &mut Context, theme: &Theme, invitations: Option<&Invitations<Self::Invitation>>) -> Vec<RootInfo>;
    fn theme(&self) -> Theme {
        ChkTheme::default().build::<Self::DesignSystem>(Assets::new(Vec::new()))
    }
    fn wrap(&self, _ctx: &mut Context, _theme: &Theme, interface: Box<dyn Drawable>) -> Box<dyn Drawable> {
        interface
    }
    fn keyboard(&self, _ctx: &Context, _theme: &Theme) -> Option<Box<dyn Drawable>> {None}
    /// Optional title/body sections. CHK shows them until this profile accepts.
    fn terms(&self) -> Option<Vec<(String, String)>> {None}
    /// Require local consent before displaying media received in messages.
    fn hide_received_media(&self) -> bool {false}
    fn moderation() -> Option<ModerationConfig> {None}
    fn messaging(&self, ctx: &mut Context) -> Option<Rc<dyn MessagingPolicy>> {
        Some(Rc::new(Moderation::new(
            ctx, <Self as App>::moderation()?,
            #[cfg(feature = "media-filtering")]
            None,
        )))
    }

    /// Called once during setup. The app supplies its format, parser, and action;
    /// CHK owns native registration, queued delivery, and UI dispatch.
    fn invitations(&self, _ctx: &mut Context) -> Option<Invitations<Self::Invitation>> {None}

    fn build(self, ctx: &mut Context) -> Box<dyn Drawable> {
        self.build_with_accounts(ctx, None)
    }

    fn build_with_accounts(self, ctx: &mut Context, accounts: Option<Accounts>) -> Box<dyn Drawable> {
        let invitations = self.invitations(ctx);
        if let Some(invitations) = &invitations {invitations.attach(ctx);}
        if let Some(terms) = self.terms() {
            let profile = Profile::me(ctx);
            if !profile.pending().terms_of_service_accepted {
                let theme = self.theme();
                ctx.set_resource(theme.clone());
                let page = Application::<Self>::terms_page(ctx, profile.clone(), terms, accounts.as_ref());
                let root = RootInfo::icon(ctx, &theme, Icons::Info, "Terms", page, 0.0);
                return Box::new(Application {
                    inner: theme.interface(ctx, vec![root], None), app: Some(Rc::new(self)),
                    profile, invitations, accounts,
                });
            }
        }
        Application::<Self>::interface(&self, ctx, invitations, accounts)
    }
}

pub struct RootInfo {
    pub icon: RootIcon,
    pub label: String,
    pub page: Box<dyn AppPage>,
    /// A positive count displays a notification dot on the tab icon.
    pub badge: Number,
}

impl RootInfo {
    pub fn messages(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>) -> Self {
        let page = Root::messages(ctx, &ContactInvitations::new(invitations.clone()));
        let badge = RoomReadState::badge(&ctx.air, &ctx.hardware);
        RootInfo {
            icon: RootIcon::Icon(Icons::Messages), label: "Messages".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn contacts(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>) -> Self {
        let page = Root::contacts(&ContactInvitations::new(invitations.clone()));
        RootInfo {
            icon: RootIcon::Icon(Icons::Group), label: "Contacts".into(),
            page: page.0.build_root(ctx, theme), badge: 0.0.into(),
        }
    }

    pub fn profile(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, mode: ProfileMode) -> Self {
        let avatar = if Accounts::get(ctx).is_some_and(|a| a.visibility() == ProfileVisibility::Public) {
            AvatarValue::watch(
                profiles::PublicProfile::me(ctx).coalesced(),
                async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        } else {
            AvatarValue::watch(
                Profile::me(ctx).coalesced(), async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        };
        let page = Root::profile(ctx, &ContactInvitations::new(invitations.clone()), mode);
        let badge = Accounts::get(ctx).filter(|_| mode == ProfileMode::Multiple)
            .map(|accounts| accounts.badge(ctx)).unwrap_or(0.0.into());
        RootInfo {
            icon: RootIcon::Avatar(avatar), label: "Profile".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn icon(ctx: &mut Context, theme: &Theme, icon: Icons, label: &str, page: Root, badge: impl Into<Number>) -> RootInfo {
        RootInfo {
            icon: RootIcon::Icon(icon), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }

    pub fn avatar(
        ctx: &mut Context, theme: &Theme, avatar: impl Into<AvatarValue>, label: &str,
        page: Root, badge: impl Into<Number>,
    ) -> RootInfo {
        RootInfo {
            icon: RootIcon::Avatar(avatar.into()), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum ChkTheme {
    Dark(Color),
    Light(Color),
    Auto(Color),
}

impl ChkTheme {
    pub fn build<D: crate::DesignSystem>(self, assets: Assets) -> Theme {
        Theme::new(D::new(self, assets))
    }
}

impl Default for ChkTheme {
    fn default() -> Self {ChkTheme::Dark(Color::from_hex("#ffdd00", 255))}
}

/// Runs a CHK app, delaying its normal UI and messaging setup until optional terms are accepted.
pub struct Application<A: App> {
    inner: Box<dyn Drawable>,
    app: Option<Rc<A>>,
    profile: Instance<Profile>,
    invitations: Option<Invitations<A::Invitation>>,
    accounts: Option<Accounts>,
}

impl<A: App> Application<A> {
    pub fn terms_page(
        ctx: &Context, mut profile: Instance<Profile>, terms: Vec<(String, String)>, accounts: Option<&Accounts>,
    ) -> Root {
        let accounts = accounts.filter(|accounts| accounts.can_switch());
        let agree = Action::custom(move |ctx: &mut Context, _: &Theme| {
            let current = profile.pending();
            let can_accept = current.name == Some(ctx.air.me()) && !current.terms_of_service_accepted;
            drop(current);
            if can_accept {profile.send(ProfileAction::AcceptTermsOfService);}
        });
        let items = terms.into_iter().flat_map(|(title, terms)| {
            [Item::Display(Display::label(&title)), Item::Display(Display::text(&terms))]
        }).collect();
        let action = accounts.map(|accounts| {
            let accounts = accounts.clone();
            (Icons::Accounts, Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                Flow::new(vec![accounts.picker(ctx)])
            }).get())
        });
        let badge = accounts.map(|accounts| accounts.badge(ctx)).unwrap_or(0.0.into());
        Root(Page::Static(Box::new(PageType::Content {
            header: design_system::Header::Home {title: "Terms of Service".into(), badge, action},
            items, bumper: Bumper::Footer(design_system::Footer::home(
                Some(("Agree and continue".into(), agree.get())), None,
            )), offset: Offset::Start,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        })))
    }

    pub fn interface(app: &A, ctx: &mut Context, invitations: Option<Invitations<A::Invitation>>, accounts: Option<Accounts>) -> Box<dyn Drawable> {
        if accounts.as_ref().is_some_and(|accounts| accounts.visibility() == ProfileVisibility::Public) {
            profiles::PublicProfile::me(ctx);
        }
        let messaging = Messaging::new(app.messaging(ctx), app.hide_received_media());
        let gif_key = option_env!("GIPHY_API_KEY").filter(|key| !key.trim().is_empty());
        ctx.set_resource(messaging);
        ctx.set_resource(accounts);
        if ctx.resource::<ptsd::media::Gifs>().is_none() {
            ctx.set_resource(ptsd::media::Gifs::new(gif_key.map(str::to_owned)));
        }
        let theme = app.theme();
        ctx.set_resource(theme.clone());
        let keyboard = app.keyboard(ctx, &theme);
        let roots = app.roots(ctx, &theme, invitations.as_ref());
        let interface = theme.interface(ctx, roots, keyboard);
        let interface = FormHost::new(interface, theme.clone());
        let interface: Box<dyn Drawable> = match invitations {
            Some(invitations) => Box::new(InvitationLinks::new(interface, theme.clone(), invitations)),
            None => Box::new(interface),
        };
        app.wrap(ctx, &theme, interface)
    }

    pub fn continue_if_accepted(&mut self, ctx: &mut Context) {
        let current = self.profile.pending();
        let accepted = current.name == Some(ctx.air.me()) && current.terms_of_service_accepted;
        drop(current);
        if accepted && let Some(app) = self.app.take() {
            self.inner = Application::<A>::interface(&app, ctx, self.invitations.take(), self.accounts.clone());
        }
    }
}

impl<A: App> Clone for Application<A> {
    fn clone(&self) -> Application<A> {
        Application {
            inner: self.inner.clone(), app: self.app.clone(),
            profile: self.profile.clone(),
            invitations: self.invitations.clone(),
            accounts: self.accounts.clone(),
        }
    }
}

impl<A: App> std::fmt::Debug for Application<A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Application").field("waiting_for_terms", &self.app.is_some()).finish()
    }
}

impl<A: App> prism::Application for Application<A> {
    fn name() -> String {A::name()}
    fn new(ctx: &mut Context) -> impl Drawable {
        accounts::AccountHost::<A>::new(ctx)
    }
}

impl<A: App> Drawable for Application<A> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn draw(&self, layout: &LayoutTree, offset: DrawOffset, bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
        self.continue_if_accepted(ctx);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            if self.app.is_some() && self.profile.pending().terms_of_service_accepted {
                return Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                    target.downcast_mut::<Application<A>>().unwrap().continue_if_accepted(ctx);
                }) as ListenCallback;
            }
            let waiting = self.app.is_some();
            tokio::select! {
                biased;
                _ = self.profile.next(), if waiting => {
                    Box::new(|target: &mut dyn Any, ctx: &mut Context| {
                        target.downcast_mut::<Application<A>>().unwrap().continue_if_accepted(ctx);
                    }) as ListenCallback
                }
                callback = self.inner.as_mut().changed() => {
                    Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                        let target = target.downcast_mut::<Application<A>>().unwrap();
                        callback(target.inner.as_mut().as_any_mut(), ctx);
                        target.continue_if_accepted(ctx);
                    }) as ListenCallback
                }
            }
        })
    }
}

pub struct Root(pub Page);
impl Root {
    pub fn new(
        title: &str, items: Vec<Display>, header: Option<(Icons, Action)>,
        bumper_a: Option<(String, Action)>, bumper_b: Option<(String, Action)>,
    ) -> Self {
        Root(Page::Static(Box::new(PageType::root(
            title, vec![], items, header, bumper_a, bumper_b,
        ))))
    }

    pub fn custom(page: Page) -> Self { Root(page) }

    pub fn contacts(invitations: &ContactInvitations) -> Root {
        let invitations = invitations.clone();
        Root(Page::watching((ListWatch::<Profile>::default(), ListWatch::<profiles::PublicProfile>::default()),
            move |ctx: &mut Context, _theme: &Theme, (profiles, _): (Vec<Instance<Profile>>, _)| {
                let items = SearchSource::contact_items(&invitations, ctx, profiles);
                let search = Action::flow(Flow::new(vec![SearchSource::Contacts(ListWatch::<Profile>::default()).page(&invitations)]));
                let invitations = invitations.clone();
                let new_contact = Action::deferred_flow(move |_ctx: &mut Context, _: &Theme| {
                    Flow::from_form(Form::new_contact(&invitations))
                });
                PageType::root("Contacts", vec![], vec![Display::list(
                    None, items, Some("No contacts yet.\nGet started by adding a friend."),
                )], Some((Icons::Search, search)), Some(("New Contact".into(), new_contact)), None)
            }))
    }

    pub fn profile(ctx: &mut Context, invitations: &ContactInvitations, mode: ProfileMode) -> Root {
        let public = Accounts::get(ctx).is_some_and(|a| a.visibility() == ProfileVisibility::Public);
        let accounts = Accounts::get(ctx).filter(|_| mode == ProfileMode::Multiple);
        let name = ctx.air.me();
        let mut actions = vec![
            ActionItem::new_with_active(Action::copy(&name.to_string()), "Copy", "Copied", Icons::Copy),
            ActionItem::new(Action::flow(Flow::new(vec![Page::Static(Box::new(
                PageType::qr_page(invitations, name),
            ))])), "Display QR Code", Icons::QrCode),
            ActionItem::new(Action::share_contact(invitations, name), "Share", Icons::Send),
        ];
        if let Some(accounts) = &accounts {
            actions.push(ActionItem::new(accounts.link_action(), "Link to device", Icons::Link));
        }
        let display = vec![Display::cta("AirName", None, &name.to_string(), actions)];
        let account_action = accounts.as_ref().map(|accounts| {
            let accounts = accounts.clone();
            (Icons::Accounts, Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                Flow::new(vec![accounts.picker(ctx)])
            }))
        });
        let header_badge = accounts.map(|accounts| accounts.badge(ctx)).unwrap_or(0.0.into());
        let page = if public {
            Page::watching(ContractWatch::new(profiles::PublicProfile::me(ctx)),
                move |_: &mut Context, _: &Theme, profile| {
                    profiles::PublicProfile::editing(
                        profile, display.clone(), None, None, account_action.clone(), header_badge.clone(),
                    )
                })
        } else {
            Page::watching(ContractWatch::new(Profile::me(ctx)),
                move |ctx: &mut Context, _: &Theme, profile| {
                    Profile::editing(
                        true, profile, ctx.window.is_mobile, Some(display.clone()),
                        account_action.clone(), header_badge.clone(),
                    )
                })
        };
        Root(page)
    }

    pub fn messages(ctx: &mut Context, invitations: &ContactInvitations) -> Root {
        ChatRoom::start_notifications(ctx);
        let invitations = invitations.clone();
        Root(Page::watching_with_messaging((
            ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
            ListWatch::<RoomReadState>::default(),
            (ListWatch::<MessageRequest>::default(), ListWatch::<profiles::PublicProfile>::default()),
        ),
            move |ctx: &mut Context, theme: &Theme, (rooms, profiles, reads, _): (Vec<Instance<ChatRoom>>, _, _, _)| {
                let items = SearchSource::message_items(&invitations, ctx, theme, rooms, profiles, reads);
                let search = Action::flow(Flow::new(vec![SearchSource::Messages((
                    ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
                    ListWatch::<RoomReadState>::default(), ListWatch::<MessageRequest>::default(),
                )).page(&invitations)]));
                let invitations = invitations.clone();
                let new_message = Action::deferred_flow(move |ctx: &mut Context, theme: &Theme| {
                    if crate::Messaging::get(ctx).restriction(ctx).is_some() {
                        Flow::new(vec![crate::Messaging::get(ctx).restriction_page(ctx)])
                    } else {Flow::from_form(Form::new_message(&invitations, ctx, theme))}
                });
                let mut display = Vec::new();
                if let Some(restriction) = crate::Messaging::get(ctx).restriction(ctx) {
                    display.push(Display::alert_with_action(
                        &restriction, "View details", crate::Messaging::get(ctx).restriction_action(),
                    ));
                }
                display.push(Display::list(
                    None, items, Some("No messages yet.\nGet started by messaging a friend."),
                ));
                PageType::root("Messages", vec![], display,
                    Some((Icons::Search, search)), Some(("New Message".into(), new_message)), None)
            }))
    }
}
