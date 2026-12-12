use futures::{StreamExt, stream::FuturesUnordered};
use prism::air::{Id, Instance, Pending};
use prism::Context;
use prism::drawable::{Component, Drawable};
use prism::events::{DynEvent, ListenCallback};
use ptsd::layout::{Stack, Offset};
use ptsd::navigation::AppPage;

use std::{
    cell::RefCell, fmt::Debug, future::Future, ops::{Deref, DerefMut}, pin::Pin,
    rc::Rc,
};

use crate::blocking::Block;
use crate::closure::NavFn;
use crate::design_system::{Content, Footer, Header, PageCallbacks, PageEvent, PageView, TextInputEvent, Theme};
pub use crate::form::{Review, Success};
use crate::messages::{ChatRoom, ContactNotificationState, LeftGroup, Message, MessageReceipts,
    MessageRequest, MessageRequests, MessageRequestStatus, RoomNotificationState};
pub use crate::page_type::{Bumper, PageType};
pub use crate::Root;
use crate::profiles::{Profile, PublicProfile};
use crate::{ContactInvitations, Display, Input, Item, Listener, State};

mod search;
pub use search::SearchSource;
mod watch;
pub use watch::*;
mod media;
pub use media::*;
mod video;
pub use video::*;

pub trait PageBuilder: Debug + dyn_clone::DynClone {
    fn next(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>>;
    fn build(&mut self, ctx: &mut Context, theme: &Theme) -> PageType;
}

dyn_clone::clone_trait_object!(PageBuilder);

#[derive(Debug, Clone)]
pub enum Page { Static(Box<PageType>), Refreshing(Box<dyn PageBuilder>) }

impl From<PageType> for Page {
    fn from(page: PageType) -> Self {Page::Static(Box::new(page))}
}

impl Page {
    pub fn watching<W: Watcher>(watcher: W, builder: impl FnMut(&mut Context, &Theme, W::Output) -> PageType + Clone + 'static) -> Self {
        Page::Refreshing(Box::new(Watching::new(watcher, builder)))
    }

    pub fn watching_with_messaging<W: Watcher>(
        watcher: W, builder: impl FnMut(&mut Context, &Theme, W::Output) -> PageType + Clone + 'static,
    ) -> Self {
        Page::Refreshing(Box::new(MessagingPage {
            inner: Box::new(Watching::new(watcher, builder)), messaging: crate::Messaging::default(),
        }))
    }

