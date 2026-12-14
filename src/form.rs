use prism::Context;
use prism::events::{ChildEvent, DynEvent, Event};
use ptsd::navigation::NavigationEvent;

use crate::design_system::{Content, Theme};
use crate::items::{Action, Display};
pub use crate::items::{FormItem, FormValidState, NumberVariant, State};
use crate::{Flow, Page};

mod runtime;
pub use runtime::{FormQuery, SubmitRequest};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormValues(Vec<Option<State>>);

impl Event for FormValues {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl FormValues {
    pub fn dispatch(flow: &mut ptsd::navigation::Flow, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(SubmitRequest(id, _)) = event.downcast_ref::<SubmitRequest>() {
            return prism::events![SubmitRequest(*id, FormValues::from_flow(ctx, flow))];
        }
        if event.is::<FormQuery>() {return prism::events![FormValues::from_flow(ctx, flow)];}
        vec![event]
    }


    pub fn new(values: impl IntoIterator<Item = (usize, State)>) -> Self {
        let mut items = Vec::new();
        for (index, state) in values {
            if items.len() <= index {items.resize(index + 1, None);}
            items[index] = Some(state);
        }
        FormValues(items)
    }
    pub fn from_content(ctx: &mut Context, content: &mut Content) -> Self {
        let query = FormQuery::default();
        prism::drawable::Drawable::event(
            content, ctx, &prism::drawable::LayoutTree::default(), Box::new(query.clone()),
        );
        query.values()
    }
    pub fn from_flow(ctx: &mut Context, flow: &mut ptsd::navigation::Flow) -> Self {
        let query = FormQuery::default();
        for page in flow.stored.iter_mut().take(flow.index).chain(flow.current.iter_mut()) {
            prism::drawable::Drawable::event(
                page.as_mut(), ctx, &prism::drawable::LayoutTree::default(), Box::new(query.clone()),
            );
        }
        query.values()
    }
    pub fn get(&self, index: usize) -> Option<&State> {self.0.get(index)?.as_ref()}
    pub fn update(&mut self, values: Self) {
        if self.0.len() < values.0.len() {self.0.resize(values.0.len(), None);}
        for (index, value) in values.0.into_iter().enumerate() {
            if value.is_some() {self.0[index] = value;}
        }
    }
}

#[derive(Debug, Clone)]
pub enum FormComplete {
    Replace(Box<Page>),
    Action(Action),
    Error(String),
    Reset(Box<dyn crate::design_system::Callback>),
    Continue,
    Stay,
}

impl FormComplete {
    pub fn then(self, next: Option<crate::NavFn>) -> Self {
        match self {
            FormComplete::Continue => next.map(|next| {
                    FormComplete::Action(Action::custom(move |ctx: &mut Context, theme: &Theme| {
                        (next.borrow_mut())(ctx, theme);
                    }))
                }).unwrap_or(FormComplete::Continue),
            other => other,
        }
    }

    pub fn run(&mut self, ctx: &mut Context, theme: &Theme) {
        match self {
            FormComplete::Reset(function) => {
                let theme = theme.clone();
                let function = function.clone();
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    (function.clone())(ctx, &theme.clone())
                }));
            }
            FormComplete::Replace(page) => {
                let flow = Flow::new(vec![page.as_ref().clone()]).build_as_flow(ctx, theme);
                ctx.emit(NavigationEvent::Restart(Some(flow)));
            }
            FormComplete::Action(action) => (action.get())(ctx, theme),
            FormComplete::Error(message) => {
                (Flow::new(vec![crate::Page::display(
                    "Unable to complete", vec![Display::instructions(message)], None,
                    crate::Bumper::Done, crate::Offset::Center,
                )]).build(ctx, theme))(ctx, theme);
            }
            FormComplete::Continue | FormComplete::Stay => {}
        }
    }
}
