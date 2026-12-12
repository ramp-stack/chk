use futures::{FutureExt, future::{LocalBoxFuture, Shared}};
use prism::Context;
use prism::air::{Instance, Name};
use prism::drawable::text::Align;
use prism::events::{ChildEvent, DynEvent, Event};
use ptsd::layout::Offset;
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::fmt::{self, Debug};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use crate::closure::{FormSubmit, NavFn, ReviewItemGetter, SuccessGetter};
use crate::design_system::{
    AvatarContent, Content, Footer, Header, Icons, PageCallbacks, PageView, Selector,
    TextSize, TextStyle, Theme,
};
use crate::items::{Action, ActionItem, DeferredAction, Display, ListItem};
pub use crate::items::{FormAction, FormItem, FormValidState, NumberVariant, State};
use crate::messages::ChatRoom;
use crate::profiles::Profile;
use crate::{Bumper, ContactInvitations, Flow, Page, PageType};

mod runtime;
pub use runtime::{FormQuery, Submission, SubmitFinished, SubmitRequest};

#[derive(Debug, Clone)]
pub struct Success {
    pub title: String,
    pub getter: Box<dyn SuccessGetter>,
}

impl Success {
    pub fn new(title: &str, getter: impl SuccessGetter + 'static) -> Self {
        Success { title: title.to_string(), getter: Box::new(getter) }
    }

    pub fn page(title: &str, getter: Box<dyn SuccessGetter>, on_submit: Option<Box<dyn FormSubmit>>) -> PageType {
        let lifecycle = Box::new(move |
            _: &mut Context, theme: &Theme, _: Option<NavFn>, _: usize,
        | -> PageCallbacks {
            let event_theme = theme.clone();
            let mut getter = getter.clone();
            let mut on_submit = on_submit.clone();
            let mut values = None;
            let mut submission = Submission::default();
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                let Some(new) = event.downcast_ref::<FormValues>() else {
                    return submission.handle(ctx, page, event, &event_theme, None);
                };
                if values.as_ref() == Some(new) {return true;}
                values = Some(new.clone());
                if let Some(mut submit) = on_submit.take() {
                    let result = submit(ctx, new);
                    submission.start(page, result, ctx, &event_theme, None);
                }
                let (icon, description) = getter(new.clone());
                let items = vec![Display::icon(icon), Display::Text {
                    text: description, size: TextSize::H4,
                    style: TextStyle::Heading, align: Align::Center,
                }];
                let children = crate::Item::collection(ctx, &event_theme,
                    items.into_iter().map(crate::Item::Display).collect(), Offset::Center);
                page.content_mut().replace(ctx, children, false);
                true
            });
            (Some(on_event), None, None)
        });
        PageType::Content {
            header: Header::stack(title, None), items: vec![], bumper: Bumper::Done,
            offset: Offset::Center, lifecycle: Some(lifecycle),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Review {
    pub title: String,
    pub primary_label: Option<String>,
    pub getter: Box<dyn ReviewItemGetter>,
}

impl Review {
    pub fn new(title: &str, getter: impl ReviewItemGetter + 'static) -> Self {
        Review {title: title.into(), primary_label: None, getter: Box::new(getter)}
    }

    pub fn with_label(title: &str, primary_label: &str, getter: impl ReviewItemGetter + 'static) -> Self {
        Review {title: title.into(), primary_label: Some(primary_label.into()), getter: Box::new(getter)}
    }

    pub fn page(title: &str, primary_label: Option<&str>, getter: Box<dyn ReviewItemGetter>, on_submit: Box<dyn FormSubmit>) -> PageType {
        let request_id = Uuid::new_v4();
        let footer = Footer::stack(
            primary_label, Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(SubmitRequest(request_id))),
            None,
        );
        let lifecycle = Box::new(move |
            _: &mut Context, theme: &Theme, next: Option<NavFn>, _: usize,
        | -> PageCallbacks {
            let event_theme = theme.clone();
            let mut getter = getter.clone();
            let mut on_submit = on_submit.clone();
            let mut values = None;
            let mut submission = Submission::default();
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                if let Some(new) = event.downcast_ref::<FormValues>() {
                    if values.as_ref() == Some(new) {return true;}
                    values = Some(new.clone());
                    let children = crate::Item::collection(ctx, &event_theme,
                        getter(new).into_iter().map(crate::Item::Display).collect(), Offset::Start);
                    page.content_mut().replace(ctx, children, false);
                    if submission.pending() {page.disable_actions(true);}
                    return true;
                }
                if let Some(SubmitRequest(target)) = event.downcast_ref::<SubmitRequest>() {
                    if *target != request_id {return false;}
                    if submission.pending() {return true;}
                    let Some(values) = values.as_ref() else {return true;};
                    let result = on_submit(ctx, values);
                    submission.start(page, result, ctx, &event_theme, next.clone());
                    return true;
                }
                submission.handle(ctx, page, event, &event_theme, next.clone())
            });
            (Some(on_event), None, None)
        });
        PageType::Content {
            header: Header::stack(title, None), items: vec![], bumper: Bumper::Footer(footer),
            offset: Offset::Start, lifecycle: Some(lifecycle),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}

