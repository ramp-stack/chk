use prism::{Context, drawable::{Drawable, LayoutTree}};
use prism::events::{DynEvent, ListenFuture, ListenCallback, WindowEvent};
use prism::hardware::{Image, Player};
use ptsd::content::Content;
pub use ptsd::input::ComposerDraft;
use uuid::Uuid;

use std::ops::{Deref, DerefMut};

use crate::{State, FormValidState, FormValues};
use crate::form::FormQuery;
use crate::design_system::{
    Theme, PlaybackBadge, AvatarContent, Bumper, Header, PageEvent,
};

pub trait InputControl: Drawable {
    fn state(&self) -> State;
    fn feedback(&mut self, _result: &FormValidState) {}
}
dyn_clone::clone_trait_object!(InputControl);

pub trait PageSurface: Drawable + dyn_clone::DynClone {
    fn content(&self) -> &Content;
    fn content_mut(&mut self) -> &mut Content;
    fn set_header(&mut self, theme: &Theme, header: Header);
    fn set_footer(&mut self, theme: &Theme, footer: Option<Bumper>);
    fn disable_actions(&mut self, disabled: bool);
    fn composer_state(&mut self) -> Option<(Uuid, bool)>;
    fn composer_draft(&mut self) -> Option<ComposerDraft> {None}
    fn composer_error(&mut self, _ctx: &mut Context, _error: Option<String>) {}
    fn composer_commit(&mut self, _ctx: &mut Context, _draft: &ComposerDraft) -> bool {false}
    fn retain_state(&mut self, ctx: &mut Context, old: &dyn PageSurface);
}
dyn_clone::clone_trait_object!(PageSurface);

pub trait AvatarSurface: Drawable + dyn_clone::DynClone {
    fn content(&self) -> &AvatarContent;
    fn set_content(&mut self, content: AvatarContent);
}
dyn_clone::clone_trait_object!(AvatarSurface);

pub trait CameraSurface: Drawable + dyn_clone::DynClone {
    fn reset(&mut self, theme: &Theme);
    fn error(&mut self, theme: &Theme, message: &str, disabled: bool);
    fn disable(&mut self, disabled: bool);
    fn preview(&mut self, image: Image);
    fn zoom(&self) -> f32;
}
dyn_clone::clone_trait_object!(CameraSurface);

pub trait PlaybackSurface: Drawable + dyn_clone::DynClone {
    fn set_player(&mut self, player: Player, size: (u32, u32));
    fn progress(&mut self, value: f32);
    fn badge(&mut self, theme: &Theme, badge: PlaybackBadge);
    fn playing(&mut self, theme: &Theme, playing: bool);
    fn position(&mut self, theme: &Theme, seconds: u64);
    fn duration(&mut self, theme: &Theme, seconds: u64);
}
dyn_clone::clone_trait_object!(PlaybackSurface);

pub trait Controller: std::any::Any + std::fmt::Debug + dyn_clone::DynClone {
    fn view(&self) -> &dyn Drawable;
    fn view_mut(&mut self) -> &mut dyn Drawable;
    fn dispatch(&mut self, _ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        vec![event]
    }
    fn changed(&mut self) -> ListenFuture<'_, dyn Controller> {
        Box::pin(async move {
            let callback = self.view_mut().changed().await;
            Box::new(move |target: &mut dyn Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as ListenCallback<dyn Controller>
        })
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Controller) {
        self.view_mut().retain(ctx, old.view());
    }
    fn visible(&mut self, _visible: bool) {}
    fn expands(&self) -> bool {false}
    fn before_navigation(&mut self, _ctx: &mut Context, _event: &ptsd::navigation::NavigationEvent) -> bool {true}
    fn navigation(&mut self) -> Option<&mut ptsd::navigation::Flow> {None}
    fn input_state(&self) -> Option<State> {None}
}
dyn_clone::clone_trait_object!(Controller);

impl dyn Controller {
    pub fn downcast_ref<T: Controller>(&self) -> Option<&T> {
        (self as &dyn std::any::Any).downcast_ref()
    }
    pub fn downcast_mut<T: Controller>(&mut self) -> Option<&mut T> {
        (self as &mut dyn std::any::Any).downcast_mut()
    }
}

