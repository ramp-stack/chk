use prism::air::{Id, Instance, Name};
use prism::drawable::Drawable;
use prism::events::DynEvent;
use ptsd::layout::Offset;
use uuid::Uuid;
use prism::Context;
use ptsd::navigation::AppPage;

use std::{cell::Cell, fmt::Debug, future::Future, pin::Pin, rc::Rc};

use crate::blocking::Block;
use crate::closure::{FormSubmit, NavFn, ReviewItemGetter, SuccessGetter};
use crate::design_system::{
    Bumper, Content, Header, HeaderIcon, Icons, PageCallbacks, PageLifecycle, PageView,
    QrCodeFound, TextInputEvent, Theme,
};
use crate::messages::{ChatRoom, Photo, Video};
use crate::form::{Form, FormItem, FormValues, SubmitRequest};
use crate::items::{Action, ActionItem, Display, Input, Item};
pub use crate::Root;
use crate::profile::{Profile, PublicProfile};
use crate::{ContactInvitations, Listener, Watch};

mod message_requests;
mod link;
mod profile;
pub use profile::ProfileFeature;
mod messages;
pub use messages::ApprovedSend;
mod watch;
pub use watch::*;
mod media;
pub use media::*;
mod video;
pub use video::*;

pub trait PageBuilder: Debug + dyn_clone::DynClone {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>>;
    fn build(&mut self, ctx: &mut Context, theme: &Theme) -> Page;
}

dyn_clone::clone_trait_object!(PageBuilder);

