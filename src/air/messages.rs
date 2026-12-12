use futures::{StreamExt, stream::FuturesUnordered};
use prism::{Context, air::{Air, Contract, Id, Instance, Metadata, Name, Pending}};
use prism::events::{DynEvent, ListenCallback};
use prism::hardware::{Data, Hardware};
use ptsd::layout::Offset;
use ptsd::navigation::NavigationEvent;
use ptsd::utils::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use std::{
    cell::{Cell, RefCell}, collections::BTreeMap, future::Future, pin::Pin,
    rc::Rc,
};

use crate::design_system::{Header, Icons, MediaState, MessageView, PageCallbacks, PageView, Task, Theme};
use crate::form::SubmitRequest;
use crate::messaging::ReceivedMedia;
use crate::profiles::Profile;
use crate::items::{Action, Display, Item};
use crate::{
    ActionItem, Bumper, ContactInvitations, ContractWatch, Flow, ListWatch, NavFn, ProfileFeature, Value,
    Page, PageType, ValueItem, Watcher,
};
pub use crate::design_system::{MessageContent, SystemMessage, Sticker, StickerPack, Gif};
pub use crate::design_system::{Photo, Video, VideoClip};
pub use super::chat_room::{
    ChatRoom, ChatRoomAction, GroupDetails, MessageRequest, MessageRequestStatus, MessageRequests, ApprovedSend,
};
pub use super::notifications::{ContactNotificationState, RoomNotificationState, MessageNotifications};

pub use super::room_snapshot::{ArchivedChat, RoomView};

type SaveRequest = Pin<Box<dyn Future<Output = Result<Data, String>>>>;

/// Local send receipts survive conversation rebuilds without changing AIR storage.
#[derive(Clone, Debug, Default)]
pub struct MessageReceipts(Rc<RefCell<Vec<Pending<Option<Id>>>>>);
impl MessageReceipts {
    pub fn send(&self, room: &mut Instance<ChatRoom>, action: ChatRoomAction) {
        let receipt = room.send(action);
        if receipt.pending().is_some() {self.0.borrow_mut().push(receipt);}
    }

