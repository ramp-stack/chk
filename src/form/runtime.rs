use futures::{stream::FuturesUnordered, StreamExt};
use prism::Context;
use prism::drawable::{Drawable, LayoutTree, text::Align};
use prism::events::{ChildEvent, DynEvent, Event};
use ptsd::content::{ContentBuilder, ContentChildren, ContentEntry};
use ptsd::layout::{Column, Offset, Padding, Size};
use ptsd::navigation::NavigationEvent;
use ptsd::utils::ValidationFn;
use ptsd::Validate;
use uuid::Uuid;

use std::{
    cell::RefCell, future::Future, ops::Range, pin::Pin, rc::Rc,
};

use crate::closure::{FormSubmit, NavFn};
use crate::design_system::{
    Callback, Content, Footer, FormEvent, Header, PageView, TextSize, TextStyle, Theme,
};
use crate::form::{Form, FormComplete, FormValues};
use crate::items::{FormItem, Input};
use crate::{PageType, StackPage};

#[derive(Debug, Clone)]
pub struct SubmitRequest(pub Uuid);
impl Event for SubmitRequest {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

#[derive(Debug, Clone)]
pub struct SubmitFinished(pub Uuid, pub FormComplete);
impl Event for SubmitFinished {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

#[derive(Debug, Clone, Default)]
pub struct Submission {
    pending: Option<Uuid>,
    valid: bool,
}
impl Submission {
    pub fn pending(&self) -> bool {self.pending.is_some()}
    pub fn finish(&mut self, page: &mut PageView) {
        self.pending = None;
        page.disable_actions(!self.valid);
    }

    pub fn complete(&mut self, page: &mut PageView, event: &dyn DynEvent) -> Option<FormComplete> {
        let SubmitFinished(target, result) = event.downcast_ref::<SubmitFinished>()?;
        if *target != page.content().id() {return None;}
        self.finish(page);
        Some(result.clone())
    }

    pub fn handle(&mut self, ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent, theme: &Theme, next: Option<NavFn>) -> bool {
        let id = page.content().id();
        if self.check_navigation(id, event) {return true;}
        if let Some(result) = self.complete(page, event) {
            result.then(next).run(ctx, theme);
            ctx.emit(FormEvent::Refresh(id));
            return true;
        }
        if let Some(FormEvent::Validated {id: target, valid}) = event.downcast_ref::<FormEvent>()
            && *target == id {
            self.valid = *valid;
            if self.pending() {page.disable_actions(true); return true;}
        }
        false
    }

    pub fn start(&mut self, page: &mut PageView, result: FormComplete, ctx: &mut Context, theme: &Theme, next: Option<crate::NavFn>) {
        match result {
            FormComplete::Pending(pending) => {
                page.disable_actions(true);
                self.pending = Some(page.spawn(async move {pending.await.resolved().await},
                    |ctx, page, result| {
                        page.handle_event(ctx, &SubmitFinished(page.content().id(), result));
                    }));
            }
            result => result.then(next).run(ctx, theme),
        }
    }

    pub fn check_navigation(&self, id: Uuid, event: &dyn DynEvent) -> bool {
        if let Some(check) = event.downcast_ref::<FormQuery>() {
            if self.pending() {check.unsaved(id, true);}
            return true;
        }
        self.pending() && event.downcast_ref::<NavigationEvent>()
            .is_some_and(|event| !matches!(event, NavigationEvent::Error(_)))
    }
}

/// Collects form state through events, independently of page wrappers and presentation.
#[derive(Debug, Clone, Default)]
pub struct FormQuery {
    values: Rc<RefCell<FormValues>>,
    edits: Rc<RefCell<Option<(Uuid, bool)>>>,
}
impl FormQuery {
    pub fn has_edits(ctx: &mut Context, page: &mut dyn Drawable) -> bool {
        let check = FormQuery::default();
        page.event(ctx, &LayoutTree::default(), Box::new(check.clone()));
        check.edits().is_some()
    }

