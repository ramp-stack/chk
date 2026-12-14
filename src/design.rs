use prism::{Context, drawable::{Drawable, LayoutTree}};
use prism::events::{ChangeHandler, DynEvent, ListenFuture, ListenCallback, WindowEvent};
use ptsd::content::Content;
pub use ptsd::input::ComposerDraft;
pub use ptsd::display::Controller;
use uuid::Uuid;

use std::{fmt, mem::{Discriminant, discriminant}, ops::{Deref, DerefMut}, rc::Rc};

use crate::{State, FormValues, Item, Page, PageBuilder};
use crate::form::FormQuery;
use crate::design_system::{
    Theme, Bumper, Callback, Header, PageEvent,
};

type ReadInput = Rc<dyn Fn(&dyn Drawable) -> State>;
type InputFeedback = Rc<dyn Fn(&mut dyn Drawable, &Result<String, String>)>;
type ReadContent = Rc<dyn Fn(&dyn Drawable) -> &Content>;
type EditContent = Rc<dyn Fn(&mut dyn Drawable) -> &mut Content>;
type UpdatePageHeaderFooter = Rc<dyn Fn(&mut dyn Drawable, &Theme, Header, Option<Bumper>)>;
type DisableActions = Rc<dyn Fn(&mut dyn Drawable, bool)>;
type ComposerState = Rc<dyn Fn(&mut dyn Drawable) -> Option<(Uuid, bool)>>;
type RetainPage = Rc<dyn Fn(&mut dyn Drawable, &mut Context, &dyn Drawable)>;

#[derive(Clone)]
pub struct PageSurface {
    widget: Box<dyn Drawable>,
    read_content: ReadContent,
    edit_content: EditContent,
    update_header_footer: UpdatePageHeaderFooter,
    disable_actions: DisableActions,
    composer_state: ComposerState,
    retain_state: RetainPage,
}
impl PageSurface {
    pub fn new<W: Drawable + 'static>(
        widget: W, read_content: fn(&W) -> &Content, edit_content: fn(&mut W) -> &mut Content,
        update_header_footer: fn(&mut W, &Theme, Header, Option<Bumper>),
        disable_actions: fn(&mut W, bool), composer_state: fn(&mut W) -> Option<(Uuid, bool)>,
        retain_state: fn(&mut W, &mut Context, &W),
    ) -> Self {
        PageSurface {
            widget: Box::new(widget),
            read_content: Rc::new(move |widget| read_content(widget.downcast_ref::<W>().unwrap())),
            edit_content: Rc::new(move |widget| edit_content(widget.downcast_mut::<W>().unwrap())),
            update_header_footer: Rc::new(move |widget, theme, header, footer| {
                update_header_footer(widget.downcast_mut::<W>().unwrap(), theme, header, footer);
            }),
            disable_actions: Rc::new(move |widget, disabled| {
                disable_actions(widget.downcast_mut::<W>().unwrap(), disabled);
            }),
            composer_state: Rc::new(move |widget| composer_state(widget.downcast_mut::<W>().unwrap())),
            retain_state: Rc::new(move |widget, ctx, old| {
                if let Some(old) = old.downcast_ref::<W>() {
                    retain_state(widget.downcast_mut::<W>().unwrap(), ctx, old);
                }
            }),
        }
    }
    pub fn content(&self) -> &Content {(self.read_content)(self.widget.as_ref())}
    pub fn content_mut(&mut self) -> &mut Content {(self.edit_content)(self.widget.as_mut())}
    pub fn disable_actions(&mut self, disabled: bool) {(self.disable_actions)(self.widget.as_mut(), disabled);}
    pub fn composer_state(&mut self) -> Option<(Uuid, bool)> {(self.composer_state)(self.widget.as_mut())}
}
impl fmt::Debug for PageSurface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PageSurface").field("widget", &self.widget).finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub struct Control {
    inner: Box<dyn Drawable>,
    read_value: ReadInput,
    show_feedback: Option<InputFeedback>,
    field: Option<usize>,
}
impl Control {
    pub fn new<W: Drawable + 'static>(
        widget: W, read_value: fn(&W) -> State, show_feedback: Option<fn(&mut W, &Result<String, String>)>,
    ) -> Self {
        Control {
            inner: Box::new(widget),
            read_value: Rc::new(move |widget| read_value(widget.downcast_ref::<W>().unwrap())),
            show_feedback: show_feedback.map(|feedback| {
                Rc::new(move |widget: &mut dyn Drawable, result: &Result<String, String>| {
                    feedback(widget.downcast_mut::<W>().unwrap(), result);
                }) as InputFeedback
            }),
            field: None,
        }
    }
    pub fn field(control: Control, field: Option<usize>) -> Self {Control {field, ..control}}
    pub fn state(&self) -> State {(self.read_value)(self.inner.as_ref())}
    pub fn feedback(&mut self, result: &Result<String, String>) {
        if let Some(feedback) = &self.show_feedback {feedback(self.inner.as_mut(), result);}
    }
}
impl fmt::Debug for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Control").field("widget", &self.inner).field("field", &self.field).finish_non_exhaustive()
    }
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
    surface: PageSurface,
    identity: Option<String>,
    events: Option<Box<dyn PageEvent>>,
    activation: Option<Box<dyn ptsd::utils::Callback>>,
    activate: bool,
    focused: bool,
    builders: Vec<Box<dyn PageBuilder>>,
    theme: Option<Theme>,
    is_root: bool,
    next: Option<Box<dyn Callback>>,
    flow_len: usize,
    kind: Option<Discriminant<Page>>,
    edge_to_edge: bool,
}
impl PageView {
    pub fn new(
        ctx: &mut Context, widget: PageSurface, identity: Option<String>,
        on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
        on_create: Option<ListenCallback<PageView>>,
    ) -> Self {
        let mut page = PageView {
            surface: widget, identity, events: on_event, activate: on_show.is_some(),
            activation: on_show, focused: true, builders: vec![], theme: None,
            is_root: false, next: None, flow_len: 1, kind: None, edge_to_edge: false,
        };
        if let Some(on_create) = on_create {on_create(&mut page, ctx);}
        page
    }
    pub fn watching(
        ctx: &mut Context, theme: &Theme, mut builder: Box<dyn PageBuilder>,
        is_root: bool, next: Option<Box<dyn Callback>>, flow_len: usize,
    ) -> Self {
        let definition = builder.build(ctx, theme);
        let page = definition.view(ctx, theme, is_root, next.clone(), flow_len);
        PageView {
            kind: page.kind.or(Some(discriminant(&definition))),
            edge_to_edge: if page.builders.is_empty() {
                matches!(definition, Page::Content {edge_to_edge: true, ..})
            } else {page.edge_to_edge},
            builders: std::iter::once(builder).chain(page.builders).collect(),
            theme: Some(theme.clone()), is_root, next, flow_len, ..page
        }
    }

