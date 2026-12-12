use futures::{FutureExt, future::{LocalBoxFuture, Shared}};
use prism::{Context, drawable::{Drawable, LayoutTree, Instruction, Rect}};
use prism::events::{ChangeHandler, DynEvent, ListenFuture, ListenCallback, Timer, WindowEvent};
use prism::hardware::{Image, Player};
use ptsd::content::Content;
use uuid::Uuid;

use std::{collections::BTreeMap, future::Future, rc::Rc, time::Duration};

use crate::{DeferredAction, State, FormItem, FormValidState, FormValues, Watcher};
use crate::form::{FormQuery, SubmitRequest};
use crate::design_system::{
    Theme, PlaybackBadge, AvatarContent, Footer, FormEvent, Header, PageEvent, SendEvent,
};
use crate::typing_ui::TypingPanel;
use crate::{Bumper, Item, NavFn, PageType};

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
    fn set_footer(&mut self, theme: &Theme, footer: Footer);
    fn disable_actions(&mut self, disabled: bool);
    fn composer_state(&mut self) -> Option<(Uuid, bool)>;
    fn composer_draft(&mut self) -> Option<ComposerDraft> {None}
    fn composer_pending(&mut self, _ctx: &mut Context, _pending: bool) {}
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
    field: Option<Rc<FormItem>>,
}
impl Control {
    pub fn new(control: impl InputControl + 'static) -> Self {
        Control {inner: Box::new(control), field: None}
    }
    pub fn boxed(control: impl InputControl + 'static) -> Box<dyn Drawable> {
        Box::new(Control {inner: Box::new(control), field: None})
    }
    pub fn field(control: Control, field: Option<&FormItem>) -> Self {
        Control {inner: control.inner, field: field.map(|field| Rc::new(field.clone()))}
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
                query.collect(FormValues::new([(field.clone(), self.state())]));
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
    timeout: Option<Uuid>,
    values: FormValues,
    validity: Option<(Uuid, bool)>,
    tasks: BTreeMap<Uuid, PageTask>,
}
impl PageView {
    /// Runs `on_create` once after installing the page state and handlers; clones do not rerun it.
    pub fn new(
        ctx: &mut Context, mut widget: Box<dyn PageSurface>, identity: Option<String>,
        on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
        on_create: Option<ListenCallback<PageView>>,
    ) -> Self {
        let query = FormQuery::default();
        widget.event(ctx, &LayoutTree::default(), Box::new(query.clone()));
        let values = query.values();
        let mut page = PageView {
            surface: widget, identity, events: on_event, activate: on_show.is_some(),
            activation: on_show, focused: true, timeout: None,
            values, validity: None, tasks: BTreeMap::new(),
        };
        if let Some(on_create) = on_create {on_create(&mut page, ctx);}
        page
    }
    pub fn content(&self) -> &Content {self.surface.content()}
    pub fn content_mut(&mut self) -> &mut Content {self.surface.content_mut()}
    pub fn disable_actions(&mut self, disabled: bool) {self.surface.disable_actions(disabled);}
    pub fn restore_actions(&mut self) {
        let valid = self.validity.is_some_and(|(id, valid)| id == self.content().id() && valid);
        self.surface.disable_actions(!valid);
    }
    pub fn composer_state(&mut self) -> Option<(Uuid, bool)> {self.surface.composer_state()}
    pub fn composer_draft(&mut self) -> Option<ComposerDraft> {self.surface.composer_draft()}
    pub fn composer_pending(&mut self, ctx: &mut Context, pending: bool) {
        self.surface.composer_pending(ctx, pending);
    }
    pub fn composer_error(&mut self, ctx: &mut Context, error: Option<String>) {
        self.surface.composer_error(ctx, error);
    }
    pub fn composer_commit(&mut self, ctx: &mut Context, draft: &ComposerDraft) -> bool {
        self.surface.composer_commit(ctx, draft)
    }
    pub fn focused(&self) -> bool {self.focused}
    pub fn values(&self) -> FormValues {self.values.clone()}
    pub fn refresh_values(&mut self, ctx: &mut Context) {
        let query = FormQuery::default();
        self.surface.event(ctx, &LayoutTree::default(), Box::new(query.clone()));
        self.values = query.values();
    }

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
            self.refresh_values(ctx);
            query.collect(self.values());
        } else if event.is::<SubmitRequest>() || matches!(
            event.downcast_ref::<FormEvent>(), Some(FormEvent::Changed(id)) if *id == self.content().id(),
        ) {
            self.refresh_values(ctx);
        }
        if let Some(FormEvent::Validated {id, valid}) = event.downcast_ref()
            && *id == self.content().id() {
            self.validity = Some((*id, *valid));
            self.surface.disable_actions(!valid);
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
    pub fn after(&mut self, duration: Duration, callback: impl ptsd::utils::Callback) {
        if let Some(previous) = self.timeout.take() {self.cancel(previous);}
        let callback = Box::new(callback) as Box<dyn ptsd::utils::Callback>;
        self.timeout = Some(self.spawn(async move {Timer::new(duration).next().await;},
            move |ctx, page, ()| {
                page.timeout = None;
                (callback.clone())(ctx);
            }));
    }

    pub fn refresh_conversation(
        &mut self, ctx: &mut Context, theme: &Theme, page: &PageType,
        next: Option<NavFn>, flow_len: usize,
    ) -> bool {
        let PageType::Content {
            header: header @ Header::Messaging {..}, items, offset, lifecycle,
            bumper: Bumper::Footer(footer), identity, reveal_child, ..
        } = page else {return false;};
        if identity.is_none() || self.identity != *identity {return false;}
        let children = Item::collection(ctx, theme, items.clone(), *offset);
        let mut content = Content::with_children(*offset, children,
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), *reveal_child);
        content.retain_scroll_from(ctx, self.content());
        content.retain_identity(self.content());
        if let (Some(current), Some(replacement)) = (
            self.content_mut().find::<TypingPanel>(), content.find::<TypingPanel>(),
        ) {
            std::mem::swap(current, replacement);
            replacement.refresh(ctx);
        }
        *self.content_mut() = content;

        let mut header = header.clone();
        if let Header::Messaging {steps, ..} = &mut header {*steps = flow_len;}
        self.surface.set_header(theme, header);
        // Keep the actual composer, native editor, attachments and pending work alive.
        if !matches!(footer, Footer::Input {..}) || self.composer_state().is_none() {
            self.surface.set_footer(theme, footer.clone());
        }
        let (events, activation, _) = lifecycle.as_ref()
            .map(|build| build(ctx, theme, next, flow_len)).unwrap_or((None, None, None));
        self.events = events;
        self.activation = activation;
        self.activate = self.focused && self.activation.is_some();
        true
    }

    pub fn retain(&mut self, ctx: &mut Context, old: &Self) {
        if self.identity != old.identity {return;}
        self.focused = old.focused;
        self.content_mut().retain_scroll_from(ctx, old.content());
        if self.identity.is_none() {return;}
        self.content_mut().retain_identity(old.content());
        self.surface.retain_state(ctx, old.surface.as_ref());
        self.timeout = old.timeout;
        self.tasks = old.tasks.clone();
        self.validity = old.validity;
        self.values = old.values.clone();
    }
}

impl Drawable for PageView {
    fn request_width(&mut self) -> (f32, f32) {self.surface.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.surface.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.surface.layout(size)}
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.surface.draw(layout, offset, bound)
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        if let Some(old) = old.downcast_ref::<PageView>() {PageView::retain(self, ctx, old);}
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
