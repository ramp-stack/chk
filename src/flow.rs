use prism::drawable::{Component, Drawable, LayoutTree};
use prism::events::{DynEvent, OnChange, OnEvent, on_change, on_event};
use ptsd::layout::Stack;
use ptsd::navigation::{
    Flow as NavigationFlow, FlowContainer, NavigationChanged, NavigationEvent,
};

use std::{cell::RefCell, fmt::Debug, rc::Rc};

use crate::design_system::{Callback, Context, FormEvent, Theme};
use crate::form::{Form, FormQuery, Review, Success};
use crate::page::{Page, PageType};
use crate::closure::NavFn;
use crate::{
    Action, Bumper, Display, Offset, PageChanged,
};

#[derive(Debug, Clone)]
pub struct Flow(pub Vec<Page>);
impl From<Page> for Flow {
    fn from(page: Page) -> Self {Flow(vec![page])}
}

impl Flow {
    pub fn new(builders: Vec<Page>) -> Self {
        Flow(builders)
    }

    pub fn action_target(
        prompt: (&str, &str), target: Display, action: (&str, Action),
        cancel: (&str, Action), completion: Option<(&str, &str)>,
    ) -> Self {
        let mut pages = vec![Page::Static(Box::new(PageType::display(
            prompt.0, vec![target.clone(), Display::confirmation_message(prompt.1)], None,
            Bumper::double(action.0, action.1, cancel.0, cancel.1), Offset::Center,
        )))];
        if let Some((title, message)) = completion {
            pages.push(Page::Static(Box::new(PageType::display(
                title, vec![target, Display::confirmation_message(message)],
                None, Bumper::Done, Offset::Center,
            ))));
        }
        Flow(pages)
    }

    pub fn from_form(form: Form) -> Self {
        match form {
            Form::Flow {inputs, on_submit, review, success} => {
                let mut pages: Vec<Page> = vec![];

                let mut submit = review.is_none().then(|| on_submit.clone());

                inputs.into_iter().enumerate().rev().map(|(index, input)| {
                    Page::Static(Box::new(PageType::Form {
                        items: vec![input], first: index, on_submit: submit.take(),
                    }))
                }).collect::<Vec<Page>>().into_iter().rev().for_each(|s| pages.push(s));

                if let Some(review) = review {
                    pages.push(Page::Static(Box::new(Review::page(
                        &review.title, review.primary_label.as_deref(), review.getter, on_submit.clone(),
                    ))));
                }

                if let Some(success) = success {
                    pages.push(Page::Static(Box::new(Success::page(
                        &success.title, success.getter, submit.clone(),
                    ))));
                }

                Flow(pages)
            },
            Form::Page {title, inputs, display, on_save} => {
                Flow(vec![Page::Static(Box::new(PageType::edit(
                    &title, None, inputs, display, on_save,
                )))])
            }
        }
    }

    pub fn build(&mut self, ctx: &mut Context, theme: &Theme) -> Box<dyn Callback> {
        let flow = self.build_as_flow(ctx, theme);

        Box::new(move |ctx: &mut Context, _: &Theme| {
            ctx.emit(NavigationEvent::push(flow.clone()));
        })
    }

    pub fn show(&mut self, ctx: &mut Context, theme: &Theme) {
        let flow = self.build_as_flow(ctx, theme);
        ctx.emit(NavigationEvent::push(flow));
    }

    pub fn build_as_flow(&mut self, ctx: &mut Context, theme: &Theme) -> FlowWrapper {
        let length = self.0.len();
        let next = NavFn(Rc::new(RefCell::new(|ctx: &mut Context, _: &Theme| {
            ctx.emit(NavigationEvent::Next);
        })));
        FlowWrapper::new(NavigationFlow::new(self.0.iter().enumerate().map(|(index, page)| {
            page.build(ctx, theme, (index + 1 < length).then(|| next.clone()), length)
        }).collect()))
    }
}

#[derive(Debug, Component, Clone)]
pub struct FlowWrapper(Stack, NavigationFlow, #[skip] bool);
impl FlowWrapper {
    pub fn new(flow: NavigationFlow) -> Self {FlowWrapper(Stack::default(), flow, true)}

    pub fn refresh(&mut self, ctx: &mut Context) {
        let query = FormQuery::default();
        for page in self.1.stored.iter_mut().take(self.1.index).chain(self.1.current.iter_mut()) {
            page.event(ctx, &LayoutTree::default(), Box::new(query.clone()));
        }
        if let Some(current) = &mut self.1.current {
            current.event(ctx, &LayoutTree::default(), Box::new(query.values()));
        }
    }
}

#[on_change(async {if !self.2 {std::future::pending::<()>().await;}})]
impl OnChange<()> for FlowWrapper {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {
        self.2 = false;
        self.refresh(ctx);
    }
}

#[on_event]
impl OnEvent<FormEvent> for FlowWrapper {
    fn on(&mut self, ctx: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(event, FormEvent::Changed(_)) {self.refresh(ctx);}
        prism::events![event]
    }
}

#[on_event]
impl OnEvent<NavigationChanged> for FlowWrapper {
    fn on(&mut self, ctx: &mut Context, event: NavigationChanged) -> Vec<Box<dyn DynEvent>> {
        self.refresh(ctx);
        prism::events![event]
    }
}

#[on_event]
impl OnEvent<PageChanged> for FlowWrapper {
    fn on(&mut self, ctx: &mut Context, event: PageChanged) -> Vec<Box<dyn DynEvent>> {
        self.refresh(ctx);
        prism::events![event]
    }
}

impl FlowContainer for FlowWrapper {
    fn flow(&mut self) -> &mut NavigationFlow {&mut self.1}
}
