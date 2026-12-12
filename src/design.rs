use futures::{FutureExt, future::{LocalBoxFuture, Shared}};
use prism::{Context, drawable::{Drawable, LayoutTree, Instruction, Rect}};
use prism::events::{ChangeHandler, DynEvent, ListenFuture, ListenCallback, WindowEvent};
use prism::hardware::{Image, Player};
use ptsd::content::Content;
use uuid::Uuid;

use std::{collections::BTreeMap, future::Future, ops::{Deref, DerefMut}, rc::Rc};

use crate::{DeferredAction, State, FormValidState, FormValues, Watcher};
use crate::form::FormQuery;
use crate::design_system::{
    Theme, PlaybackBadge, AvatarContent, Footer, Header, PageEvent, SendEvent,
};

type PageTask = Shared<LocalBoxFuture<'static, Rc<dyn Fn(&mut Context, &mut PageView)>>>;

pub trait InputControl: Drawable {
    fn state(&self) -> State;
    fn feedback(&mut self, _result: &FormValidState) {}
}
dyn_clone::clone_trait_object!(InputControl);

#[derive(Clone, Debug)]
pub struct ComposerDraft {
    pub id: Uuid,
    pub text: String,
    pub attachments: Vec<(Uuid, SendEvent)>,
    pub preparing: bool,
}

pub trait PageSurface: Drawable + dyn_clone::DynClone {
    fn content(&self) -> &Content;
    fn content_mut(&mut self) -> &mut Content;
    fn set_header(&mut self, theme: &Theme, header: Header);
    /// Refresh the footer while preserving compatible active input controls.
    fn set_footer(&mut self, theme: &Theme, footer: Option<Footer>);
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
    /// Centered digital magnification; must be finite and at least one.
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

macro_rules! delegate_drawable {
    ($($view:ident),+ $(,)?) => {$(
        impl Drawable for $view {
            fn request_width(&mut self) -> (f32, f32) {self.0.request_width()}
            fn request_height(&mut self, width: f32) -> (f32, f32) {self.0.request_height(width)}
            fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.0.layout(size)}
            fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
                self.0.draw(layout, offset, bound)
            }
            fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
                self.0.viewport(layout, offset, bound);
            }
            fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
                if let Some(old) = old.downcast_ref::<$view>() {self.0.retain(ctx, old.0.as_ref());}
            }
            fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
                self.0.event(ctx, layout, event);
            }
            fn changed(&mut self) -> ListenFuture<'_> {
                Box::pin(async move {
                    let callback = self.0.changed().await;
                    Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                        let target = target.downcast_mut::<$view>().unwrap();
                        callback(target.0.as_mut().as_any_mut(), ctx);
                    }) as ListenCallback
                })
            }
        }

    )+};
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
    pub fn boxed(control: impl InputControl + 'static) -> Box<dyn Drawable> {
        Box::new(Control {inner: Box::new(control), field: None})
    }
    pub fn field(control: Control, field: Option<usize>) -> Self {
        Control {inner: control.inner, field}
    }
    pub fn state(&self) -> State {self.inner.state()}
    pub fn feedback(&mut self, result: &FormValidState) {self.inner.feedback(result);}
}
impl Drawable for Control {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        self.inner.viewport(layout, offset, bound);
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        if let Some(old) = old.downcast_ref::<Control>() {
            self.inner.retain(ctx, old.inner.as_ref());
        }
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        if let Some(query) = event.downcast_ref::<FormQuery>() {
            if let Some(field) = &self.field {
                query.collect(FormValues::new([(*field, self.state())]));
            }
            return;
        }
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            let callback = self.inner.changed().await;
            Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                let target = target.downcast_mut::<Control>().unwrap();
                callback(target.inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback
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
    tasks: BTreeMap<Uuid, PageTask>,
}
impl PageView {
    /// Runs `on_create` once after installing the page state and handlers; clones do not rerun it.
    pub fn new(
        ctx: &mut Context, widget: Box<dyn PageSurface>, identity: Option<String>,
        on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
        on_create: Option<ListenCallback<PageView>>,
    ) -> Self {
        let mut page = PageView {
            surface: widget, identity, events: on_event, activate: on_show.is_some(),
            activation: on_show, focused: true, tasks: BTreeMap::new(),
        };
        if let Some(on_create) = on_create {on_create(&mut page, ctx);}
        page
    }
    pub fn identity(&self) -> Option<&str> {self.identity.as_deref()}
    pub fn focused(&self) -> bool {self.focused}

    /// Cloned pages share the operation's result; each page delivers its completion once.
    /// Canceling or dropping a page releases only that page's ownership.
    pub fn spawn<T: Clone + 'static>(
        &mut self, future: impl Future<Output = T> + 'static,
        complete: impl Fn(&mut Context, &mut PageView, T) + 'static,
    ) -> Uuid {
        let id = Uuid::new_v4();
        self.tasks.insert(id, async move {
            let result = future.await;
            Rc::new(move |ctx: &mut Context, page: &mut PageView| complete(ctx, page, result.clone()))
                as Rc<dyn Fn(&mut Context, &mut PageView)>
        }.boxed_local().shared());
        id
    }
    pub fn pending(&self, id: Uuid) -> bool {self.tasks.contains_key(&id)}
    pub fn cancel(&mut self, id: Uuid) {self.tasks.remove(&id);}