#[derive(Clone, Debug)]
pub enum Page {
    Refreshing(Box<dyn PageBuilder>),
    Edit {
        title: String,
        header: Option<HeaderIcon>,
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

impl Page {
    pub fn review(
        title: &str, primary_label: Option<&str>, getter: Box<dyn ReviewItemGetter>,
        on_submit: Box<dyn FormSubmit>,
    ) -> Page {
        let request_id = Uuid::new_v4();
        let lifecycle = Box::new(move |
            _: &mut Context, theme: &Theme, next: Option<NavFn>, _: usize,
        | -> PageCallbacks {
            let event_theme = theme.clone();
            let mut getter = getter.clone();
            let mut on_submit = on_submit.clone();
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                if let Some(new) = event.downcast_ref::<FormValues>() {
                    let children = Item::collection(ctx, &event_theme,
                        getter(new).into_iter().map(Item::Display).collect(), Offset::Start);
                    page.content_mut().replace(ctx, children, false);
                    return true;
                }
                if let Some(SubmitRequest(target, values)) = event.downcast_ref::<SubmitRequest>() {
                    if *target != request_id {return false;}
                    on_submit(ctx, values).then(next.clone()).run(ctx, &event_theme);
                    return true;
                }
                false
            });
            (Some(on_event), None, None)
        });
        Page::Content {
            header: Header::stack(title, None), items: vec![], bumper: Bumper::stack(
                primary_label, Box::new(move |ctx: &mut Context, _: &Theme| {
                    ctx.emit(SubmitRequest(request_id, FormValues::default()));
                }),
                None,
            ),
            offset: Offset::Start, lifecycle: Some(lifecycle),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn success(title: &str, getter: Box<dyn SuccessGetter>) -> Page {
        let lifecycle = Box::new(move |
            _: &mut Context, theme: &Theme, _: Option<NavFn>, _: usize,
        | -> PageCallbacks {
            let event_theme = theme.clone();
            let mut getter = getter.clone();
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                let Some(new) = event.downcast_ref::<FormValues>() else {
                    return false;
                };
                let (icon, description) = getter(new.clone());
                let children = Item::collection(ctx, &event_theme, vec![
                    Item::Display(Display::icon(icon)),
                    Item::Display(Display::confirmation_message(&description)),
                ], Offset::Center);
                page.content_mut().replace(ctx, children, false);
                true
            });
            (Some(on_event), None, None)
        });
        Page::Content {
            header: Header::stack(title, None), items: vec![], bumper: Bumper::Done,
            offset: Offset::Center, lifecycle: Some(lifecycle),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn refresh_content(
        &self, ctx: &mut Context, theme: &Theme, page: &mut crate::PageView,
        is_root: bool, next: Option<NavFn>, flow_len: usize,
    ) -> bool {
        let Page::Content {
            header, items, offset, lifecycle, bumper, identity, reveal_child, ..
        } = self else {return false;};
        if page.identity() != identity.as_deref() || (identity.is_none() && lifecycle.is_some()) {return false;}
        let (events, activation, on_create) = lifecycle.as_ref()
            .map(|build| build(ctx, theme, next.clone(), flow_len)).unwrap_or((None, None, None));
        // Lifecycle-created content must be rebuilt together with its handlers.
        if on_create.is_some() {return false;}
        let content = Content::with_children(*offset, Item::collection(ctx, theme, items.clone(), *offset),
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), *reveal_child);
        page.refresh(ctx, theme, content, header.clone().for_page(is_root, matches!(bumper, Bumper::Done)
            || matches!(bumper, Bumper::Default) && next.is_none(), flow_len),
            bumper.resolve(is_root, next, flow_len), events, activation);
        true
    }

    pub fn root(
        title: &str, input: Vec<Input>, display: Vec<Display>, header: Option<HeaderIcon>,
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
        Page::Content {
            header: Header::home(title, header),
            items, bumper: if bumper_a.is_some() || bumper_b.is_some() {
                Bumper::home(bumper_a.map(action), bumper_b.map(action))
            } else {Bumper::None}, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn content(title: &str, items: Vec<Item>, header: Option<HeaderIcon>, bumper: Bumper, offset: Offset) -> Self {
        Page::Content {
            header: Header::stack(title, header),
            items, bumper, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn display(title: &str, items: Vec<Display>, header: Option<HeaderIcon>, bumper: Bumper, offset: Offset) -> Self {
        Page::Content {
            header: Header::stack(title, header),
            items: items.into_iter().map(Item::Display).collect(), bumper, offset,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn restriction(title: &str, reason: &str, actions: Vec<ActionItem>) -> Self {
        let mut items = vec![Item::Display(Display::instructions(reason))];
        if !actions.is_empty() {items.push(Item::Display(Display::actions(actions, false)));}
        Page::Content {
            header: Header::stack(title, None), items, bumper: Bumper::Done, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn loading(title: &str, text: &str) -> Self {
        Page::Content {
            header: Header::home(title, None),
            items: vec![Item::Display(Display::instructions(text))],
            bumper: Bumper::None, offset: Offset::Center,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn form(items: Vec<FormItem>, on_submit: Option<Box<dyn FormSubmit>>) -> Self {
        Page::Form {items, first: 0, on_submit}
    }

    pub fn edit(title: &str, header: Option<HeaderIcon>, items: Vec<FormItem>, display: Vec<Display>, on_save: Box<dyn FormSubmit>) -> Self {
        Page::Edit {
            title: title.to_string(),
            header, items, display, on_save,
        }
    }

    pub fn edge_to_edge(title: &str, items: Vec<Item>, action: Option<HeaderIcon>) -> Self {
        Page::Content {
            header: Header::stack(title, action),
            items, offset: Offset::Start, bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn camera(on_capture: impl PhotoCaptured + 'static) -> Self {
        Page::Content {
            header: Header::stack("Camera", None),
            items: vec![Item::Input(Input::camera(on_capture))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn photo(photo: Photo, header: Option<HeaderIcon>) -> Self {
        Page::Content {
            header: Header::stack("Photo", header),
            items: vec![Item::Display(Display::photo(photo))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn video(video: Video, header: Option<HeaderIcon>) -> Self {
        Page::Content {
            header: Header::stack("Video", header),
            items: vec![Item::Display(Display::video(video))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn playback(title: &str, player: prism::hardware::Player, size: (u32, u32)) -> Self {
        Page::Content {
            header: Header::stack(title, None),
            items: vec![Item::Display(Display::playback(player, size))], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: true,
        }
    }

    pub fn scan_qr(instructions: &str, alt: Option<(String, Icons, Action)>, on_find: Box<dyn QrCodeFound>) -> Self {
        let item = Input::qr_code_scanner(instructions, alt, on_find);
        let offset = item.offset();
        Page::Content {
            header: Header::stack("Scan QR code", None), items: vec![Item::Input(item)],
            bumper: Bumper::None, offset, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn display_qr_code(title: &str, data: &str, instructions: &str, share: bool) -> Self {
        Page::Content {
            header: Header::stack(title, None),
            items: vec![Item::Display(Display::qr_code(data, instructions))],
            bumper: Bumper::custom(
                if share { "Share" } else { "Copy" },
                if share { Action::share(data) } else { Action::copy(data) },
            ), offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn qr_page(invitations: &ContactInvitations, name: Name) -> Page {
        Page::Content {
            header: Header::stack("Share AirName", None),
            items: vec![Item::Display(Display::qr_code(
                &name.to_string(), "Scan to share this AirName.",
            ))],
            bumper: Bumper::custom("Share", Action::share_contact(invitations, name)),
            offset: Offset::Center, lifecycle: None,
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme, next: Option<NavFn>, flow_len: usize) -> Box<dyn AppPage> {
        match self {
            Page::Refreshing(builder) => theme.page_controller(Box::new(Listener::new(
                ctx, theme, builder.clone(), false, next, flow_len,
            ))),
            Page::Content {header, items, offset, bumper, lifecycle, identity, reveal_child, edge_to_edge} => {
                theme.page_controller(Box::new(Page::build_content(
                    ctx, theme, false, next, flow_len, header.clone(), items.clone(), *offset,
                    bumper.clone(), lifecycle.clone(), identity.clone(), *reveal_child, *edge_to_edge,
                )))
            }
            Page::Form {items, first, on_submit} => {
                theme.page_controller(Box::new(Form::build_form(
                    ctx, theme, false, items.clone(), *first, next, on_submit.clone(),
                )))
            }
            Page::Edit {title, header, items, display, on_save} => {
                theme.page_controller(Box::new(Form::build_edit(
                    ctx, theme, false, title.clone(), header.clone(), items.clone(), display.clone(), on_save.clone(),
                )))
            }
        }
    }

    #[allow(clippy::too_many_arguments, reason = "Page setup is supplied directly at construction.")]
    pub fn build_content(
        ctx: &mut Context, theme: &Theme, is_root: bool, next: Option<NavFn>, flow_len: usize,
        header: Header, items: Vec<Item>, offset: Offset, bumper: Bumper,
        lifecycle: Option<Box<dyn PageLifecycle>>, identity: Option<String>,
        reveal_child: Option<usize>, edge_to_edge: bool,
    ) -> PageView {
        let header = header.for_page(is_root, matches!(bumper, Bumper::Done)
            || matches!(bumper, Bumper::Default) && next.is_none(), flow_len);
        let callbacks = lifecycle.map(|build| build(ctx, theme, next.clone(), flow_len));
        let footer = bumper.resolve(is_root, next, flow_len);
        let (on_event, on_show, on_create) = callbacks.unwrap_or((None, None, None));
        let reveal_child = reveal_child.or_else(|| items.iter()
            .position(|item| matches!(item, Item::Input(Input::Number {..}))));
        let content = Content::with_children(offset, Item::collection(ctx, theme, items, offset),
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), reveal_child);
        theme.page(
            ctx, header, content, footer, false, identity, on_event, on_show, on_create, edge_to_edge,
        )
    }

    pub fn build_root(&self, ctx: &mut Context, theme: &Theme) -> Box<dyn AppPage> {
        match self {
            Page::Refreshing(builder) => theme.page_controller(Box::new(Listener::new(
                ctx, theme, builder.clone(), true, None, 1,
            ))),
            Page::Content {header, items, offset, bumper, lifecycle, identity, reveal_child, edge_to_edge} => {
                theme.page_controller(Box::new(Page::build_content(
                    ctx, theme, true, None, 1, header.clone(), items.clone(), *offset,
                    bumper.clone(), lifecycle.clone(), identity.clone(), *reveal_child, *edge_to_edge,
                )))
            }
            Page::Edit {title, header, items, display, on_save} => {
                theme.page_controller(Box::new(Form::build_edit(
                    ctx, theme, true, title.clone(), header.clone(), items.clone(), display.clone(), on_save.clone(),
                )))
            }
            Page::Form {items, first, on_submit} => {
                theme.page_controller(Box::new(Form::build_form(
                    ctx, theme, true, items.clone(), *first, None, on_submit.clone(),
                )))
            }
        }
    }

    pub fn messaging_restriction(ctx: &mut Context) -> Page {
        crate::Moderation::get(ctx).unwrap().restriction_page().unwrap()
    }

    pub fn watching<W: Watcher>(watcher: W, builder: impl FnMut(&mut Context, &Theme, W::Output) -> Page + Clone + 'static) -> Self {
        Page::Refreshing(Box::new(Watching::new(watcher, builder)))
    }

    pub fn messaging(
        ctx: &Context, invitations: &ContactInvitations, room: Instance<ChatRoom>,
        target: Option<Id>, features: Vec<ProfileFeature>,
    ) -> Page {
        let invitations = invitations.clone();
        let moderation = crate::Moderation::get(ctx)
            .map(|_| ListWatch::<crate::moderation::contracts::BanRegistry>::default());
        Page::Refreshing(Box::new(Watching::new(
            (moderation, (ContractWatch::new(room), ListWatch::<Block>::default(),
             ListWatch::<Profile>::default(),
             (ListWatch::<ChatRoom>::default(), ListWatch::<PublicProfile>::default()))),
            move |ctx: &mut Context, _: &Theme, (_, (room, _, _, _)): (_, (Instance<ChatRoom>, _, _, _))| {
                ChatRoom::page(&invitations, ctx, room, target, features.clone())
            },
        )))
    }

    pub fn chat_info(invitations: &ContactInvitations, room: Instance<ChatRoom>, features: Vec<ProfileFeature>) -> Page {
        let invitations = invitations.clone();
        Page::Refreshing(Box::new(Watching::new(
            (ContractWatch::new(room),
             (ListWatch::<Profile>::default(), ListWatch::<PublicProfile>::default()),
             ListWatch::<Block>::default(),
             ListWatch::<ChatRoom>::default()),
            move |ctx: &mut Context, _: &Theme, (room, _, _, _): (Instance<ChatRoom>, _, _, _)| {
                ChatRoom::info_page(&invitations, ctx, room, features.clone())
            },
        )))
    }

    pub fn profile(invitations: &ContactInvitations, ctx: &mut Context, profile: &mut Instance<Profile>, features: Vec<ProfileFeature>) -> Self {
        let invitations = invitations.clone();
        let my_name = profile.pending().name.unwrap();
        match my_name == ctx.air.me() {
            true => match PublicProfile::find(&ctx.air, my_name) {
                Some(public) => Page::Refreshing(Box::new(Watching::new(ContractWatch::new(public),
                    |_: &mut Context, _: &Theme, profile: Instance<PublicProfile>| {
                        PublicProfile::editing(profile, vec![], None, None, None)
                    }))),
                None => Page::Refreshing(Box::new(Watching::new(ContractWatch::new(profile.clone()),
                    |ctx: &mut Context, _: &Theme, profile: Instance<Profile>| {
                        Profile::editing(true, profile, ctx.window.is_mobile, None, None)
                    }))),
            },
            false => Page::Refreshing(Box::new(Watching::new(
                (ContractWatch::new(profile.clone()), ListWatch::<Block>::default(),
                 ListWatch::<ChatRoom>::default(), ListWatch::<PublicProfile>::default()),
                move |ctx: &mut Context, _: &Theme, (profile, _, _, _): (Instance<Profile>, _, _, _)| {
                    Profile::profile_view(
                        &invitations, ctx, profile, None, None, vec![], features.clone(),
                    )
                },
            ))),
        }
    }

    pub fn search<W: Watcher>(
        label: &str, watcher: W,
        render: impl Fn(&mut Context, &Theme, W::Output, &str) -> Vec<Display> + Clone + 'static,
    ) -> Self {
        let input_id = uuid::Uuid::new_v4();
        let label = label.to_owned();
        let query = Watch::shared(String::new());
        let first_show = Rc::new(Cell::new(true));
        Page::Refreshing(Box::new(Watching::new((watcher, query.clone()),
            move |ctx: &mut Context, theme: &Theme, (value, text): (W::Output, String)| {
                let query = query.clone();
                let first_show = first_show.clone();
                Page::Content {
                    header: Header::stack(&format!("Search {}", label.to_lowercase()), None),
                    items: std::iter::once(Item::Input(Input::Text {
                        id: input_id, label: label.clone(), actions: None, show_label: false,
                        preset: Some(text.clone()),
                        placeholder: format!("Search {}...", label.to_lowercase()),
                    })).chain(render(ctx, theme, value, &text).into_iter().map(Item::Display)).collect(),
                    bumper: Bumper::None, offset: Offset::Start,
                    lifecycle: Some(Box::new(move |
                        _: &mut Context, _: &Theme, _: Option<NavFn>, _: usize,
                    | -> PageCallbacks {
                        let mut query = query.clone();
                        let first_show = first_show.clone();
                        let on_event = Box::new(move |
                            _: &mut Context, page: &mut PageView, event: &dyn DynEvent,
                        | {
                            if let Some(TextInputEvent::Changed {id, value}
                                | TextInputEvent::Set {id, value}) = event.downcast_ref()
                                && *id == input_id && *value != query.value() {
                                query.set(value.clone());
                                page.content_mut().children.set_scroll(0.0);
                            }
                            false
                        });
                        (Some(on_event), Some(Box::new(move |ctx: &mut Context| {
                            if first_show.replace(false) {
                                ctx.emit(TextInputEvent::Focus {id: input_id});
                            }
                        })), None)
                    })),
                    identity: Some(input_id.to_string()), reveal_child: None, edge_to_edge: false,
                }
            },
        )))
    }
}