/// Values belong to the field handles used to construct the form.
#[derive(Debug, Clone, Default)]
pub struct FormValues(Vec<(Rc<FormItem>, State)>);

impl PartialEq for FormValues {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self.0.iter().all(|(field, value)| other.get(field) == Some(value))
    }
}

impl Event for FormValues {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl FormValues {
    pub fn new(values: impl IntoIterator<Item = (Rc<FormItem>, State)>) -> Self {
        let mut result = Vec::new();
        for (field, value) in values {
            assert!(!result.iter().any(|(existing, _)| *existing == field), "Duplicate form field");
            result.push((field, value));
        }
        FormValues(result)
    }
    pub fn from_content(ctx: &mut Context, content: &mut Content) -> Self {
        let query = FormQuery::default();
        prism::drawable::Drawable::event(
            content, ctx, &prism::drawable::LayoutTree::default(), Box::new(query.clone()),
        );
        query.values()
    }
    pub fn get(&self, field: &FormItem) -> Option<&State> {
        self.0.iter().find_map(|(stored, value)| (stored.as_ref() == field).then_some(value))
    }
    pub fn slider(&self, field: &FormItem) -> Option<f32> {
        match self.get(field)? {State::Slider(value) => Some(*value), _ => None}
    }
    pub fn text(&self, field: &FormItem) -> Option<&str> {
        match self.get(field)? {State::Text(value) => Some(value), _ => None}
    }
    pub fn number(&self, field: &FormItem) -> Option<&str> {
        match self.get(field)? {State::Number(value) => Some(value), _ => None}
    }
    pub fn avatar(&self, field: &FormItem) -> Option<&AvatarContent> {
        match self.get(field)? {State::Avatar(value) => Some(value), _ => None}
    }
    pub fn selection(&self, field: &FormItem) -> Option<&[String]> {
        match self.get(field)? {State::Selection(value) => Some(value), _ => None}
    }
    pub fn enumerator(&self, field: &FormItem) -> Option<usize> {
        match self.get(field)? {State::Enumerator(value) => Some(*value), _ => None}
    }
    pub fn scan_code(&self, field: &FormItem) -> Option<&Option<String>> {
        match self.get(field)? {State::ScanCode(value) => Some(value), _ => None}
    }
    pub fn update(&mut self, values: Self) {
        for (field, value) in values.0 {
            if let Some((_, stored)) = self.0.iter_mut().find(|(stored, _)| *stored == field) {
                *stored = value;
            } else {self.0.push((field, value));}
        }
    }
    pub fn extend(&mut self, other: Self) {
        for (field, value) in other.0 {
            assert!(self.get(&field).is_none(), "Duplicate form field");
            self.0.push((field, value));
        }
    }
}

#[derive(Debug, Clone)]
pub enum Form {
    Flow {
        inputs: Vec<FormItem>,
        review: Option<Review>,
        success: Option<Success>,
        on_submit: Box<dyn FormSubmit>,
    },
    Page {
        title: String,
        inputs: Vec<FormItem>,
        display: Vec<Display>,
        on_save: Box<dyn FormSubmit>,
    },
}

impl Form {
    pub fn flow(inputs: Vec<FormItem>, review: Option<Review>, success: Option<Success>, on_submit: Box<dyn FormSubmit>) -> Self {
        Form::Flow { inputs, review, success, on_submit }
    }

    pub fn page(title: &str, inputs: Vec<FormItem>, display: Vec<Display>, on_save: Box<dyn FormSubmit>) -> Self {
        Form::Page { title: title.to_string(), inputs, display, on_save }
    }

    pub fn new_message(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme) -> Form {
        let items = ctx.air.instances::<Profile>().list().into_values().filter_map(|profile| {
                let profile = profile.pending();
                let row = ListItem::recipient(ctx, theme, &profile)?;
                Some((row, profile.name?))
            }).map(|(item, name)| (item, name.to_string())).collect();

        let selector_id = Uuid::new_v4();
        let contact = FormItem::contact(invitations, vec![], true);
        let add_contact = Form::Flow {
            inputs: vec![contact.clone()], review: None, success: None,
            on_submit: Selector::contact_submit(selector_id, invitations, theme, vec![], &contact),
        };
        let actions = vec![FormAction::Custom(ActionItem::new(
            Action::flow(Flow::from_form(add_contact)), "New contact", Icons::Add,
        ))];
        let selector = Selector::new(
            selector_id, "contacts", items, usize::MAX, actions, false, true,
        );
        let recipients = FormItem::selection("New message", selector);
        let on_submit = ChatRoom::submit_message(invitations.clone(), recipients.clone());
        Form::Flow {inputs: vec![recipients], review: None, success: None, on_submit}
    }