    pub fn values(&self) -> FormValues {self.values.borrow().clone()}
    pub fn edits(&self) -> Option<(Uuid, bool)> {*self.edits.borrow()}
    pub fn collect(&self, values: FormValues) {self.values.borrow_mut().update(values);}
    pub fn unsaved(&self, id: Uuid, saving: bool) {*self.edits.borrow_mut() = Some((id, saving));}
}
impl Event for FormQuery {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

impl Form {
    pub fn build_form(
        ctx: &mut Context, theme: &Theme, title: &str, content: Content,
        next: Option<NavFn>, mut on_submit: Option<Box<dyn FormSubmit>>,
    ) -> StackPage {
        let id = content.id();
        let footer = Footer::stack(
            None, Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(SubmitRequest(id))), None,
        );
        let event_theme = theme.clone();
        let mut values = None;
        let mut submission = Submission::default();
        let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if let Some(new) = event.downcast_ref::<FormValues>() {
                values = Some(new.clone());
                return true;
            }
            if let Some(SubmitRequest(target)) = event.downcast_ref::<SubmitRequest>() {
                if *target != id {return false;}
                if submission.pending() {return true;}
                let mut values = values.clone().unwrap_or_default();
                values.update(FormValues::from_content(ctx, page.content_mut()));
                let result = on_submit.as_mut().map(|submit| submit(ctx, &values))
                    .unwrap_or(FormComplete::Continue);
                submission.start(page, result, ctx, &event_theme, next.clone());
                return true;
            }
            submission.handle(ctx, page, event, &event_theme, next.clone())
        });
        let page = theme.page(
            ctx, Header::stack(title, None), content, Some(footer),
            true, None, Some(on_event), None, None, false,
        );
        StackPage::new(page)
    }