    pub fn search<W: Watcher<Output: Clone + 'static>>(
        label: &str, watcher: W,
        render: impl Fn(&mut Context, &Theme, W::Output, &str) -> Vec<Display> + Clone + 'static,
    ) -> Self {
        let input_id = uuid::Uuid::new_v4();
        let lifecycle = Box::new(move |
            _: &mut Context, theme: &Theme, _: Option<NavFn>, _: usize,
        | -> PageCallbacks {
            let snapshot = Rc::new(RefCell::new(None::<W::Output>));
            let current = snapshot.clone();
            let watcher = watcher.clone();
            let update = render.clone();
            let style = theme.clone();
            let on_create: ListenCallback<PageView> = Box::new(move |page, ctx| {
                page.watch(ctx, watcher, move |ctx, page, value| {
                    *current.borrow_mut() = Some(value.clone());
                    let query = page.content().children().first()
                        .and_then(|input| Input::state(&**input));
                    let query = match &query {Some(State::Text(query)) => query.as_str(), _ => ""};
                    let results = update(ctx, &style, value, query);
                    let children = Item::collection(ctx, &style,
                        results.into_iter().map(Item::Display).collect(), Offset::Start);
                    page.content_mut().replace_after(ctx, 1, children, true);
                });
            });
            let style = theme.clone();
            let render = render.clone();
            let mut query = String::new();
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                if let Some(TextInputEvent::Changed {id, value} | TextInputEvent::Set {id, value}) =
                    event.downcast_ref() && *id == input_id && *value != query {
                    query.clone_from(value);
                    if let Some(snapshot) = snapshot.borrow().as_ref().cloned() {
                        let results = render(ctx, &style, snapshot, &query);
                        let children = Item::collection(ctx, &style,
                            results.into_iter().map(Item::Display).collect(), Offset::Start);
                        page.content_mut().replace_after(ctx, 1, children, false);
                        page.content_mut().children.set_scroll(0.0);
                    }
                }
                false
            });
            let mut first_show = true;
            let on_show = Box::new(move |ctx: &mut Context| {
                if first_show {first_show = false; ctx.emit(TextInputEvent::Focus {id: input_id});}
            });
            (Some(on_event), Some(on_show), Some(on_create))
        });
        Page::Static(Box::new(PageType::Content {
            header: Header::stack(&format!("Search {}", label.to_lowercase()), None),
            items: vec![Item::Input(Input::Text {
                id: input_id, label: label.into(), actions: None, show_label: false,
                preset: None, placeholder: format!("Search {}...", label.to_lowercase()),
            })],
            bumper: Bumper::None, offset: Offset::Start,
            lifecycle: Some(lifecycle), identity: None, reveal_child: None, edge_to_edge: false,
        }))
    }

    pub fn profile(invitations: &ContactInvitations, ctx: &mut Context, profile: &mut Instance<Profile>) -> Self {
        let invitations = invitations.clone();
        let my_name = profile.pending().name.unwrap();
        let is_me = my_name == ctx.air.me();
        match is_me {
            true => match PublicProfile::find(&ctx.air, my_name) {
                Some(public) => Page::Refreshing(Box::new(Watching::new(ContractWatch::new(public),
                    |_: &mut Context, _: &Theme, profile: Instance<PublicProfile>| {
                        PublicProfile::editing(profile, vec![], None, None, None, false.into())
                    }))),
                None => Page::Refreshing(Box::new(Watching::new(ContractWatch::new(profile.clone()),
                    |ctx: &mut Context, _: &Theme, profile: Instance<Profile>| {
                        Profile::editing(true, profile, ctx.window.is_mobile, None, None, false.into())
                    }))),
            },
            false => Page::Refreshing(Box::new(Watching::new(
                (ContractWatch::new(profile.clone()), ListWatch::<Block>::default(),
                 ListWatch::<ChatRoom>::default(),
                 (ListWatch::<RoomNotificationState>::default(),
                  ListWatch::<ContactNotificationState>::default(), ListWatch::<PublicProfile>::default())),
                move |ctx: &mut Context, theme: &Theme, (profile, _, _, _): (Instance<Profile>, _, _, _)| {
                    Profile::profile_view(&invitations, ctx, theme, profile, None, None, vec![])
                },
            ))),
        }
    }

    pub fn messaging(invitations: &ContactInvitations, room: Instance<ChatRoom>, target: Option<Id>) -> Self {
        Page::Refreshing(Box::new(MessagingPage::room(invitations, room, target)))
    }

    pub fn builder(&self) -> Option<Box<dyn PageBuilder>> {
        match self { Page::Refreshing(p) => Some(p.clone()), _ => None }
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme, next_fn: Option<NavFn>, length: usize) -> Box<dyn AppPage> {
        match self {
            Page::Static(page) => page.build(ctx, theme, next_fn, length),
            Page::Refreshing(page_builder) => Box::new(Listener::new(
                ctx, theme, page_builder.clone(), false, next_fn, length,
            )),
        }
    }

    pub fn build_root(&self, ctx: &mut Context, theme: &Theme) -> Box<dyn AppPage> {
        match self {
            Page::Static(page) => page.clone().build_root(ctx, theme),
            Page::Refreshing(page_builder) => {
                Box::new(Listener::new(ctx, theme, page_builder.clone(), true, None, 0))
            }
        }
    }

    pub fn chat_info(invitations: &ContactInvitations, room: Instance<ChatRoom>) -> Page {
        let invitations = invitations.clone();
        Page::Refreshing(Box::new(Watching::new(
            (ContractWatch::new(room),
             (ListWatch::<Profile>::default(), ListWatch::<PublicProfile>::default()),
             ListWatch::<Block>::default(),
             (ListWatch::<RoomNotificationState>::default(),
              ListWatch::<ContactNotificationState>::default(),
              ListWatch::<MessageRequest>::default(), ListWatch::<ChatRoom>::default())),
            move |ctx: &mut Context, theme: &Theme, (room, _, _, _): (Instance<ChatRoom>, _, _, _)| {
                PageType::chat_info(&invitations, ctx, theme, room)
            },
        )))
    }

    pub fn message_details(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, room: Instance<ChatRoom>, message: Message, pops: usize, receipt: Option<Pending<Option<Id>>>) -> Self {
        let data = LeftGroup::view(ctx, &room);
        let allowed = data.visible(ctx.air.me())
            && MessageRequests::state(ctx, &data) == MessageRequestStatus::Accepted;
        let missing = data.is_left() && !data.messages(ctx.air.me()).any(|stored| stored.id == message.id);
        drop(data);
        if !allowed || missing {
            let target = (!allowed).then_some(message.id);
            return Page::Refreshing(Box::new(MessagingPage::room(invitations, room, target)));
        }
        Page::Static(Box::new(message.page(invitations, ctx, room, pops, receipt)))
    }
}