    pub fn select_contact(invitations: &ContactInvitations, theme: &Theme, selector_id: Uuid, excluded: Vec<Name>) -> Form {
        let contact = FormItem::contact(invitations, excluded.clone(), true);
        let on_submit = Selector::contact_submit(selector_id, invitations, theme, excluded, &contact);
        Form::Flow {inputs: vec![contact], review: None, success: None, on_submit}
    }

    pub fn new_contact(invitations: &ContactInvitations) -> Form {
        let contact = FormItem::contact(invitations, vec![], false);
        let on_submit = Profile::submit_contact(invitations.clone(), contact.clone());
        Form::Flow {inputs: vec![contact], review: None, success: None, on_submit}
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
        let items = items.into_iter().map(|(item, name)| (item, name.to_string())).collect();
        let selector_id = Uuid::new_v4();
        let contact = FormItem::contact(invitations, members.clone(), true);
        let new_contact = Form::Flow {
            inputs: vec![contact.clone()], review: None, success: None,
            on_submit: Selector::contact_submit(selector_id, invitations, theme, members, &contact),
        };
        let actions = vec![FormAction::Custom(ActionItem::new(
            Action::flow(Flow::from_form(new_contact)), "New contact", Icons::Add,
        ))];
        let selector = Selector::new(
            selector_id, "contacts", items, usize::MAX, actions, false, true,
        );
        let members = FormItem::selection("Add members", selector);
        let on_submit = ChatRoom::submit_members(room, members.clone());
        Form::Flow {inputs: vec![members], review: None, success: None, on_submit}
    }
}

/// Cloneable completion future; CHK polls it on the UI thread.
#[derive(Clone)]
pub struct PendingSubmit {
    future: Shared<LocalBoxFuture<'static, FormComplete>>,
    result: Option<Box<FormComplete>>,
}
impl PendingSubmit {
    pub fn new(future: impl Future<Output = FormComplete> + 'static) -> PendingSubmit {
        PendingSubmit {future: future.boxed_local().shared(), result: None}
    }
}
impl fmt::Debug for PendingSubmit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {f.write_str("PendingSubmit")}
}

impl Future for PendingSubmit {
    type Output = FormComplete;
    fn poll(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<FormComplete> {
        let pending = self.get_mut();
        if let Some(result) = &pending.result {return std::task::Poll::Ready((**result).clone());}
        Pin::new(&mut pending.future).poll(cx).map(|result| {
            pending.result = Some(Box::new(result.clone()));
            result
        })
    }
}

#[derive(Debug, Clone)]
pub enum FormComplete {
    Replace(Page),
    Action(Action),
    Error(String),
    Pending(PendingSubmit),
    Reset(Box<dyn crate::design_system::Callback>),
    Continue,
    Stay,
}

impl FormComplete {
    pub fn pending(future: impl Future<Output = FormComplete> + 'static) -> Self {
        FormComplete::Pending(PendingSubmit::new(future))
    }

    pub async fn resolved(mut self) -> Self {
        while let FormComplete::Pending(pending) = self {self = pending.await;}
        self
    }

    pub fn then(self, next: Option<crate::NavFn>) -> Self {
        match self {
            FormComplete::Continue => next.map(|next| {
                    FormComplete::Action(Action::custom(move |ctx: &mut Context, theme: &Theme| {
                        (next.borrow_mut())(ctx, theme);
                    }))
                }).unwrap_or(FormComplete::Continue),
            FormComplete::Pending(pending) => {
                FormComplete::Pending(PendingSubmit::new(async move {
                    pending.await.resolved().await.then(next)
                }))
            }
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
                let flow = Flow::new(vec![page.clone()]).build_as_flow(ctx, theme);
                ctx.emit(NavigationEvent::restart(flow));
            }
            FormComplete::Action(action) => (action.get())(ctx, theme),
            FormComplete::Error(message) => {
                let page = crate::PageType::display(
                    "Unable to complete", vec![Display::instructions(message)], None,
                    crate::Bumper::Done, crate::Offset::Center,
                );
                (Flow::new(vec![Page::Static(Box::new(page))]).build(ctx, theme))(ctx, theme);
            }
            FormComplete::Pending(pending) => {
                let pending = pending.clone();
                let theme = theme.clone();
                ctx.emit(DeferredAction::new(async move {
                    let result = pending.await.resolved().await;
                    Box::new(move |ctx: &mut Context| result.clone().run(ctx, &theme))
                        as Box<dyn ptsd::utils::Callback>
                }));
            }
            FormComplete::Continue | FormComplete::Stay => {}
        }
    }
}