#[derive(Clone, Debug)]
pub struct Control {
    inner: Box<dyn InputControl>,
    field: Option<usize>,
}
impl Control {
    pub fn new(control: impl InputControl + 'static) -> Self {
        Control {inner: Box::new(control), field: None}
    }
    pub fn field(control: Control, field: Option<usize>) -> Self {
        Control {inner: control.inner, field}
    }
    pub fn state(&self) -> State {self.inner.state()}
    pub fn feedback(&mut self, result: &FormValidState) {self.inner.feedback(result);}
}
impl Controller for Control {
    fn view(&self) -> &dyn Drawable {self.inner.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.inner.as_mut()}
    fn retain(&mut self, ctx: &mut Context, old: &dyn Controller) {
        if let Some(old) = old.downcast_ref::<Control>() {
            self.inner.retain(ctx, old.inner.as_ref());
        }
    }
    fn dispatch(&mut self, _ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(query) = event.downcast_ref::<FormQuery>() {
            if let Some(field) = &self.field {
                query.collect(FormValues::new([(*field, self.state())]));
            }
            return vec![];
        }
        vec![event]
    }
    fn changed(&mut self) -> ListenFuture<'_, dyn Controller> {
        Box::pin(async move {
            let callback = self.inner.changed().await;
            Box::new(move |target: &mut dyn Controller, ctx: &mut Context| {
                callback(target.downcast_mut::<Control>().unwrap().inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback<dyn Controller>
        })
    }
}

#[derive(Clone, Debug)]
pub struct PageView {
    surface: Box<dyn PageSurface>,
    identity: Option<String>,
    events: Option<Box<dyn PageEvent>>,
    activation: Option<Box<dyn ptsd::utils::Callback>>,
    activate: bool,
    focused: bool,
}
impl PageView {
    pub fn new(
        ctx: &mut Context, widget: Box<dyn PageSurface>, identity: Option<String>,
        on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
        on_create: Option<ListenCallback<PageView>>,
    ) -> Self {
        let mut page = PageView {
            surface: widget, identity, events: on_event, activate: on_show.is_some(),
            activation: on_show, focused: true,
        };
        if let Some(on_create) = on_create {on_create(&mut page, ctx);}
        page
    }
    pub fn identity(&self) -> Option<&str> {self.identity.as_deref()}
    pub fn focused(&self) -> bool {self.focused}

    pub fn handle_event(&mut self, ctx: &mut Context, event: &dyn DynEvent) -> bool {
        if let Some(query) = event.downcast_ref::<FormQuery>() {
            self.surface.event(ctx, &LayoutTree::default(), Box::new(query.clone()));
        }
        if let Some(WindowEvent::Focused(focused)) = event.downcast_ref() {
            self.focused = *focused;
            self.activate = *focused && self.activation.is_some();
        } else if event.downcast_ref::<ptsd::navigation::NavigationChanged>().is_some() {
            self.focused = true;
            self.activate = self.activation.is_some();
        }
        let consumed = if let Some(mut handler) = self.events.take() {
            let consumed = handler(ctx, self, event);
            self.events = Some(handler);
            consumed
        } else {false};
        consumed || event.is::<FormQuery>()
    }
    #[allow(clippy::too_many_arguments, reason = "Page configuration uses direct arguments.")]
    pub fn refresh(
        &mut self, ctx: &mut Context, theme: &Theme, mut content: Content,
        header: Header, footer: Option<Bumper>, events: Option<Box<dyn PageEvent>>,
        activation: Option<Box<dyn ptsd::utils::Callback>>,
    ) {
        content.retain_scroll_from(ctx, self.content());
        content.retain_identity(self.content());
        *self.content_mut() = content;
        self.surface.set_header(theme, header);
        self.surface.set_footer(theme, footer);
        self.events = events;
        self.activation = activation;
        self.activate = self.focused && self.activation.is_some();
    }
}

impl Deref for PageView {
    type Target = dyn PageSurface;
    fn deref(&self) -> &Self::Target {self.surface.as_ref()}
}
impl DerefMut for PageView {
    fn deref_mut(&mut self) -> &mut Self::Target {self.surface.as_mut()}
}

impl Controller for PageView {
    fn view(&self) -> &dyn Drawable {self.surface.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.surface.as_mut()}
    fn retain(&mut self, ctx: &mut Context, old: &dyn Controller) {
        let Some(old) = old.downcast_ref::<PageView>() else {return;};
        if self.identity != old.identity {return;}
        self.focused = old.focused;
        self.content_mut().retain_scroll_from(ctx, old.content());
        if self.identity.is_none() {return;}
        self.content_mut().retain_identity(old.content());
        self.surface.retain_state(ctx, old.surface.as_ref());
    }
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if self.handle_event(ctx, event.as_ref()) {vec![]} else {vec![event]}
    }
    fn changed(&mut self) -> ListenFuture<'_, dyn Controller> {
        Box::pin(async move {
            if self.activate && self.focused {
                return Box::new(|target: &mut dyn Controller, ctx: &mut Context| {
                    let target = target.downcast_mut::<PageView>().unwrap();
                    target.activate = false;
                    if let Some(callback) = &mut target.activation {callback(ctx);}
                }) as ListenCallback<dyn Controller>;
            }
            let callback = self.surface.changed().await;
            Box::new(move |target: &mut dyn Controller, ctx: &mut Context| {
                callback(target.downcast_mut::<PageView>().unwrap().surface.as_mut().as_any_mut(), ctx);
            }) as ListenCallback<dyn Controller>
        })
    }
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        !self.handle_event(ctx, event)
    }
}

