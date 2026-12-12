use prism::air::{Instance, Name};
use prism::drawable::Drawable;
use prism::Context;
use ptsd::layout::Offset;
use ptsd::navigation::{AppPage, NavigationEvent};

use crate::closure::{FormSubmit, NavFn};
use crate::design_system::{
    AvatarIconStyle, Callback, Content, Footer, Header, Icons, PageLifecycle,
    Value, QrCodeFound, Theme,
};
use crate::form::{Form, FormItem};
use crate::items::{Action, Display, Input, Item};
use crate::messages::{ChatRoom, Photo, Video};
use crate::profiles::Profile;
use crate::{
    ActionItem, AvatarPurpose, ContactInvitations, Flow, FormValidState, ProfileFeature,
    Page, PhotoCaptured, StackPage,
};

#[derive(Debug, Clone)]
pub enum Bumper {
    Default,
    Custom { label: String, action: Action, secondary: Option<(String, Action)> },
    Footer(Footer),
    Done, None,
}

impl Bumper {
    pub fn footer(&self, is_root: bool, next: Option<NavFn>, flow_len: usize) -> Option<Footer> {
        match self.clone() {
            Bumper::Custom { label, action, secondary } => {
                let on_click = match next {
                    Some(next) => Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (action.clone().get())(ctx, theme);
                        (next.borrow_mut())(ctx, theme);
                    }) as Box<dyn Callback>,
                    None => Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (action.clone().get())(ctx, theme)
                    }) as Box<dyn Callback>,
                };
                let secondary = secondary.map(|(label, action)| {
                    (
                        ActionItem::format_label(&label),
                        Box::new(move |ctx: &mut Context, theme: &Theme| {
                            (action.clone().get())(ctx, theme);
                            if !is_root {ctx.emit(NavigationEvent::Pop);}
                        }) as Box<dyn Callback>,
                    )
                });
                Some(Footer::stack(Some(&ActionItem::format_label(&label)), on_click, secondary))
            }
            Bumper::Default => match next {
                Some(next) => Some(Footer::stack(None,
                    Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (next.borrow_mut())(ctx, theme);
                    }), None)),
                None => {
                    Some(Footer::stack_end(Some(flow_len)))
                }
            },
            Bumper::Done => {
                Some(Footer::stack_end(Some(flow_len)))
            }
            Bumper::None => None,
            Bumper::Footer(footer) => Some(footer),
        }
    }

    pub fn custom(label: &str, action: Action) -> Self {
        Bumper::Custom { label: label.to_string(), action, secondary: None }
    }

    pub fn double(l1: &str, a1: Action, l2: &str, a2: Action) -> Self {
        Bumper::Custom { label: l1.to_string(), action: a1, secondary: Some((l2.to_string(), a2)) }
    }
}

#[derive(Clone, Debug)]
pub enum PageType {
    Edit {
        title: String,
        header: Option<(Icons, Action)>,
        header_badge: Value<bool>,
        items: Vec<FormItem>,
        display: Vec<Display>,
        on_save: Box<dyn FormSubmit>,
    },
    Content {
        header: Header,
        items: Vec<Item>,
        offset: Offset,
        lifecycle: Option<Box<dyn PageLifecycle>>,
        bumper: Bumper,
        identity: Option<String>,
        reveal_child: Option<usize>,
        edge_to_edge: bool,
    },
    Form {
        items: Vec<FormItem>,
        first: usize,
        on_submit: Option<Box<dyn FormSubmit>>,
    },
}