    pub fn find(&self, id: Id) -> Option<Pending<Option<Id>>> {
        self.0.borrow().iter().find(|receipt| *receipt.pending() == Some(id)).cloned()
    }
}
impl Watcher for MessageReceipts {
    type Output = ();
    async fn next(&mut self) -> Option<()> {
        let mut receipts = self.0.borrow().clone();
        if receipts.is_empty() {return None;}
        let mut waits = receipts.iter_mut().map(|receipt| Box::pin(receipt.next()))
            .collect::<FuturesUnordered<_>>();
        waits.next().await.map(|_| ())
    }
    fn get(&mut self, _: &mut Context) {
        self.0.borrow_mut().retain(|receipt| {
            drop(receipt.pending());
            receipt.try_confirmed().is_none()
        });
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub struct Message {
    pub body: MessageContent,
    pub author: Name,
    pub timestamp: u64,
    pub hidden_from: Vec<Name>,
    pub id: Id,
}

impl Message {
    pub fn details(
        &self, invitations: &ContactInvitations, ctx: &mut Context, room: Instance<ChatRoom>,
        pops: usize, receipt: Option<Pending<Option<Id>>>, features: Vec<ProfileFeature>,
    ) -> Page {
        let data = RoomView::new(ctx, &room);
        let allowed = data.visible(ctx.air.me())
            && MessageRequests::state(ctx, &data) == MessageRequestStatus::Accepted;
        let missing = data.is_left() && !data.messages(ctx.air.me()).any(|stored| stored.id == self.id);
        drop(data);
        if !allowed || missing {
            let target = (!allowed).then_some(self.id);
            return Page::messaging(ctx, invitations, room, target, features);
        }
        Page::Static(Box::new(self.page(invitations, ctx, room, pops, receipt, features)))
    }

    pub fn report_action(&self, ctx: &Context) -> Option<ActionItem> {
        if self.author == ctx.air.me() || matches!(self.body, MessageContent::System(_)) {return None;}
        let moderation = crate::Moderation::get(ctx)?;
        Some(moderation.action(self.author, crate::moderation::contracts::ReportKind::User, true))
    }

    pub fn open(
        &self, invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme,
        room: Instance<ChatRoom>, receipt: Option<Pending<Option<Id>>>, features: Vec<ProfileFeature>,
    ) {
        // A saved callback may outlive a decision changed on another device.
        if MessageRequests::state(ctx, &room.pending()) != MessageRequestStatus::Accepted {
            (Flow::new(vec![Page::messaging(ctx, invitations, room.clone(), None, features.clone())])
                .build(ctx, theme))(ctx, theme);
            return;
        }
        // A left group's copy stays available after later live deletions.
        let current = crate::messages::RoomView::new(ctx, &room);
        if !current.visible(ctx.air.me())
            || ((current.is_left() || self.author != ctx.air.me())
                && !current.messages(ctx.air.me()).any(|message| message.id == self.id)) {
            return;
        }
        drop(current);
        let info_room = room.clone();
        let info_message = self.clone();
        let info_receipt = receipt.clone();
        let info_invitations = invitations.clone();
        let info_features = features.clone();
        let header = Some((Icons::Info, Action::deferred_flow(
            move |ctx: &mut Context, _: &Theme| {
                Flow::new(vec![info_message.details(
                    &info_invitations, ctx, info_room.clone(),
                    2, info_receipt.clone(), info_features.clone(),
                )])
            },
        )));
        let page = match &self.body {
            MessageContent::Photo(photo) => {
                Page::Static(Box::new(PageType::photo(photo.clone(), header)))
            }
            MessageContent::Video(video) => {
                Page::Static(Box::new(PageType::video(video.clone(), header)))
            }
            _ => self.details(
                invitations, ctx, room.clone(), 1, receipt.clone(), features,
            ),
        };
        (Flow::new(vec![page]).build(ctx, theme))(ctx, theme);
    }

    pub fn current(&self, ctx: &Context, room: &Instance<ChatRoom>, receipt: Option<&Pending<Option<Id>>>) -> Option<Self> {
        let data = RoomView::new(ctx, room);
        let me = ctx.air.me();
        if !data.visible(me) {return None;}
        let id = match receipt.filter(|_| !data.is_left()) {
            Some(receipt) => receipt.try_confirmed().unwrap_or_else(|| *receipt.pending()),
            None => Some(self.id),
        }?;
        data.messages(me).find(|message| message.id == id).cloned()
    }

    pub fn to_view(
        &self, ctx: &mut Context, status: Option<String>, show_info: bool,
        on_click: impl FnMut(&mut Context, &Theme) + Clone + 'static,
    ) -> MessageView {
        let display_author = match &self.body {
            MessageContent::System(notice) => notice.member(),
            _ => self.author,
        };
        MessageView {
            id: self.id,
            body: self.body.clone(), timestamp: Timestamp::from_u64(self.timestamp),
            author: Profile::from_name(ctx, display_author).pending().visible(ctx).to_view(),
            status, show_info,
            obscured: false,
            checking: false,
            progress: None,
            on_click: Box::new(on_click),
        }
    }

    pub fn preview(&self, ctx: &mut Context, group: bool) -> String {
        self.preview_with(ctx.air.me(), group, |name| {
            Profile::from_name(ctx, name).pending().visible(ctx).username
        })
    }

    pub fn preview_with(&self, me: Name, group: bool, mut username: impl FnMut(Name) -> String) -> String {
        let text = match &self.body {
            MessageContent::System(notice) => {
                return notice.text_for(me, &username(notice.member()));
            }
            MessageContent::Text(text) => text.as_str(),
            MessageContent::Sticker(_) => "Sticker",
            MessageContent::Gif(_) => "GIF",
            MessageContent::Photo(_) => "Photo",
            MessageContent::Video(_) => "Video",
        };
        if self.author == me {format!("You: {text}")}
        else if group {format!("{}: {text}", username(self.author))}
        else {text.to_string()}
    }

    pub fn page(
        &self, invitations: &ContactInvitations, ctx: &Context,
        room: Instance<ChatRoom>, pops: usize, receipt: Option<Pending<Option<Id>>>, features: Vec<ProfileFeature>,
    ) -> PageType {
        let title = if self.author == ctx.air.me() {"Sent message"} else {"Received message"};
        let message = self.clone();
        let invitations = invitations.clone();
        let lifecycle = Box::new(move |ctx: &mut Context, theme: &Theme, _: Option<NavFn>, _: usize| -> PageCallbacks {
            let message = message.clone();
            let room = room.clone();
            let receipt = receipt.clone();
            let id = Uuid::new_v4();
            let content = message.body.clone();
            let share = (!matches!(content, MessageContent::Text(_) | MessageContent::System(_))).then(|| {
                ActionItem::new(Action::custom(move |ctx: &mut Context, _: &Theme| {
                    ctx.emit(SubmitRequest(id));
                }), "Share", Icons::Send)
            });
            let profile = Profile::from_name(ctx, message.author);
            let error = Rc::new(RefCell::new(None::<String>));
            let visible_error = error.clone();
            let render_theme = theme.clone();
            let invitations = invitations.clone();
            let features = features.clone();
            let watcher = (ContractWatch::new(room.clone()), ContractWatch::new(profile.clone()),
                MessageReceipt(receipt.clone()), ReceivedMedia::get(ctx));
            let render_room = room.clone();
            let (media_id, media_author) = (message.id, message.author);
            let update = move |ctx: &mut Context, page: &mut PageView, _: (Instance<ChatRoom>, Instance<Profile>, (), ())| {
                let room = &render_room;
                let receipt = receipt.as_ref();
                let data = RoomView::new(ctx, room);
                let left = data.is_left();
                let current = message.current(ctx, room, receipt);
                let mut items = if !data.visible(ctx.air.me()) || ((left || message.author != ctx.air.me()) && current.is_none()) {
                    vec![Item::Display(Display::instructions("This message is no longer available."))]
                } else {
                    let current_message = current.as_ref().unwrap_or(&message);
                    let obscured = ReceivedMedia::get(ctx).state(
                        ctx, current_message.author, current_message.id, &current_message.body,
                    ) != MediaState::Visible;
                    let confirmed = if left {
                        current_message.author != ctx.air.me() || data.confirmed_sent(room, ctx.air.me()).contains(&current_message.id)
                    } else {
                        room.confirmed().is_some_and(|room| room.messages(ctx.air.me())
                            .any(|stored| stored.id == current_message.id))
                    };
                    let is_mine = message.author == ctx.air.me();
                    let author = message.author;
                    let sender_name = if is_mine {"You".to_string()}
                        else {Profile::from_name(ctx, author).pending().visible(ctx).username};
                    let bubble = current_message.to_view(ctx, None, false, |_: &mut Context, _: &Theme| {});

                    let mut actions = Vec::new();
                    // A delete must reference a confirmed ID; optimistic IDs change on replay.
                    if !left && current.is_some() && confirmed && !matches!(message.body, MessageContent::System(_)) {
                        let current_message = message.clone();
                        let receipt = receipt.cloned();
                        let mut delete_room = room.clone();
                        let owner = ctx.air.me();
                        let deleted = Rc::new(Cell::new(false));
                        let delete = Action::custom(move |ctx: &mut Context, _: &Theme| {
                            if ctx.air.me() != owner || deleted.get() {return;}
                            if !delete_room.pending().members.contains(&owner) {return;}
                            let Some(current_message) = current_message.current(ctx, &delete_room, receipt.as_ref()) else {return;};
                            if !delete_room.confirmed().is_some_and(|room| room.messages(ctx.air.me())
                                .any(|stored| stored.id == current_message.id)) {return;}
                            deleted.set(true);
                            delete_room.send(ChatRoomAction::DeleteMessage(current_message));
                            // Close this confirmation before leaving the original message pages.
                            ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                                (0..pops).for_each(|_| ctx.emit(NavigationEvent::Pop));
                            }));
                        });
                        let confirmation = PageType::display(
                            "Delete message",
                            vec![Display::icon(Icons::Delete),
                                Display::confirmation_message("Are you sure you want to delete this message?")],
                            None, Bumper::double("Delete", delete, "Cancel", Action::None), Offset::Center,
                        );
                        actions.push(ActionItem::new(Action::flow(Flow::new(vec![
                            Page::Static(Box::new(confirmation)),
                        ])), "Delete", Icons::Delete));
                    }
                    let timestamp = Timestamp::from_u64(current_message.timestamp);
                    if !obscured {
                        if let Some(copy) = ActionItem::copy_message(ctx, &message.body) {actions.push(copy);}
                        if let Some(share) = share.clone() {actions.push(share);}
                    }
                    let invitations = invitations.clone();
                    let features = features.clone();
                    actions.push(ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                        let mut profile = Profile::from_name(ctx, author);
                        Flow::new(vec![Page::profile(&invitations, ctx, &mut profile, features.clone())])
                    }), "View profile", Icons::Profile));
                    if !is_mine && confirmed && !matches!(current_message.body, MessageContent::System(_))
                        && let Some(report) = current_message.report_action(ctx) {
                        actions.push(report);
                    }

                    let mut info = vec![ValueItem::new("Sender", &sender_name)];
                    if is_mine {
                        let status = match receipt.filter(|_| !left).map(Pending::try_confirmed) {
                            Some(Some(Some(_))) => "Sent",
                            Some(Some(None)) => "Status unavailable",
                            Some(None) => "Sending…",
                            None if confirmed => "Sent",
                            None if current.is_some() => "Sending…",
                            None => "Status unavailable",
                        };
                        info.push(ValueItem::new("Status", status));
                    }
                    info.extend([
                        ValueItem::new("Time sent", &timestamp.time()),
                        ValueItem::new("Date sent", &timestamp.date()),
                    ]);
                    vec![
                        Display::messages(vec![bubble], false),
                        Display::table("Info", info, Some(actions)),
                    ].into_iter().map(Item::Display).collect()
                };
                if let Some(error) = visible_error.borrow().as_deref() {
                    items.push(Item::Display(Display::instructions(error)));
                }
                let children = Item::collection(ctx, &render_theme, items, Offset::Start);
                page.content_mut().replace(ctx, children, true);
            };
            let render = update.clone();
            let on_create: ListenCallback<PageView> = Box::new(move |page, ctx| {
                page.watch(ctx, watcher, render);
            });
            let event_room = room.clone();
            let mut request = None;
            let on_event = Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
                if !matches!(event.downcast_ref::<SubmitRequest>(),
                    Some(SubmitRequest(target)) if *target == id) {
                    return false;
                }
                if ReceivedMedia::get(ctx).state(ctx, media_author, media_id, &content)
                    != MediaState::Visible {
                    return true;
                }
                let data = RoomView::new(ctx, &event_room);
                if !data.visible(ctx.air.me()) || ((data.is_left() || media_author != ctx.air.me())
                    && !data.messages(ctx.air.me()).any(|message| message.id == media_id)) {return true;}
                if request.is_some_and(|request| page.pending(request)) {return true;}
                let future: SaveRequest = match &content {
                    MessageContent::Photo(photo) => {
                        let photo = photo.clone();
                        Box::pin(async move {
                            Task::spawn(move || Data::encoded_media(photo.jpeg())).next().await.unwrap()
                        })
                    }
                    MessageContent::Sticker(sticker) => {
                        let image = sticker.image();
                        Box::pin(async move {Ok(Data::Image(image))})
                    }
                    MessageContent::Video(video) => {
                        let bytes = crate::messages::VideoClip::find(ctx, video.clip);
                        Box::pin(async move {
                            let bytes = bytes.ok_or(
                                "This video is still downloading. Try again when it finishes.",
                            )?;
                            Task::spawn(move || Data::encoded_media(&bytes)).next().await.unwrap()
                        })
                    }
                    MessageContent::Gif(gif) => {
                        let gifs = ptsd::media::Gifs::get(ctx);
                        let gif = gif.clone();
                        let bytes = async move {gifs.bytes(&gif).await};
                        Box::pin(async move {
                            let bytes = bytes.await?;
                            Task::spawn(move || Data::encoded_media(&bytes)).next().await.unwrap()
                        })
                    }
                    _ => return true,
                };
                let (error, update, profile, room) = (error.clone(), update.clone(), profile.clone(), room.clone());
                let shared = Cell::new(false);
                request = Some(page.spawn(future, move |ctx, page, result| {
                    *error.borrow_mut() = match result {
                        Ok(data) => {
                            if !shared.replace(true) {ctx.hardware.share(&data);}
                            None
                        }
                        Err(error) => Some(error),
                    };
                    update(ctx, page, (room.clone(), profile.clone(), (), ()));
                }));
                true
            });
            (Some(on_event), None, Some(on_create))
        });
        PageType::Content {
            header: Header::stack(title, None), items: vec![], offset: Offset::Start,
            bumper: Bumper::None, lifecycle: Some(lifecycle),
            identity: None, reveal_child: None, edge_to_edge: false,
        }
    }
}