#[derive(Debug, Clone)]
struct MessagingPage {
    inner: Box<dyn PageBuilder>,
    messaging: crate::Messaging,
}

impl MessagingPage {
    pub fn room(invitations: &ContactInvitations, room: Instance<ChatRoom>, target: Option<Id>) -> Self {
        let invitations = invitations.clone();
        let receipts = MessageReceipts::default();
        MessagingPage {
            inner: Box::new(Watching::new(
                (ContractWatch::new(room), ListWatch::<Block>::default(),
                 ListWatch::<Profile>::default(),
                 (receipts.clone(), ListWatch::<MessageRequest>::default(),
                  ListWatch::<ChatRoom>::default(), ListWatch::<PublicProfile>::default())),
                move |ctx: &mut Context, theme: &Theme, (room, _, _, _): (Instance<ChatRoom>, _, _, _)| {
                    ChatRoom::page(&invitations, ctx, theme, room, target, receipts.clone())
                },
            )),
            messaging: crate::Messaging::default(),
        }
    }
}

impl PageBuilder for MessagingPage {
    fn build(&mut self, ctx: &mut Context, theme: &Theme) -> PageType {
        self.messaging = crate::Messaging::get(ctx);
        self.inner.build(ctx, theme)
    }

    fn next(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {
        Box::pin(async {
            let mut waits = FuturesUnordered::new();
            waits.push(self.inner.next());
            waits.push(Box::pin(self.messaging.next()));
            while let Some(update) = waits.next().await {
                if update.is_some() {return update;}
            }
            None
        })
    }
}

#[derive(Debug, Component, Clone)]
pub struct StackPage(Stack, PageView);

impl AppPage for StackPage {
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        !self.1.handle_event(ctx, event)
    }
}
impl Deref for StackPage {
    type Target = PageView;
    fn deref(&self) -> &PageView {&self.1}
}
impl DerefMut for StackPage {
    fn deref_mut(&mut self) -> &mut PageView {&mut self.1}
}

impl StackPage {
    pub fn new(content: PageView) -> Self {StackPage(Stack::default(), content)}

    #[allow(clippy::too_many_arguments, reason = "Page setup is supplied directly at construction.")]
    pub fn content(
        ctx: &mut Context, theme: &Theme, header: Header, items: Vec<Item>, offset: Offset,
        footer: Option<Footer>, identity: Option<String>, reveal_child: Option<usize>,
        on_event: Option<Box<dyn PageEvent>>,
        on_show: Option<Box<dyn ptsd::utils::Callback>>, on_create: Option<ListenCallback<PageView>>,
        edge_to_edge: bool,
    ) -> Self {
        let reveal_child = reveal_child.or_else(|| items.iter()
            .position(|item| matches!(item, Item::Input(Input::Number {..}))));
        let items = Item::collection(ctx, theme, items, offset);
        let content = Content::with_children(offset, items,
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), reveal_child);
        StackPage(Stack::default(), theme.page(
            ctx, header, content, footer, false, identity, on_event, on_show, on_create,
            edge_to_edge,
        ))
    }
}