impl PageType {
    pub fn refresh_content(
        &self, ctx: &mut Context, theme: &Theme, page: &mut crate::PageView,
        is_root: bool, next: Option<NavFn>, flow_len: usize,
    ) -> bool {
        let PageType::Content {
            header, items, offset, lifecycle, bumper, identity, reveal_child, ..
        } = self else {return false;};
        if page.identity() != identity.as_deref() || (identity.is_none() && lifecycle.is_some()) {return false;}
        let (events, activation, on_create) = lifecycle.as_ref()
            .map(|build| build(ctx, theme, next.clone(), flow_len)).unwrap_or((None, None, None));
        // Lifecycle-created content must be rebuilt together with its handlers and tasks.
        if on_create.is_some() {return false;}
        let children = Item::collection(ctx, theme, items.clone(), *offset);
        let content = Content::with_children(*offset, children,
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), *reveal_child);
        let end = matches!(bumper, Bumper::Done)
            || matches!(bumper, Bumper::Default) && next.is_none();
        page.refresh(ctx, theme, content, header.clone().for_page(is_root, end, flow_len),
            bumper.footer(is_root, next, flow_len), events, activation);
        true
    }

    pub fn root(
        title: &str, input: Vec<Input>, display: Vec<Display>, header: Option<(Icons, Action)>,
        bumper_a: Option<(String, Action)>, bumper_b: Option<(String, Action)>,
    ) -> Self {
        let items = input.into_iter().map(Item::Input)
            .chain(display.into_iter().map(Item::Display)).collect::<Vec<_>>();
        let offset = match items.iter().find_map(|item| match item {
            Item::Display(display) => Some(display), _ => None,
        }) {
            Some(Display::List { .. }) => Offset::Start,
            _ if items.len() <= 1 => Offset::Center, _ => Offset::Start,
        };
        let action = |(label, action): (String, Action)| {
            (ActionItem::format_label(&label), action.get())
        };
        let bumper = if bumper_a.is_some() || bumper_b.is_some() {
            Bumper::Footer(Footer::home(bumper_a.map(action), bumper_b.map(action)))
        } else {Bumper::None};
        PageType::Content {
            header: Header::home(title, header.map(|(icon, action)| (icon, action.get()))),
            items, bumper, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn content(title: &str, items: Vec<Item>, header: Option<(Icons, Action)>, bumper: Bumper, offset: Offset) -> Self {
        PageType::Content {
            header: Header::stack(title, header.map(|(icon, action)| (icon, action.get()))),
            items, bumper, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn display(title: &str, items: Vec<Display>, header: Option<(Icons, Action)>, bumper: Bumper, offset: Offset) -> Self {
        PageType::Content {
            header: Header::stack(title, header.map(|(icon, action)| (icon, action.get()))),
            items: items.into_iter().map(Item::Display).collect(), bumper, offset,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn restriction(title: &str, reason: &str, actions: Vec<ActionItem>) -> Self {
        let mut items = vec![Item::Display(Display::instructions(reason))];
        if !actions.is_empty() {items.push(Item::Display(Display::actions(actions, false)));}
        PageType::Content {
            header: Header::stack(title, None), items, bumper: Bumper::Done, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn loading(title: &str, text: &str) -> Self {
        PageType::Content {
            header: Header::home(title, None),
            items: vec![Item::Display(Display::instructions(text))],
            bumper: Bumper::None, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn form(items: Vec<FormItem>, on_submit: Option<Box<dyn FormSubmit>>) -> Self {
        PageType::Form {items, first: 0, on_submit}
    }

    pub fn edit(title: &str, header: Option<(Icons, Action)>, items: Vec<FormItem>, display: Vec<Display>, on_save: Box<dyn FormSubmit>) -> Self {
        PageType::Edit {
            title: title.to_string(),
            header, header_badge: false.into(), items, display, on_save,
        }
    }

    pub fn edge_to_edge(title: &str, items: Vec<Item>, action: Option<(Icons, Action)>) -> Self {
        PageType::Content {
            header: Header::stack(title, action.map(|(icon, action)| (icon, action.get()))),
            items, offset: Offset::Start, bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn camera(on_capture: impl PhotoCaptured + 'static) -> Self {
        PageType::Content {
            header: Header::stack("Camera", None),
            items: vec![Item::Input(Input::camera(on_capture))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn photo(photo: Photo, header: Option<(Icons, Action)>) -> Self {
        PageType::Content {
            header: Header::stack("Photo", header.map(|(icon, action)| (icon, action.get()))),
            items: vec![Item::Display(Display::photo(photo))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn video(video: Video, header: Option<(Icons, Action)>) -> Self {
        PageType::Content {
            header: Header::stack("Video", header.map(|(icon, action)| (icon, action.get()))),
            items: vec![Item::Display(Display::video(video))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    /// Reuse CHK's video page with an application-prepared playback timeline.
    pub fn playback(title: &str, player: prism::hardware::Player, size: (u32, u32)) -> Self {
        PageType::Content {
            header: Header::stack(title, None),
            items: vec![Item::Display(Display::playback(player, size))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn scan_qr(instructions: &str, alt: Option<(String, Icons, Action)>, on_find: Box<dyn QrCodeFound>) -> Self {
        let item = Input::qr_code_scanner(instructions, alt, on_find);
        let offset = item.offset();
        PageType::Content {
            header: Header::stack("Scan QR code", None), items: vec![Item::Input(item)],
            bumper: Bumper::None, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn display_qr_code(title: &str, data: &str, instructions: &str, share: bool) -> Self {
        PageType::Content {
            header: Header::stack(title, None),
            items: vec![Item::Display(Display::qr_code(data, instructions))],
            bumper: Bumper::custom(
                if share { "Share" } else { "Copy" },
                if share { Action::share(data) } else { Action::copy(data) },
            ), offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn qr_page(invitations: &ContactInvitations, name: Name) -> PageType {
        PageType::Content {
            header: Header::stack("Share AirName", None),
            items: vec![Item::Display(Display::qr_code(
                &name.to_string(), "Scan to share this AirName.",
            ))],
            bumper: Bumper::custom("Share", Action::share_contact(invitations, name)),
            offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn chat_info(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme,
        room: Instance<ChatRoom>, features: Vec<ProfileFeature>,
    ) -> PageType {
        if let Some(request) = crate::messages::MessageRequest::page(ctx, &room) {return request;}
        let view = crate::messages::RoomView::new(ctx, &room);
        if !view.visible(ctx.air.me()) {
            return PageType::Content {
                header: Header::stack("Group info", None),
                items: vec![Item::Display(Display::instructions("You left this group."))],
                bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        let is_group = view.is_group();
        drop(view);
        if is_group {
            let active = room.pending().members.contains(&ctx.air.me());
            let items = Display::group_info(invitations, ctx, theme, room.clone(), features).into_iter()
                .map(Item::Display).collect();
            let header = active.then(|| (Icons::Edit, Action::deferred_flow(
                move |_: &mut Context, _: &Theme| {
                    Flow::new(vec![Page::Static(Box::new(PageType::edit_group(room.clone())))])
                },
            )));
            return PageType::Content {
                header: Header::stack("Group info", header.map(|(icon, action)| (icon, action.get()))),
                items, bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        let me = ctx.air.me();
        let name = room.pending().members.iter().copied().find(|name| *name != me).unwrap_or(me);
        let profile = Profile::from_name(ctx, name);
        if name == me {
            let profile = profile.pending().visible(ctx);
            return PageType::Content {
                header: Header::stack("Chat info", None),
                items: vec![
                    Item::Display(Display::avatar(profile.avatar.clone(), AvatarPurpose::None)),
                    Item::Display(Display::label(&format!("{} (You)", profile.username))),
                    Item::Display(Display::actions(vec![ActionItem::mute(ctx, room)], true)),
                ],
                bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        Profile::profile_view(invitations, ctx, theme, profile, None, None, vec![], features)
    }

    pub fn edit_group(room: Instance<ChatRoom>) -> PageType {
        let saved = room.pending().group_details();
        let photo = FormItem::new("Group photo", Input::avatar_picker(
            saved.photo, Some((Icons::Edit, AvatarIconStyle::Secondary)),
        ), Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true));
        let name = FormItem::text_with_preset(
            "Group name", &saved.name, None, None,
            |_: &mut Context, name: String| {
                if name.trim().is_empty() {FormValidState::Invalid}
                else if name.trim().chars().count() > 80 {
                    FormValidState::InvalidWithData("Use 80 characters or fewer.".into())
                } else {FormValidState::Valid}
            },
        );
        let save = ChatRoom::save_group(room);
        PageType::Edit {
            title: "Edit group".into(), header: None, header_badge: false.into(),
            items: vec![photo, name], display: vec![], on_save: save,
        }
    }

    pub fn leave(room: Instance<ChatRoom>) -> PageType {
        let details = room.pending().group_details();
        let cancelled = std::rc::Rc::new(std::cell::Cell::new(false));
        PageType::Content {
            header: Header::stack("Leave group", None),
            items: vec![
                Item::Display(Display::avatar(details.photo, AvatarPurpose::Custom {
                    icon: Icons::Leave, style: AvatarIconStyle::Danger,
                })),
                Item::Display(Display::confirmation_message(&format!(
                    "Are you sure you want to leave {}?", details.name,
                ))),
            ],
            bumper: Bumper::double("Leave group", Action::leave_group(room, cancelled.clone()),
                "Cancel", Action::custom(move |_: &mut Context, _: &Theme| cancelled.set(true))),
            offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme, next: Option<NavFn>, flow_len: usize) -> Box<dyn AppPage> {
        match self {
            PageType::Content { .. } => Box::new(self.build_content(ctx, theme, false, next, flow_len)),
            PageType::Form {items, first, on_submit} => {
                let title = items.first().map(|item| item.title.as_str()).unwrap_or_default();
                let content = if let [field] = items.as_slice() {
                    Content::new(Offset::Start,
                        field.input.build(theme, ctx.window.is_mobile, true, Some(*first)),
                        field.validation.clone())
                } else {
                    let focused = items.iter().position(|item| matches!(&item.input, Input::Number {..}));
                    let (children, validation) =
                        Form::children(ctx, theme, items.clone(), vec![], *first, None);
                    Content::with_children(Offset::Start, children, validation, focused)
                };
                Box::new(Form::build_form(
                    ctx, theme, title, content, next, on_submit.clone(),
                ))
            }
            PageType::Edit { .. } => Box::new(Form::build_edit(self, ctx, theme, false)),
        }
    }

    pub fn build_content(
        &self, ctx: &mut Context, theme: &Theme, is_root: bool, next: Option<NavFn>, flow_len: usize,
    ) -> StackPage {
        let PageType::Content {
            header, items, offset, bumper, lifecycle, identity, reveal_child, edge_to_edge,
        } = self.clone() else {unreachable!()};
        let end = matches!(bumper, Bumper::Done)
            || matches!(bumper, Bumper::Default) && next.is_none();
        let header = header.for_page(is_root, end, flow_len);
        let callbacks = lifecycle.map(|build| build(ctx, theme, next.clone(), flow_len));
        let footer = bumper.footer(is_root, next, flow_len);
        let (on_event, on_show, on_create) = callbacks.unwrap_or((None, None, None));
        StackPage::content(
            ctx, theme, header, items, offset, footer, identity, reveal_child,
            on_event, on_show, on_create, edge_to_edge,
        )
    }

    pub fn build_root(&self, ctx: &mut Context, theme: &Theme) -> Box<dyn AppPage> {
        match self {
            PageType::Content { .. } => Box::new(self.build_content(ctx, theme, true, None, 1)),
            PageType::Edit { .. } => Box::new(Form::build_edit(self, ctx, theme, true)),
            PageType::Form { .. } => {
                panic!("Not an accepted root type");
            }
        }
    }
}