/// Private, per-reader flags kept outside the shared message's binary schema.
/// Missing flags mean unread; a reader's own messages are always read.
#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct RoomReadState {
    pub room: Id,
    pub owner: Name,
    read: BTreeMap<Id, bool>,
}

impl Contract for RoomReadState {
    type Message = Vec<Id>;
    type Init = Id;
    type Result = ();

    fn id() -> Id {Id::hash("Orange.RoomReadState.v1")}
    fn init(room: Id, metadata: Metadata) -> Self {
        RoomReadState {room, owner: metadata.signer, read: BTreeMap::new()}
    }
    fn apply(&mut self, messages: Vec<Id>, metadata: Metadata) {
        if metadata.signer == self.owner {
            for id in messages {self.read.insert(id, true);}
        }
    }
}

impl RoomReadState {
    pub fn on_show(
        room: Instance<ChatRoom>, mut reads: Instance<RoomReadState>, received: Vec<Id>,
    ) -> Box<dyn ptsd::utils::Callback> {
        Box::new(move |ctx: &mut Context| {
            let data = room.pending();
            if !data.members.contains(&ctx.air.me())
                || MessageRequests::state(ctx, &data) != MessageRequestStatus::Accepted {return;}
            drop(data);
            let unread = {
                let reads = reads.pending();
                received.iter().copied().filter(|id| !reads.read_flag(*id)).collect::<Vec<_>>()
            };
            if !unread.is_empty() {reads.send(unread);}
        })
    }

