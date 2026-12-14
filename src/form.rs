use prism::Context;
use prism::air::{Instance, Name};
use prism::events::{ChildEvent, Event};
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::collections::HashSet;

use crate::closure::FormSubmit;
use crate::design_system::{Content, Icons, Theme};
use crate::items::{Action, ActionItem, Display, Input, InputValidation, ListItem};
pub use crate::items::{FormAction, FormItem, FormValidState, NumberVariant, State};
use crate::messages::ChatRoom;
use crate::profile::Profile;
use crate::{ContactInvitations, Flow, Page, ProfileFeature};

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
    pub fn recipients(&self, index: usize) -> Vec<Name> {
        let Some(State::Selection(keys)) = self.get(index) else {return vec![];};
        let mut recipients = Vec::new();
        let mut seen = HashSet::new();
        for key in keys {
            let name = key.parse::<Name>().unwrap();
            if seen.insert(name) {recipients.push(name);}
        }
        recipients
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
pub enum Form {
    Flow {
        inputs: Vec<FormItem>,
        pages: Vec<Page>,
        on_submit: Option<Box<dyn FormSubmit>>,
    },
    Page {
        title: String,
        inputs: Vec<FormItem>,
        display: Vec<Display>,
        on_save: Box<dyn FormSubmit>,
    },
}

impl Form {
    pub fn flow(inputs: Vec<FormItem>, pages: Vec<Page>, on_submit: Option<Box<dyn FormSubmit>>) -> Self {
        Form::Flow {inputs, pages, on_submit}
    }

    pub fn page(title: &str, inputs: Vec<FormItem>, display: Vec<Display>, on_save: Box<dyn FormSubmit>) -> Self {
        Form::Page { title: title.to_string(), inputs, display, on_save }
    }

    pub fn new_message(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, features: Vec<ProfileFeature>) -> Form {
        let items = ctx.air.instances::<Profile>().list().into_values().filter_map(|profile| {
                let profile = profile.pending();
                Some((ListItem::recipient(ctx, theme, &profile)?, profile.name?))
            }).map(|(item, name)| (item, name.to_string())).collect();

        let selector_id = Uuid::new_v4();
        let input_id = Uuid::new_v4();
        let contact = ContactInvitations::field(invitations, input_id, vec![], true);
        let on_submit = Profile::submit_selection(
            selector_id, invitations, theme, vec![], input_id,
        );
        Form::Flow {
            inputs: vec![FormItem::new("New message", Input::selection(
                selector_id, "contacts", items, vec![], usize::MAX,
                vec![FormAction::Custom(ActionItem::new(
                    Action::flow(Flow::from_form(Form::Flow {
                        inputs: vec![contact], pages: vec![], on_submit: Some(on_submit),
                    })), "New contact", Icons::Add,
                ))], false, true), InputValidation::required())],
            pages: vec![],
            on_submit: Some(ChatRoom::submit_message(invitations.clone(), features)),
        }
    }

    pub fn select_contact(invitations: &ContactInvitations, theme: &Theme, selector_id: Uuid, excluded: Vec<Name>) -> Form {
        let input_id = Uuid::new_v4();
        let contact = ContactInvitations::field(invitations, input_id, excluded.clone(), true);
        let on_submit = Profile::submit_selection(selector_id, invitations, theme, excluded, input_id);
        Form::Flow {inputs: vec![contact], pages: vec![], on_submit: Some(on_submit)}
    }

    pub fn new_contact(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Form {
        let input_id = Uuid::new_v4();
        let contact = ContactInvitations::field(invitations, input_id, vec![], false);
        let on_submit = Profile::submit_contact(invitations.clone(), input_id, features);
        Form::Flow {inputs: vec![contact], pages: vec![], on_submit: Some(on_submit)}
    }

    pub fn add_members(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, room: Instance<ChatRoom>) -> Form {
        let members = room.pending().members.clone();
        let mut items: Vec<_> = ctx.air.instances::<Profile>().list().into_values()
            .filter_map(|profile| {
                let profile = profile.pending();
                let name = profile.name?;
                if members.contains(&name) {return None;}
                ListItem::recipient(ctx, theme, &profile).map(|row| (row, name))
            }).collect();
        items.sort_by_key(|(_, name)| *name);
        items.dedup_by_key(|(_, name)| *name);
        let selector_id = Uuid::new_v4();
        let input_id = Uuid::new_v4();
        let contact = ContactInvitations::field(invitations, input_id, members.clone(), true);
        let on_submit = Profile::submit_selection(
            selector_id, invitations, theme, members, input_id,
        );
        Form::Flow {
            inputs: vec![FormItem::new("Add members", Input::selection(
                selector_id, "contacts",
                items.into_iter().map(|(item, name)| (item, name.to_string())).collect(),
                vec![], usize::MAX, vec![FormAction::Custom(ActionItem::new(
                    Action::flow(Flow::from_form(Form::Flow {
                        inputs: vec![contact], pages: vec![], on_submit: Some(on_submit),
                    })), "New contact", Icons::Add,
                ))], false, true), InputValidation::required())],
            pages: vec![], on_submit: Some(ChatRoom::submit_members(room)),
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
