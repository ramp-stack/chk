use prism::air::{Id, Instance};
use prism::Context;
use prism::drawable::Drawable;
use prism::events::{DynEvent, ListenCallback};
use ptsd::layout::Offset;
use ptsd::navigation::AppPage;

use std::{
    cell::RefCell, fmt::Debug, future::Future, ops::{Deref, DerefMut}, pin::Pin,
    rc::Rc,
};

use crate::blocking::Block;
use crate::closure::NavFn;
use crate::design_system::{Content, Footer, Header, PageCallbacks, PageEvent, PageView, TextInputEvent, Theme};
pub use crate::form::{Review, Success};
use crate::messages::{ChatRoom, ContactNotificationState, MessageReceipts,
    MessageRequest, RoomNotificationState};
pub use crate::page_type::{Bumper, PageType};
pub use crate::Root;
use crate::profiles::{Profile, PublicProfile};
use crate::{ContactInvitations, Display, Input, Item, Listener, ProfileFeature, State};

mod search;
pub use search::SearchSource;
mod watch;
pub use watch::*;
mod media;
pub use media::*;
mod video;
pub use video::*;

#[derive(Clone, Copy, Debug)]
pub enum ChatInfo {Show, Hide}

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
    pub fn messaging_restriction(ctx: &mut Context) -> Page {
        if let Some(moderation) = crate::Moderation::get(ctx)
            && let Some(page) = moderation.restriction_page() {return page;}
        Page::Static(Box::new(PageType::restriction("Messaging", &crate::Moderation::restriction(ctx)
            .unwrap_or_else(|| "Messaging is unavailable.".into()), vec![])))
    }

    pub fn watching<W: Watcher>(watcher: W, builder: impl FnMut(&mut Context, &Theme, W::Output) -> PageType + Clone + 'static) -> Self {
        Page::Refreshing(Box::new(Watching::new(watcher, builder)))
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
                        .and_then(|input| Input::state(ctx, &**input));
                    let results = update(ctx, &style, value, match &query {
                        Some(State::Text(query)) => query.as_str(), _ => "",
                    });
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
            (Some(on_event), Some(Box::new(move |ctx: &mut Context| {
                if first_show {first_show = false; ctx.emit(TextInputEvent::Focus {id: input_id});}
            })), Some(on_create))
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
                 ListWatch::<ChatRoom>::default(),
                 (ListWatch::<RoomNotificationState>::default(),
                  ListWatch::<ContactNotificationState>::default(), ListWatch::<PublicProfile>::default())),
                move |ctx: &mut Context, _: &Theme, (profile, _, _, _): (Instance<Profile>, _, _, _)| {
                    Profile::profile_view(
                        &invitations, ctx, profile, None, None, vec![], features.clone(),
                    )
                },
            ))),
        }
    }

    pub fn messaging(
        ctx: &Context, invitations: &ContactInvitations, room: Instance<ChatRoom>,
        target: Option<Id>, features: Vec<ProfileFeature>, info: ChatInfo,
    ) -> Page {
        let invitations = invitations.clone();
        let receipts = MessageReceipts::default();
        let moderation = crate::Moderation::get(ctx)
            .map(|_| ListWatch::<crate::moderation::contracts::BanRegistry>::default());
        Page::Refreshing(Box::new(Watching::new(
            (moderation, (ContractWatch::new(room), ListWatch::<Block>::default(),
             ListWatch::<Profile>::default(),
             (receipts.clone(), ListWatch::<MessageRequest>::default(),
              ListWatch::<ChatRoom>::default(), ListWatch::<PublicProfile>::default()))),
            move |ctx: &mut Context, _: &Theme, (_, (room, _, _, _)): (_, (Instance<ChatRoom>, _, _, _))| {
                ChatRoom::page(&invitations, ctx, room, target, receipts.clone(), features.clone(), info)
            },
        )))
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme, next_fn: Option<NavFn>, length: usize) -> Box<dyn AppPage> {
        match self {
            Page::Static(page) => page.build(ctx, theme, next_fn, length),
            Page::Refreshing(page_builder) => theme.page_controller(Box::new(Listener::new(
                ctx, theme, page_builder.clone(), false, next_fn, length,
            ))),
        }
    }

    pub fn build_root(&self, ctx: &mut Context, theme: &Theme) -> Box<dyn AppPage> {
        match self {
            Page::Static(page) => page.clone().build_root(ctx, theme),
            Page::Refreshing(page_builder) => {
                theme.page_controller(Box::new(Listener::new(ctx, theme, page_builder.clone(), true, None, 1)))
            }
        }
    }

    pub fn chat_info(invitations: &ContactInvitations, room: Instance<ChatRoom>, features: Vec<ProfileFeature>) -> Page {
        let invitations = invitations.clone();
        Page::Refreshing(Box::new(Watching::new(
            (ContractWatch::new(room),
             (ListWatch::<Profile>::default(), ListWatch::<PublicProfile>::default()),
             ListWatch::<Block>::default(),
             (ListWatch::<RoomNotificationState>::default(),
              ListWatch::<ContactNotificationState>::default(),
              ListWatch::<MessageRequest>::default(), ListWatch::<ChatRoom>::default())),
            move |ctx: &mut Context, _: &Theme, (room, _, _, _): (Instance<ChatRoom>, _, _, _)| {
                PageType::chat_info(&invitations, ctx, room, features.clone())
            },
        )))
    }


}

#[derive(Debug, Clone)]
pub struct StackPage(PageView);

impl Deref for StackPage {
    type Target = PageView;
    fn deref(&self) -> &PageView {&self.0}
}
impl DerefMut for StackPage {
    fn deref_mut(&mut self) -> &mut PageView {&mut self.0}
}

impl StackPage {
    pub fn new(content: PageView) -> Self {StackPage(content)}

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
        let content = Content::with_children(offset, Item::collection(ctx, theme, items, offset),
            Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true), reveal_child);
        StackPage(theme.page(
            ctx, header, content, footer, false, identity, on_event, on_show, on_create,
            edge_to_edge,
        ))
    }
}

impl crate::Controller for StackPage {
    fn view(&self) -> &dyn Drawable {self.0.view()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.0.view_mut()}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        self.0.dispatch(ctx, event)
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        Box::pin(async move {
            let callback = self.0.changed().await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(&mut target.downcast_mut::<StackPage>().unwrap().0, ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        })
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn crate::Controller) {
        if let Some(old) = old.downcast_ref::<StackPage>() {self.0.retain(ctx, &old.0);}
    }
    fn before_navigation(&mut self, ctx: &mut Context, event: &ptsd::navigation::NavigationEvent) -> bool {
        !self.0.handle_event(ctx, event)
    }
}