    pub fn watch<W: Watcher>(&mut self, ctx: &mut Context, mut watcher: W, update: impl Fn(&mut Context, &mut PageView, W::Output) + Clone + 'static) {
        let (value, future) = watcher.observe(ctx);
        let next = update.clone();
        self.spawn(future, move |ctx, page, (changed, watcher)| {
            if changed.is_some() {page.watch(ctx, watcher, next.clone());}
        });
        update(ctx, self, value);
    }
    pub fn handle_event(&mut self, ctx: &mut Context, event: &dyn DynEvent) -> bool {
        if let Some(action) = event.downcast_ref::<DeferredAction>() {
            let action = action.clone();
            self.spawn(async move {action.complete().await}, |ctx, _, mut callback| callback(ctx));
            return true;
        }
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
    pub fn refresh(
        &mut self, ctx: &mut Context, theme: &Theme, mut content: Content,
        header: Header, footer: Option<Footer>, events: Option<Box<dyn PageEvent>>,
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

impl Drawable for PageView {
    fn request_width(&mut self) -> (f32, f32) {self.surface.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.surface.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.surface.layout(size)}
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        self.surface.viewport(layout, offset, bound);
    }
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.surface.draw(layout, offset, bound)
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        let Some(old) = old.downcast_ref::<PageView>() else {return;};
        if self.identity != old.identity {return;}
        self.focused = old.focused;
        self.content_mut().retain_scroll_from(ctx, old.content());
        if self.identity.is_none() {return;}
        self.content_mut().retain_identity(old.content());
        self.surface.retain_state(ctx, old.surface.as_ref());
        // Tasks and lifecycle closures must remain paired; new pages create their own tasks.
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        if self.handle_event(ctx, event.as_ref()) {return;}
        self.surface.event(ctx, layout, event);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            if self.activate && self.focused {
                return Box::new(|target: &mut dyn std::any::Any, ctx: &mut Context| {
                    let target = target.downcast_mut::<PageView>().unwrap();
                    target.activate = false;
                    if let Some(callback) = &mut target.activation {callback(ctx);}
                }) as ListenCallback;
            }
            let view: ListenFuture<'_, PageView> = Box::pin(async {
                let callback = self.surface.changed().await;
                Box::new(move |target: &mut PageView, ctx: &mut Context| {
                    callback(target.surface.as_mut().as_any_mut(), ctx);
                }) as ListenCallback<PageView>
            });
            let tasks: ListenFuture<'_, PageView> = Box::pin(async {
                let waits = self.tasks.iter().map(|(id, task)| {
                    let id = *id;
                    // A canceled listener must leave the stored result readable next time.
                    let task = task.clone();
                    Box::pin(async move {
                        let complete = task.await;
                        Box::new(move |page: &mut PageView, ctx: &mut Context| {
                            if page.tasks.remove(&id).is_some() {complete(ctx, page);}
                        }) as ListenCallback<PageView>
                    }) as ListenFuture<'_, PageView>
                }).collect();
                ChangeHandler::select(waits).await
            });
            let callback = ChangeHandler::select(vec![view, tasks]).await;
            Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                callback(target.downcast_mut::<PageView>().unwrap(), ctx);
            }) as ListenCallback
        })
    }
}

#[derive(Clone, Debug)]
pub struct AvatarView(Box<dyn AvatarSurface>);
impl AvatarView {
    pub fn new(widget: impl AvatarSurface + 'static) -> Self {Self(Box::new(widget))}
    pub fn content(&self) -> &AvatarContent {self.0.content()}
    pub fn set_content(&mut self, content: AvatarContent) {self.0.set_content(content);}
}

delegate_drawable!(AvatarView);

#[derive(Clone, Debug)]
pub struct CameraView(Box<dyn CameraSurface>);
impl CameraView {
    pub fn new(widget: impl CameraSurface + 'static) -> Self {Self(Box::new(widget))}
    pub fn reset(&mut self, theme: &Theme) {self.0.reset(theme);}
    pub fn error(&mut self, theme: &Theme, message: &str, disabled: bool) {
        self.0.error(theme, message, disabled);
    }
    pub fn disable(&mut self, disabled: bool) {self.0.disable(disabled);}
    pub fn preview(&mut self, image: Image) {self.0.preview(image);}
    pub fn zoom(&self) -> f32 {self.0.zoom()}
}

delegate_drawable!(CameraView);

#[derive(Clone, Debug)]
pub struct VideoView(Box<dyn PlaybackSurface>);
impl VideoView {
    pub fn new(widget: impl PlaybackSurface + 'static) -> Self {Self(Box::new(widget))}
    pub fn set_player(&mut self, player: Player, size: (u32, u32)) {self.0.set_player(player, size);}
    pub fn progress(&mut self, value: f32) {self.0.progress(value);}
    pub fn badge(&mut self, theme: &Theme, badge: PlaybackBadge) {self.0.badge(theme, badge);}
    pub fn playing(&mut self, theme: &Theme, playing: bool) {self.0.playing(theme, playing);}
    pub fn position(&mut self, theme: &Theme, seconds: u64) {self.0.position(theme, seconds);}
    pub fn duration(&mut self, theme: &Theme, seconds: u64) {self.0.duration(theme, seconds);}
}
delegate_drawable!(VideoView);
