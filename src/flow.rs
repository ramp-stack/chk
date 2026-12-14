use prism::air::{Instance, Name};
use uuid::Uuid;
use ptsd::navigation::{
    Flow as NavigationFlow, FlowContainer, NavigationEvent,
};

use std::{cell::RefCell, fmt::Debug, path::Path, rc::Rc};

use crate::design_system::{Callback, Context, Theme};
use crate::form::FormValues;
use crate::page::Page;
use crate::messages::ChatRoom;
use crate::profile::Profile;
use crate::closure::NavFn;
use crate::{
    Action, ActionItem, AvatarContent, AvatarEvent, Bumper, ContactInvitations, Display, FormItem,
    Icons, Input, InputValidation, ListItem, Offset, ProfileFeature,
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

    pub fn form(inputs: Vec<crate::FormItem>, pages: Vec<Page>, mut on_submit: Option<Box<dyn crate::FormSubmit>>) -> Self {
        let mut fields = inputs.into_iter().enumerate().rev().map(|(index, input)| {
            Page::Form {items: vec![input], first: index, on_submit: on_submit.take()}
        }).collect::<Vec<_>>();
        fields.reverse();
        fields.extend(pages);
        Flow(fields)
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
        let flow = NavigationFlow::new(self.0.iter().enumerate().map(|(index, page)| {
            page.build(ctx, theme, false, (index + 1 < length).then(|| next.clone()), length)
        }).collect(), Some(FormValues::dispatch));
        Box::new(ptsd::display::Bin::controlled(flow))
    }
}

impl Flow {
    pub fn new_message(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, features: Vec<ProfileFeature>) -> Flow {
        let items = ctx.air.instances::<Profile>().list().into_values().filter_map(|profile| {
                let profile = profile.pending();
                Some((ListItem::recipient(ctx, theme, &profile)?, profile.name?))
            }).map(|(item, name)| (item, name.to_string())).collect();

        let selector_id = Uuid::new_v4();
        let input_id = Uuid::new_v4();
        let contact = FormItem::contact(invitations, input_id, vec![], true);
        let on_submit = Profile::submit_selection(
            selector_id, invitations, theme, vec![], input_id,
        );
        Flow(vec![Page::Form {
            items: vec![FormItem::new("New message", Input::selection(
                selector_id, "contacts", items, vec![], usize::MAX,
                vec![ActionItem::new(
                    Action::flow(Flow(vec![Page::Form {
                        items: vec![contact], first: 0, on_submit: Some(on_submit),
                    }])), "New contact", Icons::Add,
                )], false, true), InputValidation::required())],
            first: 0, on_submit: Some(ChatRoom::submit_message(invitations.clone(), features)),
        }])
    }

    pub fn select_contact(invitations: &ContactInvitations, theme: &Theme, selector_id: Uuid, excluded: Vec<Name>) -> Flow {
        let input_id = Uuid::new_v4();
        let contact = FormItem::contact(invitations, input_id, excluded.clone(), true);
        let on_submit = Profile::submit_selection(selector_id, invitations, theme, excluded, input_id);
        Flow(vec![Page::Form {items: vec![contact], first: 0, on_submit: Some(on_submit)}])
    }

    pub fn new_contact(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Flow {
        let input_id = Uuid::new_v4();
        let contact = FormItem::contact(invitations, input_id, vec![], false);
        let on_submit = Profile::submit_contact(invitations.clone(), input_id, features);
        Flow(vec![Page::Form {items: vec![contact], first: 0, on_submit: Some(on_submit)}])
    }

    pub fn add_members(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, room: Instance<ChatRoom>) -> Flow {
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
        let contact = FormItem::contact(invitations, input_id, members.clone(), true);
        let on_submit = Profile::submit_selection(
            selector_id, invitations, theme, members, input_id,
        );
        Flow(vec![Page::Form {
            items: vec![FormItem::new("Add members", Input::selection(
                selector_id, "contacts",
                items.into_iter().map(|(item, name)| (item, name.to_string())).collect(),
                vec![], usize::MAX, vec![ActionItem::new(
                    Action::flow(Flow(vec![Page::Form {
                        items: vec![contact], first: 0, on_submit: Some(on_submit),
                    }])), "New contact", Icons::Add,
                )], false, true), InputValidation::required())],
            first: 0, on_submit: Some(ChatRoom::submit_members(room)),
        }])
    }
}

impl Flow {
    pub fn avatar_picker(theme: &Theme, id: Uuid) -> Flow {
        let mut images: Vec<_> = theme.image_names().into_iter()
            .filter(|name| name.starts_with("avatars/")).collect();
        images.sort_unstable();
        let items = images.iter().map(|asset| {
            let content = AvatarContent::image(theme.image(asset).unwrap());
            let label = Path::new(asset).file_name().unwrap().to_str().unwrap()
                .split(|c: char| matches!(c, '-' | '_' | '.') || c.is_whitespace())
                .filter(|word| !word.is_empty()).map(|word| {
                    let mut characters = word.chars();
                    characters.next().unwrap().to_uppercase().chain(characters).collect::<String>()
                }).collect::<Vec<_>>().join(" ");
            let selected = content.clone();
            let action = Action::custom(move |ctx: &mut Context, _: &Theme| {
                let selected = selected.clone();
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    ctx.emit(AvatarEvent::Set(id, selected.clone()));
                }));
            });
            ListItem::avatar(content, &label, "", None, Some(action), false, None)
        }).collect();
        Flow(vec![Page::display(
            "Profile photo", vec![Display::list(None, items, None)], None,
            Bumper::custom("Upload photo", Action::custom(move |ctx: &mut Context, _: &Theme| {
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    ctx.emit(AvatarEvent::Upload(id));
                }));
            })), Offset::Start,
        )])
    }
}
