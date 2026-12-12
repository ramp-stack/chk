#![doc(html_logo_url = "https://raw.githubusercontent.com/ramp-stack/chk/main/logo.png")]

pub use prism::{Context, events::{DynEvent, Event, OnEvent}};
use prism::drawable::{Component, Drawable};
use prism::events::{OnChange, on_change};
use ptsd::layout::Stack;
pub use ptsd::{Validate, Validator, Watched, layout::Offset, utils::{Timestamp, Assets}};

use std::{fmt, rc::Rc};

extern crate self as chk;

pub mod design_system;
pub use design_system::{DesignSystem, Theme, Color, Icons, image};

#[cfg(feature = "pelican_ui")]
pub mod pelican_ui;
#[cfg(feature = "pelican_ui")]
pub use pelican_ui::PelicanUi;

pub mod invitations;
pub use invitations::{Invitations, InvitationLinks, ContactInvitations, ContractDelivery};

pub mod messaging;
pub use messaging::ReceivedMedia;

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
pub use profiles::ProfileFeature;

pub mod root;
pub use root::{Root, RootInfo, RootIcon, ProfileMode};

pub mod accounts;
pub use accounts::{Accounts, ProfileVisibility};

pub mod terms_of_service;
pub use terms_of_service::TermsOfService;

pub mod design;
pub use design::{
    InputControl, Control, PageSurface, PageView, AvatarSurface, AvatarView, CameraSurface,
    CameraView, PlaybackSurface, VideoView, ComposerDraft,
};

pub trait App: Sized + 'static {
    type DesignSystem: crate::DesignSystem;
    type Invitation: Clone + std::fmt::Debug + 'static;

    fn name() -> String;
    fn new(ctx: &mut Context) -> Self;
    fn roots(&self, ctx: &mut Context, theme: &Theme, invitations: Option<&Invitations<Self::Invitation>>) -> Vec<RootInfo>;
    fn theme(&self) -> Theme {
        ChkTheme::default().build::<Self::DesignSystem>(Assets::new(Vec::new()))
    }
    fn keyboard(&self, _ctx: &Context, _theme: &Theme) -> Option<Box<dyn Drawable>> {None}
    fn terms(&self) -> Option<Vec<(String, String)>> {None}
    fn moderation() -> Option<ModerationConfig> {None}
    fn media_filter(_ctx: &Context) -> Option<moderation::filtering::LocalFilter> {None}

    fn invitations(&self, _ctx: &mut Context) -> Option<Invitations<Self::Invitation>> {None}

    fn build(self, ctx: &mut Context) -> Box<dyn Drawable> {
        let invitations = self.invitations(ctx);
        if let Some(invitations) = &invitations {invitations.attach(ctx);}
        Application::<Self>::interface(Rc::new(self), ctx, invitations)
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

#[derive(Component)]
pub struct Application<A: App> {
    layout: Stack,
    inner: Box<dyn Drawable>,
    #[skip]
    app: Option<Rc<A>>,
    #[skip]
    invitations: Option<Invitations<A::Invitation>>,
    #[skip]
    ready: Rc<tokio::sync::Notify>,
}

impl<A: App> Application<A> {
    pub fn interface(app: Rc<A>, ctx: &mut Context, invitations: Option<Invitations<A::Invitation>>) -> Box<dyn Drawable> {
        let theme = app.theme();
        ctx.set_resource(theme.clone());
        if let Some(terms) = app.terms() {
            let profile = profiles::Profile::me(ctx);
            if !TermsOfService::accepted(&profile, ctx.air.me()) {
                let ready = Rc::new(tokio::sync::Notify::new());
                let resume = ready.clone();
                let on_accepted = Box::new(move |_: &mut Context| resume.notify_one());
                let page = TermsOfService::page(ctx, profile, terms, on_accepted);
                let root = RootInfo::icon(ctx, &theme, Icons::Info, "Terms", Root(page), false);
                return Box::new(Application {
                    layout: Stack::default(), inner: theme.interface(ctx, vec![root], None),
                    app: Some(app), invitations, ready,
                });
            }
        }
        Moderation::configure::<A>(ctx);
        ReceivedMedia::configure::<A>(ctx);
        let keyboard = app.keyboard(ctx, &theme);
        let roots = app.roots(ctx, &theme, invitations.as_ref());
        let interface = theme.interface(ctx, roots, keyboard);
        match invitations {
            Some(invitations) => Box::new(InvitationLinks::new(interface, theme, invitations)),
            None => interface,
        }
    }
}

impl<A: App> Clone for Application<A> {
    fn clone(&self) -> Application<A> {
        Application {
            layout: self.layout.clone(), inner: self.inner.clone(), app: self.app.clone(),
            invitations: self.invitations.clone(), ready: self.ready.clone(),
        }
    }
}

impl<A: App> fmt::Debug for Application<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Application").field("inner", &self.inner).finish_non_exhaustive()
    }
}

#[on_change(async {
    if self.app.is_none() {std::future::pending::<()>().await;}
    self.ready.notified().await;
})]
impl<A: App> OnChange<()> for Application<A> {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {
        if let Some(app) = self.app.take() {
            self.inner = Application::<A>::interface(app, ctx, self.invitations.take());
        }
    }
}

impl<A: App> prism::Application for Application<A> {
    fn name() -> String {A::name()}
    fn new(ctx: &mut Context) -> impl Drawable {
        accounts::AccountHost::<A>::new(ctx)
    }
}