    pub fn badge(air: &Air, hardware: &Hardware) -> Value<bool> {
        let me = air.me();
        let air = air.clone();
        let hardware = hardware.clone();
        Value::watch(
            (ListWatch::new(air.instances::<ChatRoom>()),
             ListWatch::new(air.instances::<RoomReadState>()),
             ListWatch::new(air.instances::<MessageRequest>())),
            async |watchers| {watchers.next().await;},
            move |(rooms, reads, decisions), _| {
                decisions.snapshot();
                let requests = MessageRequests::new(&air, &hardware);
                let reads = reads.snapshot().into_iter().filter_map(|instance| {
                    let read = instance.pending();
                    (read.owner == me).then(|| (read.room, read.clone()))
                }).collect::<BTreeMap<_, _>>();
                rooms.snapshot().iter().any(|instance| {
                    let room = instance.pending();
                    if !room.members.contains(&me) {return false;}
                    match requests.status(&room) {
                        MessageRequestStatus::Declined => false,
                        MessageRequestStatus::Pending => true,
                        MessageRequestStatus::Accepted => {
                            RoomReadState::unread(&room, me, reads.get(&instance.id())).next().is_some()
                        }
                    }
                })
            },
        )
    }

    pub fn open(ctx: &Context, room: Id) -> Instance<Self> {
        // AIR includes the creator in the location. Never share this instance
        // or enable notifications: reading must not notify the other members.
        let owner = ctx.air.me();
        ctx.air.instances::<RoomReadState>().list().into_values().find(|instance| {
            let state = instance.pending();
            state.room == room && state.owner == owner
        }).unwrap_or_else(|| ctx.air.instances::<RoomReadState>().create(room))
    }

    pub fn is_read(&self, message: &Message) -> bool {
        message.author == self.owner || self.read_flag(message.id)
    }

    pub fn read_flag(&self, id: Id) -> bool {self.read.get(&id).copied().unwrap_or(false)}

    pub fn unread<'a>(room: &'a ChatRoom, owner: Name, read: Option<&'a RoomReadState>) -> impl Iterator<Item = Id> + 'a {
        room.messages(owner).filter(move |message| {
            message.author != owner && read.is_none_or(|read| !read.is_read(message))
        }).map(|message| message.id)
    }
}

#[derive(Clone, Debug)]
struct MessageReceipt(Option<Pending<Option<Id>>>);
impl Watcher for MessageReceipt {
    type Output = ();
    async fn next(&mut self) -> Option<()> {
        let receipt = self.0.as_mut()?;
        if receipt.try_confirmed().is_some() {return None;}
        receipt.next().await;
        Some(())
    }
    fn get(&mut self, _: &mut Context) {
        if let Some(receipt) = &self.0 {drop(receipt.pending());}
    }
}
