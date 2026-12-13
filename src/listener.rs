use prism::Context;
use prism::events::{Event, ChildEvent, DynEvent};
use ptsd::navigation::AppPage;
use uuid::Uuid;

use std::mem::{Discriminant, discriminant};

use crate::design_system::{FormEvent, Theme};
use crate::form::FormQuery;
use crate::{PageType, PageBuilder, NavFn, StackPage};

#[derive(Debug, Clone, Copy)]
pub struct PageChanged(pub Uuid);
impl Event for PageChanged {
    fn pass(&self, _ctx: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(*self);}
    }
}

#[derive(Debug, Clone)]
pub struct Listener {
    page: Box<dyn AppPage>,
    builder: Box<dyn PageBuilder>,
    theme: Theme,
    is_root: bool,
    next: Option<NavFn>,
    flow_len: usize,
    id: Uuid,
    kind: Discriminant<PageType>,
    edge_to_edge: bool,
    deferred: bool,
    retry: bool,
}

impl Listener {
    pub fn new(ctx: &mut Context, theme: &Theme, mut builder: Box<dyn PageBuilder>, is_root: bool, next: Option<NavFn>, flow_len: usize) -> Self {
        let page_type = builder.build(ctx, theme);
        Listener {
            page: if is_root {
                page_type.build_root(ctx, theme)
            } else {
                page_type.build(ctx, theme, next.clone(), flow_len)
            }, builder,
            theme: theme.clone(),
            is_root, next, flow_len,
            id: Uuid::new_v4(), kind: discriminant(&page_type),
            edge_to_edge: matches!(&page_type, PageType::Content {edge_to_edge: true, ..}),
            deferred: false, retry: false,
        }
    }
    pub fn id(&self) -> Uuid {self.id}

    pub fn refresh(&mut self, ctx: &mut Context) {
        self.retry = false;
        let page_type = self.builder.build(ctx, &self.theme);
        let kind = discriminant(&page_type);
        let edge_to_edge = matches!(&page_type, PageType::Content {edge_to_edge: true, ..});
        if kind == self.kind && FormQuery::has_edits(ctx, self.page.as_mut()) {
            self.deferred = true;
            return;
        }
        self.deferred = false;
        if edge_to_edge == self.edge_to_edge
            && let Some(page) = self.theme.controller_mut(self.page.as_mut()).and_then(|controller| controller.downcast_mut::<StackPage>())
            && page_type.refresh_content(ctx, &self.theme, page,
                self.is_root, self.next.clone(), self.flow_len) {
            ctx.emit(PageChanged(self.id));
            return;
        }
        let mut page = if self.is_root {
            page_type.build_root(ctx, &self.theme)
        } else {
            page_type.build(ctx, &self.theme, self.next.clone(), self.flow_len)
        };
        // The boxed AppPage wrapper does not forward retention to its page.
        if kind == self.kind {page.as_mut().retain(ctx, self.page.as_ref());}
        self.kind = kind;
        self.edge_to_edge = edge_to_edge;
        self.page = page;
        ctx.emit(PageChanged(self.id));
    }

    pub fn on_builder_changed(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}

    pub fn on_retry_changed(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}

    pub fn on_form_event(&mut self, _: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if self.deferred {self.retry = true;}
        prism::events![event]
    }
}

impl crate::Controller for Listener {
    fn view(&self) -> &dyn prism::drawable::Drawable {self.page.as_ref()}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {self.page.as_mut()}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(value) = event.downcast_ref::<FormEvent>() {return self.on_form_event(ctx, value.clone());}
        vec![event]
    }
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        self.page.before_navigation(ctx, event)
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.builder;
        waits.push(Box::pin(async move {
            let update = (async {
                if source.next().await.is_none() {std::future::pending::<()>().await;}
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<Listener>().unwrap().on_builder_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let source = &mut self.retry;
        waits.push(Box::pin(async move {
            let update = (async {if !*source {std::future::pending::<()>().await;}}).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<Listener>().unwrap().on_retry_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = self.page.as_mut();
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}
