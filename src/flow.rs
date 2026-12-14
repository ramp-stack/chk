use prism::drawable::{Drawable, LayoutTree};
use prism::events::DynEvent;
use ptsd::navigation::{
    Flow as NavigationFlow, FlowContainer, NavigationChanged, NavigationEvent,
};

use std::{cell::RefCell, fmt::Debug, rc::Rc};

use crate::design_system::{Callback, Context, Theme};
use crate::form::{Form, FormValues, SubmitRequest};
use crate::page::Page;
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
        let mut pages = vec![Page::display(
            prompt.0, vec![target.clone(), Display::confirmation_message(prompt.1)], None,
            Bumper::double(action.0, action.1, cancel.0, cancel.1), Offset::Center,
        )];
        if let Some((title, message)) = completion {
            pages.push(Page::display(
                title, vec![target, Display::confirmation_message(message)],
                None, Bumper::Done, Offset::Center,
            ));
        }
        Flow(pages)
    }

    pub fn from_form(form: Form) -> Self {
        match form {
            Form::Flow {inputs, mut on_submit, pages} => {
                let mut fields = inputs.into_iter().enumerate().rev().map(|(index, input)| {
                    Page::Form {
                        items: vec![input], first: index, on_submit: on_submit.take(),
                    }
                }).collect::<Vec<_>>();
                fields.reverse();
                fields.extend(pages);
                Flow(fields)
            },
            Form::Page {title, inputs, display, on_save} => {
                Flow(vec![Page::edit(
                    &title, None, inputs, display, on_save,
                )])
            }
        }
    }

    pub fn build(&mut self, ctx: &mut Context, theme: &Theme) -> Box<dyn Callback> {
        let flow = self.build_as_flow(ctx, theme);

        Box::new(move |ctx: &mut Context, _: &Theme| {
            ctx.emit(NavigationEvent::Push(Some(flow.clone()), vec![]));
        })
    }

    pub fn show(&mut self, ctx: &mut Context, theme: &Theme) {
        let flow = self.build_as_flow(ctx, theme);
        ctx.emit(NavigationEvent::Push(Some(flow), vec![]));
    }

    pub fn build_as_flow(&mut self, ctx: &mut Context, theme: &Theme) -> Box<dyn FlowContainer> {
        let length = self.0.len();
        let next = NavFn(Rc::new(RefCell::new(|ctx: &mut Context, _: &Theme| {
            ctx.emit(NavigationEvent::Next);
        })));
        theme.flow_controller(Box::new(FlowWrapper::new(NavigationFlow::new(self.0.iter().enumerate().map(|(index, page)| {
            page.build(ctx, theme, (index + 1 < length).then(|| next.clone()), length)
        }).collect()))))
    }
}

#[derive(Debug, Clone)]
pub struct FlowWrapper(NavigationFlow, bool);
impl FlowWrapper {
    pub fn new(flow: NavigationFlow) -> Self {FlowWrapper(flow, true)}

    pub fn refresh(&mut self, ctx: &mut Context) {
        let values = FormValues::from_flow(ctx, &mut self.0);
        if let Some(current) = &mut self.0.current {
            current.event(ctx, &LayoutTree::default(), Box::new(values));
        }
    }

    pub fn activate(&mut self, ctx: &mut Context, _: ()) {
        self.1 = false;
        self.refresh(ctx);
    }

    pub fn on_navigation_changed(&mut self, ctx: &mut Context, event: NavigationChanged) -> Vec<Box<dyn DynEvent>> {
        self.refresh(ctx);
        prism::events![event]
    }

    pub fn on_page_changed(&mut self, ctx: &mut Context, event: PageChanged) -> Vec<Box<dyn DynEvent>> {
        self.refresh(ctx);
        prism::events![event]
    }
}

impl crate::Controller for FlowWrapper {
    fn view(&self) -> &dyn prism::drawable::Drawable {&self.0}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {&mut self.0}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(SubmitRequest(id, _)) = event.downcast_ref::<SubmitRequest>() {
            return prism::events![SubmitRequest(*id, FormValues::from_flow(ctx, &mut self.0))];
        }
        if let Some(value) = event.downcast_ref::<NavigationChanged>() {return self.on_navigation_changed(ctx, *value);}
        if let Some(value) = event.downcast_ref::<PageChanged>() {return self.on_page_changed(ctx, *value);}
        vec![event]
    }
    fn navigation(&mut self) -> Option<&mut NavigationFlow> {Some(&mut self.0)}
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.1;
        waits.push(Box::pin(async move {
            let update = (async {if !*source {std::future::pending::<()>().await;}}).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<FlowWrapper>().unwrap().activate(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = &mut self.0;
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}
