#![doc(html_logo_url = "https://raw.githubusercontent.com/ramp-stack/chk/main/logo.png")]

pub use prism::{Context, events::{DynEvent, Event, OnEvent}};
use prism::drawable::Drawable;
pub use ptsd::{Validate, Validator, Watched, layout::Offset, utils::{Timestamp, Assets}};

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

mod typing_ui;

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
        TermsOfService::<Self>::build(ctx, self, invitations)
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

pub struct Application<A: App>(std::marker::PhantomData<A>);

impl<A: App> Application<A> {
    pub fn interface(app: &A, ctx: &mut Context, invitations: Option<Invitations<A::Invitation>>) -> Box<dyn Drawable> {
        Messaging::configure::<A>(ctx);
        let theme = app.theme();
        ctx.set_resource(theme.clone());
        let keyboard = app.keyboard(ctx, &theme);
        let roots = app.roots(ctx, &theme, invitations.as_ref());
        let interface = theme.interface(ctx, roots, keyboard);
        match invitations {
            Some(invitations) => Box::new(InvitationLinks::new(interface, theme, invitations)),
            None => interface,
        }
    }
}

impl<A: App> prism::Application for Application<A> {
    fn name() -> String {A::name()}
    fn new(ctx: &mut Context) -> impl Drawable {
        accounts::AccountHost::<A>::new(ctx)
    }
}