    pub fn children(
        ctx: &mut Context, theme: &Theme, items: Vec<FormItem>, display: Vec<crate::Display>,
        first: usize, values: Option<&FormValues>,
    ) -> (ContentChildren, Box<dyn ValidationFn>) {
        let mut children = Vec::new();
        let mut validators = Vec::new();
        let mut page_ranges = Vec::new();
        let focused = items.iter().position(|item| matches!(&item.input, Input::Number {..}));
        for (index, mut item) in items.into_iter().enumerate() {
            if let Some(state) = values.and_then(|values| values.get(first + index)) {
                item.input.restore(state);
            }
            let page_start = children.len();
            if !item.title.trim().is_empty() && matches!(&item.input,
                Input::Enumerator {..} | Input::Number {..} | Input::Text {show_label: false, ..}
                    | Input::QRCodeScanner {..} | Input::Slider {label: None, ..}) {
                children.push(theme.text_view(&item.title, TextSize::Md, TextStyle::Heading, Align::Left));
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
        entries.extend(display.into_iter().map(|display| {
            let weight = display.weight();
            let theme = theme.clone();
            let build: Box<dyn ContentBuilder> = Box::new(move |ctx: &mut Context, range: Range<usize>| {
                display.build_range(ctx, &theme, range)
            });
            (weight, vec![], Some(build))
        }));
        let children = ContentChildren::deferred(
            ctx, Offset::Start, entries,
            Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None),
        );
        (children, Box::new(FormValidation(validators)))
    }

    pub fn build_edit(page: &PageType, ctx: &mut Context, theme: &Theme, is_root: bool) -> StackPage {
        let PageType::Edit {title, header, header_badge, items, display, mut on_save} = page.clone() else {
            panic!("Expected an edit page");
        };
        let focused = items.iter().position(|item| matches!(&item.input, Input::Number {..}));
        let (children, validation) =
            Form::children(ctx, theme, items.clone(), display.clone(), 0, None);
        let mut content = Content::with_children(Offset::Start, children, validation, focused);
        let id = content.id();
        let on_primary: Box<dyn Callback> =
            Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(SubmitRequest(id)));
        let action = header.map(|(icon, action)| (icon, action.get()));
        let (header, footer) = if is_root {
            (Header::Home {title, action, badge: header_badge},
             Footer::home(Some(("Save".into(), on_primary)), None))
        } else {
            (Header::Stack {title, action, badge: header_badge},
             Footer::stack(Some("Save"), on_primary, None))
        };
        let event_theme = theme.clone();
        let mut values: Option<FormValues> = None;
        let mut saved_values = FormValues::from_content(ctx, &mut content);
        let mut submission = Submission::default();
        let mut submitted = None;
        let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if let Some(check) = event.downcast_ref::<FormQuery>() {
                if submission.pending() || FormValues::from_content(ctx, page.content_mut()) != saved_values {
                    check.unsaved(id, submission.pending());
                }
                return true;
            }
            if let Some(new) = event.downcast_ref::<FormValues>() {
                values = Some(new.clone());
                let current = FormValues::from_content(ctx, page.content_mut());
                page.disable_actions(!submission.valid || current == saved_values || submission.pending());
                return true;
            }
            if let Some(form) = event.downcast_ref::<FormEvent>() {
                match form {
                    FormEvent::Changed(target) if *target == id => {
                        if is_root {values = Some(FormValues::from_content(ctx, page.content_mut()));}
                        let current = FormValues::from_content(ctx, page.content_mut());
                        page.disable_actions(!submission.valid || current == saved_values || submission.pending());
                    }
                    FormEvent::Validated {id: target, valid: current} if *target == id => {
                        submission.valid = *current;
                        let current = FormValues::from_content(ctx, page.content_mut());
                        page.disable_actions(!submission.valid || current == saved_values || submission.pending());
                        return true;
                    }
                    _ => {}
                }
            }
            if let Some(navigation) = event.downcast_ref::<NavigationEvent>() {
                if matches!(navigation, NavigationEvent::Error(_)) {return false;}
                if submission.pending() {return true;}
                if !matches!(navigation, NavigationEvent::Push(..)) && FormValues::from_content(ctx, page.content_mut()) != saved_values {
                    let (children, _) = Form::children(
                        ctx, &event_theme, items.clone(), display.clone(), 0, Some(&saved_values),
                    );
                    page.content_mut().replace(ctx, children, false);
                    if let Some(focused) = focused {page.content_mut().reveal_child(focused);}
                    values = Some(FormValues::from_content(ctx, page.content_mut()));
                    page.disable_actions(true);
                    ctx.emit(FormEvent::Refresh(id));
                }
                return false;
            }
            let finished = if let Some(SubmitRequest(target)) = event.downcast_ref() {
                if *target != id {return false;}
                if submission.pending() {return true;}
                if !submission.valid {
                    FormComplete::Error("Please correct the highlighted fields before saving.".into())
                        .run(ctx, &event_theme);
                    return true;
                }
                let saved = FormValues::from_content(ctx, page.content_mut());
                if saved == saved_values {return true;}
                page.disable_actions(true);
                let mut current = values.clone().unwrap_or_default();
                current.update(saved.clone());
                let result = on_save(ctx, &current);
                if matches!(&result, FormComplete::Pending(_)) {
                    submitted = Some(saved);
                    submission.start(page, result, ctx, &event_theme, None);
                    return true;
                }
                Some((saved, result))
            } else {
                submission.complete(page, event).map(|result| {
                    (submitted.take().unwrap(), result)
                })
            };
            if let Some((saved, mut result)) = finished {
                if !matches!(result, FormComplete::Error(_)) {
                    saved_values = saved;
                }
                let current = FormValues::from_content(ctx, page.content_mut());
                page.disable_actions(!submission.valid || current == saved_values);
                result.run(ctx, &event_theme);
                ctx.emit(FormEvent::Refresh(id));
                return true;
            }
            false
        });
        let page = theme.page(
            ctx, header, content, Some(footer), true, None, Some(on_event), None, None, false,
        );
        StackPage::new(page)
    }
}

#[derive(Clone)]
struct FormValidation(Vec<(Range<usize>, Box<dyn ValidationFn>)>);
impl Validate<Vec<&mut Box<dyn Drawable>>, bool> for FormValidation {
    fn validate(&mut self, ctx: &mut Context, mut children: Vec<&mut Box<dyn Drawable>>) -> bool {
        let mut valid = true;
        for (range, validation) in &mut self.0 {
            let inputs = children[range.clone()].iter_mut().map(|child| &mut **child).collect();
            valid &= validation.validate(ctx, inputs);
        }
        valid
    }
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {
        Box::pin(async move {
            let mut waits = self.0.iter_mut().map(|(_, validation)| validation.change())
                .collect::<FuturesUnordered<_>>();
            while let Some(changed) = waits.next().await {
                if changed.is_some() {return changed;}
            }
            None
        })
    }
}

