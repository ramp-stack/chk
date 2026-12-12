use prism::{Context, drawable::Component};
use prism::events::{on_change, on_event, OnChange, OnEvent, Event, ChildEvent, DynEvent};
use ptsd::{layout::Stack, navigation::AppPage};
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

#[derive(Debug, Component, Clone)]
pub struct Listener {
    layout: Stack,
    page: Box<dyn AppPage>,
    #[skip]
    builder: Box<dyn PageBuilder>,
    #[skip]
    theme: Theme,
    #[skip]
    is_root: bool,
    #[skip]
    next: Option<NavFn>,
    #[skip]
    flow_len: usize,
    #[skip]
    id: Uuid,
    #[skip]
    kind: Discriminant<PageType>,
    #[skip]
    edge_to_edge: bool,
    #[skip]
    deferred: bool,
    #[skip]
    retry: bool,
}

impl AppPage for Listener {
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        self.page.before_navigation(ctx, event)
    }
}

impl Listener {
    pub fn new(ctx: &mut Context, theme: &Theme, mut builder: Box<dyn PageBuilder>, is_root: bool, next: Option<NavFn>, flow_len: usize) -> Self {
        let page_type = builder.build(ctx, theme);
        let kind = discriminant(&page_type);
        let edge_to_edge = matches!(&page_type, PageType::Content {edge_to_edge: true, ..});
        let page = if is_root {
            page_type.build_root(ctx, theme)
        } else {
            page_type.build(ctx, theme, next.clone(), flow_len)
        };
        Listener {
            layout: Stack::default(),
            page, builder,
            theme: theme.clone(),
            is_root, next, flow_len,
            id: Uuid::new_v4(), kind, edge_to_edge,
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
            && let Some(page) = self.page.downcast_mut::<StackPage>()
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
}

#[on_change(async {
    if self.builder.next().await.is_none() {std::future::pending::<()>().await;}
})]
impl OnChange<()> for Listener {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}
}

#[on_change(async {if !self.retry {std::future::pending::<()>().await;}})]
impl OnChange<()> for Listener {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}
}

#[on_event]
impl OnEvent<FormEvent> for Listener {
    fn on(&mut self, _: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if self.deferred {self.retry = true;}
        prism::events![event]
    }
}