#[derive(Clone, Debug)]
pub struct AvatarView(Box<dyn AvatarSurface>);
impl AvatarView {
    pub fn new(widget: impl AvatarSurface + 'static) -> Self {AvatarView(Box::new(widget))}
    pub fn content(&self) -> &AvatarContent {self.0.content()}
    pub fn set_content(&mut self, content: AvatarContent) {self.0.set_content(content);}

    pub fn view(&self) -> &dyn Drawable {self.0.as_ref()}
    pub fn view_mut(&mut self) -> &mut dyn Drawable {self.0.as_mut()}
}

#[derive(Clone, Debug)]
pub struct CameraView(Box<dyn CameraSurface>);
impl CameraView {
    pub fn new(widget: impl CameraSurface + 'static) -> Self {CameraView(Box::new(widget))}
    pub fn reset(&mut self, theme: &Theme) {self.0.reset(theme);}
    pub fn error(&mut self, theme: &Theme, message: &str, disabled: bool) {
        self.0.error(theme, message, disabled);
    }
    pub fn disable(&mut self, disabled: bool) {self.0.disable(disabled);}
    pub fn preview(&mut self, image: Image) {self.0.preview(image);}
    pub fn zoom(&self) -> f32 {self.0.zoom()}

    pub fn view(&self) -> &dyn Drawable {self.0.as_ref()}
    pub fn view_mut(&mut self) -> &mut dyn Drawable {self.0.as_mut()}
}

#[derive(Clone, Debug)]
pub struct VideoView(Box<dyn PlaybackSurface>);
impl VideoView {
    pub fn new(widget: impl PlaybackSurface + 'static) -> Self {VideoView(Box::new(widget))}
    pub fn set_player(&mut self, player: Player, size: (u32, u32)) {self.0.set_player(player, size);}
    pub fn progress(&mut self, value: f32) {self.0.progress(value);}
    pub fn badge(&mut self, theme: &Theme, badge: PlaybackBadge) {self.0.badge(theme, badge);}
    pub fn playing(&mut self, theme: &Theme, playing: bool) {self.0.playing(theme, playing);}
    pub fn position(&mut self, theme: &Theme, seconds: u64) {self.0.position(theme, seconds);}
    pub fn duration(&mut self, theme: &Theme, seconds: u64) {self.0.duration(theme, seconds);}
}
impl VideoView {
    pub fn view(&self) -> &dyn Drawable {self.0.as_ref()}
    pub fn view_mut(&mut self) -> &mut dyn Drawable {self.0.as_mut()}
}
