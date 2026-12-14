use prism::Context;
use prism::drawable::Drawable;
use prism::events::{ChangeHandler, ChildEvent, DynEvent, Event};
use ptsd::content::{ContentChildren, ContentEntry};
use ptsd::layout::{Column, Offset, Padding, Size};
use ptsd::utils::ValidationFn;
use ptsd::Validate;
use uuid::Uuid;

use std::{
    cell::RefCell, future::Future, ops::Range, pin::Pin, rc::Rc,
};

use crate::closure::{FormSubmit, NavFn};
use crate::design_system::{
    Callback, Content, Bumper, FormEvent, Header, HeaderIcon, PageView, TextPurpose, Theme,
};
use crate::form::{Form, FormComplete, FormValues};
use crate::items::{FormItem, Input};
use crate::Display;

#[derive(Debug, Clone)]
pub struct SubmitRequest(pub Uuid, pub FormValues);
impl Event for SubmitRequest {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}
#[derive(Debug, Clone, Default)]
pub struct FormQuery {
    values: Rc<RefCell<FormValues>>,
}
impl FormQuery {
    pub fn values(&self) -> FormValues {self.values.borrow().clone()}
    pub fn collect(&self, values: FormValues) {self.values.borrow_mut().update(values);}
}
impl Event for FormQuery {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl Form {
    pub fn build_form(
        ctx: &mut Context, theme: &Theme, is_root: bool, items: Vec<FormItem>, first: usize,
        next: Option<NavFn>, mut on_submit: Option<Box<dyn FormSubmit>>,
    ) -> PageView {
        let title = items.first().unwrap().title.clone();
        let content = if let [field] = items.as_slice() {
            Content::new(Offset::Start,
                field.input.build(theme, ctx.window.is_mobile, true, Some(first)),
                field.validation.clone())
        } else {
            let (children, validation) =
                Form::children(ctx, theme, items.clone(), vec![], first);
            Content::with_children(Offset::Start, children, validation,
                items.iter().position(|item| matches!(&item.input, Input::Number {..})))
        };
        let id = content.id();
        let event_theme = theme.clone();
        let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if let Some(SubmitRequest(target, values)) = event.downcast_ref::<SubmitRequest>() {
                if *target != id {return false;}
                let mut values = values.clone();
                values.update(FormValues::from_content(ctx, page.content_mut()));
                on_submit.as_mut().map(|submit| submit(ctx, &values))
                    .unwrap_or(FormComplete::Continue).then(next.clone()).run(ctx, &event_theme);
                return true;
            }
            false
        });
        let on_primary: Box<dyn Callback> =
            Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(SubmitRequest(id, FormValues::default())));
        let (header, footer) = if is_root {
            (Header::Home {title, icon: None},
             Bumper::home(Some(("Submit".into(), on_primary)), None))
        } else {
            (Header::Stack {title, icon: None}, Bumper::stack(None, on_primary, None))
        };
        theme.page(
            ctx, header, content, Some(footer), true, None, Some(on_event), None, None, false,
        )
    }

    pub fn children(
        ctx: &mut Context, theme: &Theme, items: Vec<FormItem>, display: Vec<crate::Display>,
        first: usize,
    ) -> (ContentChildren, Box<dyn ValidationFn>) {
        let mut children = Vec::new();
        let mut validators = Vec::new();
        let mut page_ranges = Vec::new();
        let focused = items.iter().position(|item| matches!(&item.input, Input::Number {..}));
        for (index, item) in items.into_iter().enumerate() {
            let page_start = children.len();
            if !item.title.trim().is_empty() && matches!(&item.input,
                Input::Enumerator {..} | Input::Number {..} | Input::Text {show_label: false, ..}
                    | Input::QRCodeScanner {..} | Input::Slider {label: None, ..}) {
                children.push(theme.text_view(&item.title, TextPurpose::FieldLabel));
            }
            let start = children.len();
            children.extend(item.input.build(
                theme, ctx.window.is_mobile, focused == Some(index), Some(first + index),
            ));
            validators.push((start..children.len(), item.validation));
            page_ranges.push(page_start..children.len());
        }
        let mut children = children.into_iter();
        let mut entries: Vec<ContentEntry> = page_ranges.into_iter().map(|range| {
            (1, children.by_ref().take(range.len()).collect(), None)
        }).collect();
        entries.extend(display.into_iter().map(|display| -> ContentEntry {
            let theme = theme.clone();
            (display.weight(), vec![], Some(Box::new(move |ctx: &mut Context, range: Range<usize>| {
                display.build_range(ctx, &theme, range)
            })))
        }));
        (ContentChildren::deferred(
            ctx, Offset::Start, entries,
            Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None),
        ), Box::new(FormValidation(validators)))
    }

    #[allow(clippy::too_many_arguments, reason = "Page setup is supplied directly at construction.")]
    pub fn build_edit(
        ctx: &mut Context, theme: &Theme, is_root: bool, title: String, header: Option<HeaderIcon>,
        items: Vec<FormItem>, display: Vec<Display>, mut on_save: Box<dyn FormSubmit>,
    ) -> PageView {
        let focused = items.iter().position(|item| matches!(&item.input, Input::Number {..}));
        let (children, validation) =
            Form::children(ctx, theme, items, display, 0);
        let content = Content::with_children(Offset::Start, children, validation, focused);
        let id = content.id();
        let on_primary: Box<dyn Callback> =
            Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(SubmitRequest(id, FormValues::default())));
        let (header, footer) = if is_root {
            (Header::Home {title, icon: header},
             Bumper::home(Some(("Save".into(), on_primary)), None))
        } else {
            (Header::Stack {title, icon: header},
             Bumper::stack(Some("Save"), on_primary, None))
        };
        let event_theme = theme.clone();
        let mut valid = false;
        let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if let Some(FormEvent::Validated {id: target, valid: current}) = event.downcast_ref()
                && *target == id {
                valid = *current;
                page.disable_actions(!valid);
                return false;
            }
            if let Some(SubmitRequest(target, _)) = event.downcast_ref() {
                if *target != id {return false;}
                if !valid {return true;}
                let values = FormValues::from_content(ctx, page.content_mut());
                on_save(ctx, &values).run(ctx, &event_theme);
                ctx.emit(FormEvent::Refresh(id));
                return true;
            }
            false
        });
        theme.page(
            ctx, header, content, Some(footer), true, None, Some(on_event), None, None, false,
        )
    }
}

#[derive(Clone)]
struct FormValidation(Vec<(Range<usize>, Box<dyn ValidationFn>)>);
impl Validate<Vec<&mut Box<dyn Drawable>>, bool> for FormValidation {
    fn validate(&mut self, ctx: &mut Context, mut children: Vec<&mut Box<dyn Drawable>>) -> bool {
        let mut valid = true;
        for (range, validation) in &mut self.0 {
            valid &= validation.validate(ctx, children[range.clone()].iter_mut().map(|child| &mut **child).collect());
        }
        valid
    }
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {
        Box::pin(async move {
            let mut waits = self.0.iter_mut().map(|(_, validation)| validation.change())
                .collect::<Vec<_>>();
            while let Some(changed) = ChangeHandler::wait(&mut waits).await {
                if changed.is_some() {return changed;}
            }
            None
        })
    }
}

