#![doc(html_logo_url = "https://raw.githubusercontent.com/ramp-stack/chk/main/logo.png")]

pub use prism::{Context, events::{DynEvent, Event, OnEvent}};
use prism::drawable::Drawable;
pub use ptsd::{Validate, Validator, Watched, layout::Offset, utils::{Timestamp, Assets}};

use std::{fmt, rc::Rc};

pub mod design_system;
pub use design_system::{DesignSystem, Theme, Color, HeaderIcon, Icons, Bumper, image};

pub mod invitations;
pub use invitations::{Invitations, InvitationLinks, ContactInvitations, ContractDelivery};

pub mod moderation;
pub use moderation::{Moderation, ModerationConfig};
pub use moderation::media::ReceivedMedia;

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
pub mod page;
pub use page::*;
pub mod air;
pub use air::*;

pub mod root;
pub use root::{Root, RootInfo, RootIcon, ProfileMode};

pub mod accounts;
pub use accounts::{Accounts, ProfileVisibility};

pub mod terms_of_service;
pub use terms_of_service::TermsOfService;

pub mod design;
pub use design::{
    Controller, InputControl, Control, PageSurface, PageView, AvatarSurface, AvatarView, CameraSurface,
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
    fn media_filter(_ctx: &Context) -> Option<moderation::media::LocalFilter> {None}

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

pub struct Application<A: App> {
    inner: Box<dyn Drawable>,
    app: Option<Rc<A>>,
    invitations: Option<Invitations<A::Invitation>>,
    ready: Watch<bool>,
}

impl<A: App> Application<A> {
    pub fn interface(app: Rc<A>, ctx: &mut Context, invitations: Option<Invitations<A::Invitation>>) -> Box<dyn Drawable> {
        let theme = app.theme();
        ctx.set_resource(theme.clone());
        if let Some(terms) = app.terms() {
            let profile = profile::Profile::me(ctx);
            if !TermsOfService::accepted(&profile, ctx.air.me()) {
                let ready = Watch::shared(false);
                let mut resume = ready.clone();
                let page = TermsOfService::page(ctx, profile, terms,
                    Box::new(move |_: &mut Context| resume.set(true)));
                let root = RootInfo::icon(ctx, &theme, Icons::Info, "Terms", Root(page), false);
                return theme.controller(Box::new(Application {
                    inner: theme.interface(ctx, vec![root], None),
                    app: Some(app), invitations, ready,
                }));
            }
        }
        Moderation::configure::<A>(ctx);
        ReceivedMedia::configure::<A>(ctx);
        let keyboard = app.keyboard(ctx, &theme);
        let roots = app.roots(ctx, &theme, invitations.as_ref());
        let interface = theme.interface(ctx, roots, keyboard);
        match invitations {
            Some(invitations) => theme.controller(Box::new(InvitationLinks::new(interface, theme.clone(), invitations))),
            None => interface,
        }
    }
}

impl<A: App> Clone for Application<A> {
    fn clone(&self) -> Application<A> {
        Application {
            inner: self.inner.clone(), app: self.app.clone(),
            invitations: self.invitations.clone(), ready: self.ready.clone(),
        }
    }
}

impl<A: App> fmt::Debug for Application<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Application").field("inner", &self.inner).finish_non_exhaustive()
    }
}

impl<A: App> Application<A> {
    pub fn on_ready_changed(&mut self, ctx: &mut Context, _: ()) {
        if let Some(app) = self.app.take() {
            self.inner = Application::<A>::interface(app, ctx, self.invitations.take());
        }
    }
}

impl<A: App> crate::Controller for Application<A> {
    fn view(&self) -> &dyn prism::drawable::Drawable {self.inner.as_ref()}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {self.inner.as_mut()}
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.ready;
        waits.push(Box::pin(async move {
            source.changed().await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<Application<A>>().unwrap().on_ready_changed(ctx, ());
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = self.inner.as_mut();
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}

// Current WIPS:
// Video playback
// Camera capture
// Account linking
// Media Filtering