    pub fn rebuild(&mut self, ctx: &mut Context, index: usize) {
        let theme = self.theme.clone().unwrap();
        let mut builders = std::mem::take(&mut self.builders);
        let definition = builders[index].build(ctx, &theme);
        builders.truncate(index + 1);
        if self.refresh_content(ctx, &definition) {
            self.builders = builders;
            return;
        }
        let mut page = definition.view(ctx, &theme, self.is_root, self.next.clone(), self.flow_len);
        let kind = page.kind.or(Some(discriminant(&definition)));
        let edge_to_edge = if page.builders.is_empty() {
            matches!(definition, Page::Content {edge_to_edge: true, ..})
        } else {page.edge_to_edge};
        if kind == self.kind {page.retain(ctx, self);}
        builders.append(&mut page.builders);
        *self = PageView {
            builders, theme: Some(theme), is_root: self.is_root, next: self.next.clone(),
            flow_len: self.flow_len, kind, edge_to_edge, ..page
        };
    }

    pub fn refresh_content(&mut self, ctx: &mut Context, definition: &Page) -> bool {
        let Page::Content {
            header, items, offset, lifecycle, bumper, identity, reveal_child, edge_to_edge,
        } = definition else {return false;};
        if self.kind != Some(discriminant(definition)) || self.edge_to_edge != *edge_to_edge
            || self.identity != *identity || (identity.is_none() && lifecycle.is_some()) {return false;}
        let theme = self.theme.clone().unwrap();
        let (events, activation, on_create) = lifecycle.as_ref()
            .map(|build| build(ctx, &theme, self.next.clone(), self.flow_len))
            .unwrap_or((None, None, None));
        if on_create.is_some() {return false;}
        let mut content = Content::with_children(*offset,
            Item::collection(ctx, &theme, items.clone(), *offset),
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), *reveal_child);
        content.retain_scroll_from(ctx, self.content());
        content.retain_identity(self.content());
        *self.content_mut() = content;
        (self.surface.update_header_footer)(self.surface.widget.as_mut(), &theme,
            header.clone().for_page(self.is_root, matches!(bumper, Bumper::Done)
                || matches!(bumper, Bumper::Default) && self.next.is_none(), self.flow_len),
            bumper.resolve(self.is_root, self.next.clone(), self.flow_len));
        self.events = events;
        self.activation = activation;
        self.activate = self.focused && self.activation.is_some();
        true
    }

    pub fn focused(&self) -> bool {self.focused}

    pub fn handle_event(&mut self, ctx: &mut Context, event: &dyn DynEvent) -> bool {
        if let Some(query) = event.downcast_ref::<FormQuery>() {
            self.surface.widget.event(ctx, &LayoutTree::default(), Box::new(query.clone()));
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

}

impl Deref for PageView {
    type Target = PageSurface;
    fn deref(&self) -> &Self::Target {&self.surface}
}
impl DerefMut for PageView {
    fn deref_mut(&mut self) -> &mut Self::Target {&mut self.surface}
}

impl Controller for PageView {
    fn view(&self) -> &dyn Drawable {self.surface.widget.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.surface.widget.as_mut()}
    fn retain(&mut self, ctx: &mut Context, old: &dyn Controller) {
        let Some(old) = old.downcast_ref::<PageView>() else {return;};
        if self.identity != old.identity {return;}
        self.focused = old.focused;
        self.content_mut().retain_scroll_from(ctx, old.content());
        if self.identity.is_none() {return;}
        self.content_mut().retain_identity(old.content());
        (self.surface.retain_state)(self.surface.widget.as_mut(), ctx, old.surface.widget.as_ref());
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
            let mut waits: Vec<ListenFuture<'_, dyn Controller>> = self.builders.iter_mut()
                .enumerate().map(|(index, builder)| -> ListenFuture<'_, dyn Controller> {
                    Box::pin(async move {
                        if builder.next().await.is_none() {std::future::pending::<()>().await;}
                        Box::new(move |target: &mut dyn Controller, ctx: &mut Context| {
                            target.downcast_mut::<PageView>().unwrap().rebuild(ctx, index);
                        }) as ListenCallback<dyn Controller>
                    })
                }).collect();
            let widget = &mut self.surface.widget;
            waits.push(Box::pin(async move {
                let callback = widget.changed().await;
                Box::new(move |target: &mut dyn Controller, ctx: &mut Context| {
                    callback(target.view_mut().as_any_mut(), ctx);
                }) as ListenCallback<dyn Controller>
            }));
            ChangeHandler::select(waits).await
        })
    }
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        !self.handle_event(ctx, event)
    }
}
