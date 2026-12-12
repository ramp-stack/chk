use prism::{Context, air::{Air, Contract, Id, Instance, Metadata, Name}};
use prism::drawable::text::Align;
use prism::events::{DynEvent, WindowEvent};
use ptsd::layout::Offset;
use serde::{Deserialize, Serialize};

use std::{cell::{Cell, RefCell}, collections::{HashMap, HashSet}, rc::Rc, time::Duration};

use crate::blocking::Block;
use crate::design_system::{
    AvatarContent, AvatarIconStyle, Callback, Footer, Gif, Header, Icons,
    MessageBarEvent, MessageContent, PageCallbacks, PageView, Photo, SendEvent, Sticker, SystemMessage,
    TextInputEvent, TextSize, TextStyle, Theme, Video, VideoClip,
};
use crate::items::{Action, Display, Item};
use crate::profiles::{Profile, PublicProfile};
use crate::typing_ui::TypingPublisher;
use crate::{Bumper, ContactInvitations, Flow, Page, PageType};
use super::messages::{Message, MessageReceipts, RoomReadState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MessageRequestStatus {Pending, Accepted, Declined}

/// Private consent for a contact's DMs, independent of any particular room.
/// Never share this contract or enable its notifications.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MessageRequest {
    pub owner: Name,
    pub contact: Name,
    pub status: MessageRequestStatus,
}

impl Contract for MessageRequest {
    type Message = MessageRequestStatus;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("CHK.MessageRequest.v1")}
    fn init(contact: Name, metadata: Metadata) -> Self {
        MessageRequest {owner: metadata.signer, contact, status: MessageRequestStatus::Pending}
    }
    fn apply(&mut self, status: MessageRequestStatus, metadata: Metadata) {
        if metadata.signer == self.owner && status != MessageRequestStatus::Pending {
            self.status = status;
        }
    }
}

impl MessageRequest {
    pub fn find(air: &Air, contact: Name) -> Option<Instance<Self>> {
        let owner = air.me();
        air.instances::<Self>().list().into_values().find(|instance| {
            let request = instance.pending();
            request.owner == owner && request.contact == contact
        })
    }

    pub fn set(ctx: &Context, contact: Name, status: MessageRequestStatus) {
        if status == MessageRequestStatus::Pending || contact == ctx.air.me() {return;}
        let mut request = MessageRequest::find(&ctx.air, contact)
            .unwrap_or_else(|| ctx.air.instances::<Self>().create(contact));
        if request.pending().status != status {request.send(status);}
        for room in ctx.air.instances::<ChatRoom>().list().into_values() {
            if room.pending().direct_contact(ctx.air.me()) == Some(contact) {
                super::notifications::RoomNotificationState::apply_to(ctx, &room);
            }
        }
    }
}

/// One snapshot per list build, so checking each row does not reread all history.
pub struct MessageRequests {
    owner: Name,
    decisions: HashMap<Name, MessageRequestStatus>,
    known: HashSet<Name>,
}

impl MessageRequests {
    pub fn new(air: &Air, hardware: &prism::hardware::Hardware) -> Self {
        let owner = air.me();
        let decisions = air.instances::<MessageRequest>().list().into_values().filter_map(|instance| {
            let request = instance.pending();
            (request.owner == owner && request.status != MessageRequestStatus::Pending)
                .then_some((request.contact, request.status))
        }).collect();
        let mut known = HashSet::new();
        for instance in air.instances::<ChatRoom>().list().into_values() {
            let room = instance.pending();
            if room.is_group() {
                if !room.members.contains(&owner) {
                    known.extend(super::messages::LeftGroup::known(hardware, owner, instance.id()));
                    continue;
                }
                // A shared membership or membership notice is not a conversation.
                // Retained messages also recognize people who later left a group.
                let authors = room.messages.iter().filter(|message| {
                    !matches!(message.body, MessageContent::System(_))
                }).map(|message| message.author).collect::<HashSet<_>>();
                if authors.contains(&owner) {known.extend(authors);}
            } else if let Some(contact) = room.direct_contact(owner) {
                let initiated = room.members.first() == Some(&owner);
                let replied = room.messages.iter().any(|message| {
                    message.author == owner && !matches!(message.body, MessageContent::System(_))
                });
                if initiated || replied {known.insert(contact);}
            }
        }
        MessageRequests {owner, decisions, known}
    }

    pub fn status(&self, room: &ChatRoom) -> MessageRequestStatus {
        if room.is_group() {return MessageRequestStatus::Accepted;}
        let Some(contact) = room.direct_contact(self.owner) else {return MessageRequestStatus::Pending;};
        if contact == self.owner {return MessageRequestStatus::Accepted;}
        if let Some(status) = self.decisions.get(&contact) {return *status;}
        if self.known.contains(&contact) || room.members.first() == Some(&self.owner) {
            MessageRequestStatus::Accepted
        } else {MessageRequestStatus::Pending}
    }

    pub fn state(ctx: &Context, room: &ChatRoom) -> MessageRequestStatus {
        let air = &ctx.air;
        let owner = air.me();
        if room.is_group() {return MessageRequestStatus::Accepted;}
        let Some(contact) = room.direct_contact(owner) else {return MessageRequestStatus::Pending;};
        if contact == owner {return MessageRequestStatus::Accepted;}
        if let Some(request) = MessageRequest::find(air, contact) {
            let status = request.pending().status;
            if status != MessageRequestStatus::Pending {return status;}
        }
        // Sending and typing check this path often. Established DMs do not
        // need to rescan every other conversation on each composer event.
        if room.members.first() == Some(&owner) || room.messages.iter().any(|message| {
            message.author == owner && !matches!(message.body, MessageContent::System(_))
        }) {return MessageRequestStatus::Accepted;}
        MessageRequests::new(air, &ctx.hardware).status(room)
    }
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ChatRoomAction {
    Share(Name), SendMessage(String), SendSticker(Sticker), SendGif(Gif), SendPhoto(Photo),
    SendVideo(Video), DeleteMessage(Message),
    // Append variants: existing signed actions must keep their discriminants.
    CreateGroup, RenameGroup(String), SetGroupPhoto(AvatarContent), Leave,
    AddMember(Name), LeaveGroup,
    Announce {id: Id, text: String},
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupDetails {
    pub name: String,
    pub photo: AvatarContent,
}
impl Default for GroupDetails {
    fn default() -> Self {
        GroupDetails {
            name: "Group message".into(),
            photo: AvatarContent::icon(Icons::Group, AvatarIconStyle::Secondary),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChatRoom {
    pub members: Vec<Name>,
    messages: Vec<Message>,
    pub id: Id,
    group: Option<GroupDetails>,
}

impl Serialize for ChatRoom {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match &self.group {
            None => (&self.members, &self.messages, self.id).serialize(serializer),
            Some(details) => (Vec::<Name>::new(), GroupStorage::V1 {
                members: &self.members, messages: &self.messages, details,
            }, self.id).serialize(serializer),
        }
    }
}
impl<'de> Deserialize<'de> for ChatRoom {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_tuple(3, RoomVisitor)
    }
}

impl Contract for ChatRoom {
    type Message = ChatRoomAction;
    type Init = Id;
    type Result = Option<Id>;

    fn id() -> Id {Id::hash("ChatRoom")}

    fn init(init: Id, metadata: Metadata) -> Self {
        ChatRoom {members: vec![metadata.signer], messages: Vec::new(), id: init, group: None}
    }

    fn apply(&mut self, message: ChatRoomAction, metadata: Metadata) -> Option<Id> {
        if !self.members.contains(&metadata.signer) {return None;}
        match message {
            ChatRoomAction::Share(recipient) => {
                if !self.members.contains(&recipient) {self.members.push(recipient);}
            }
            ChatRoomAction::Announce {id, text} => {
                if !self.is_group() || text.trim().is_empty()
                    || self.messages.iter().any(|message| message.id == id) {return None;}
                self.messages.push(Message {
                    author: metadata.signer, timestamp: metadata.timestamp,
                    body: MessageContent::System(SystemMessage::Announcement {
                        author: metadata.signer, text,
                    }), id, hidden_from: Vec::new(),
                });
                return Some(id);
            }
            ChatRoomAction::SendMessage(message) => {
                return Some(self.append(MessageContent::Text(message), metadata));
            }
            ChatRoomAction::SendSticker(sticker) => {
                return Some(self.append(MessageContent::Sticker(sticker), metadata));
            }
            ChatRoomAction::SendGif(gif) => {return Some(self.append(MessageContent::Gif(gif), metadata));}
            ChatRoomAction::SendPhoto(photo) => {
                return Some(self.append(MessageContent::Photo(photo), metadata));
            }
            ChatRoomAction::SendVideo(video) => {
                return Some(self.append(MessageContent::Video(video), metadata));
            }
            ChatRoomAction::DeleteMessage(message) => {
                if let Some(i) = self.messages.iter().position(|stored| stored.id == message.id) {
                    let message = &mut self.messages[i];
                    if matches!(message.body, MessageContent::System(_)) {
                        return None;
                    }
                    if message.author == metadata.signer {
                        self.messages.remove(i);
                    } else if !message.hidden_from.contains(&metadata.signer) {
                        message.hidden_from.push(metadata.signer);
                    }
                }
            }
            ChatRoomAction::CreateGroup => {
                if self.members.len() == 1 && self.messages.is_empty() {
                    self.group.get_or_insert_with(GroupDetails::default);
                }
            }
            ChatRoomAction::RenameGroup(name) => {
                let name = name.trim();
                if self.is_group() && !name.is_empty() && name.chars().count() <= 80 {
                    self.group.get_or_insert_with(GroupDetails::default).name = name.into();
                }
            }
            ChatRoomAction::SetGroupPhoto(photo) => {
                if self.is_group() {
                    self.group.get_or_insert_with(GroupDetails::default).photo = photo;
                }
            }
            ChatRoomAction::Leave => {
                if self.is_group() {
                    self.group.get_or_insert_with(GroupDetails::default);
                    self.members.retain(|name| *name != metadata.signer);
                }
            }
            // New actions keep old Share/Leave replays unchanged. Membership
            // and its notice are one AIR update, not two separate notifications.
            ChatRoomAction::AddMember(recipient) => {
                if self.is_group() && !self.members.contains(&recipient) {
                    self.members.push(recipient);
                    self.append_system(SystemMessage::MemberAdded(recipient), metadata);
                }
            }
            ChatRoomAction::LeaveGroup => {
                if self.is_group() {
                    self.group.get_or_insert_with(GroupDetails::default);
                    self.members.retain(|name| *name != metadata.signer);
                    self.append_system(SystemMessage::MemberLeft(metadata.signer), metadata);
                }
            }
        }

        None
    }
}

impl ChatRoom {
    pub fn submit_message(invitations: ContactInvitations, recipients: crate::FormItem) -> Box<dyn crate::FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Messaging::get(ctx).restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            let Some(keys) = values.selection(&recipients).filter(|keys| !keys.is_empty())
                else {return crate::FormComplete::Stay;};
            let recipients = match ContactInvitations::selected_recipients(keys) {
                Ok(recipients) => recipients,
                Err(error) => return crate::FormComplete::Error(error.into()),
            };
            if recipients.iter().any(|name| Block::am_i_blocked(ctx, *name)) {
                return crate::FormComplete::Error("A selected user has blocked you.".into());
            }
            let room = ChatRoom::create(ctx, recipients);
            super::notifications::RoomNotificationState::apply_to(ctx, &room);
            crate::FormComplete::Replace(Page::messaging(&invitations, room, None))
        })
    }

    pub fn submit_members(mut room: Instance<ChatRoom>, members: crate::FormItem) -> Box<dyn crate::FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Messaging::get(ctx).restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            if !room.pending().members.contains(&ctx.air.me()) {
                return crate::FormComplete::Error("You are no longer a member of this group.".into());
            }
            let Some(keys) = values.selection(&members).filter(|keys| !keys.is_empty())
                else {return crate::FormComplete::Stay;};
            let names = match ContactInvitations::selected_recipients(keys) {
                Ok(names) => names,
                Err(error) => return crate::FormComplete::Error(error.into()),
            };
            if names.iter().any(|name| Block::am_i_blocked(ctx, *name)) {
                return crate::FormComplete::Error("A selected user has blocked you.".into());
            }
            ChatRoom::add_members(ctx, &mut room, names);
            crate::FormComplete::Action(Action::custom(|ctx: &mut Context, _: &Theme| {
                ctx.emit(ptsd::navigation::NavigationEvent::Pop);
            }))
        })
    }

    pub fn save_group(
        mut room: Instance<ChatRoom>, photo: crate::FormItem, name: crate::FormItem,
    ) -> Box<dyn crate::FormSubmit> {
        let mut saved = room.pending().group_details();
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Messaging::get(ctx).restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            if !room.pending().members.contains(&ctx.air.me()) {
                return crate::FormComplete::Error("You are no longer a member of this group.".into());
            }
            if let Some(photo) = values.avatar(&photo) && *photo != saved.photo {
                room.send(ChatRoomAction::SetGroupPhoto(photo.clone()));
                saved.photo = photo.clone();
            }
            if let Some(name) = values.text(&name) && name.trim() != saved.name {
                room.send(ChatRoomAction::RenameGroup(name.trim().to_owned()));
                saved.name = name.trim().to_owned();
            }
            crate::FormComplete::Continue
        })
    }

    pub fn can_message(&self, ctx: &mut Context) -> bool {
        let me = ctx.air.me();
        self.members.contains(&me)
            && MessageRequests::state(ctx, self) == MessageRequestStatus::Accepted
            && self.direct_contact(me).filter(|name| *name != me)
            .is_none_or(|name| !Block::did_i_block(ctx, name) && !Block::am_i_blocked(ctx, name))
    }

    pub fn request_page(ctx: &mut Context, room: &Instance<Self>) -> Option<PageType> {
        let owner = ctx.air.me();
        let data = room.pending();
        let contact = data.direct_contact(owner)?;
        if MessageRequests::state(ctx, &data) == MessageRequestStatus::Accepted {return None;}
        drop(data);

        let chosen = Rc::new(Cell::new(false));
        let accepted = chosen.clone();
        let accept_room = room.clone();
        let accept = Box::new(move |ctx: &mut Context, _: &Theme| {
            if ctx.air.me() != owner || accept_room.pending().direct_contact(owner) != Some(contact)
                || accepted.replace(true) {return;}
            MessageRequest::set(ctx, contact, MessageRequestStatus::Accepted);
        }) as Box<dyn Callback>;
        let decline_room = room.clone();
        let decline = Box::new(move |ctx: &mut Context, _: &Theme| {
            if ctx.air.me() != owner || decline_room.pending().direct_contact(owner) != Some(contact)
                || chosen.replace(true) {return;}
            MessageRequest::set(ctx, contact, MessageRequestStatus::Declined);
            // Keep the sender reachable from Contacts without granting DM consent.
            Profile::from_name(ctx, contact);
            ctx.emit(ptsd::navigation::NavigationEvent::Pop);
        }) as Box<dyn Callback>;
        let public = PublicProfile::from_name(ctx, contact);
        let (avatar, heading) = public.as_ref().map(|profile| {
            let profile = profile.pending();
            (profile.avatar.clone(), format!("You received a message request from {}", profile.username))
        }).unwrap_or_else(|| (
            AvatarContent::icon(Icons::Messages, AvatarIconStyle::Secondary),
            "You received a message request".into(),
        ));
        let items = vec![
            Item::Display(Display::avatar(
                avatar, crate::AvatarPurpose::None,
            )),
            Item::Display(Display::Text {
                text: heading, size: TextSize::Md,
                style: TextStyle::Heading, align: Align::Center,
            }),
            Item::Display(Display::Text {
                text: format!("AirName: {contact}"), size: TextSize::Sm,
                style: TextStyle::Secondary, align: Align::Center,
            }),
        ];
        Some(PageType::Content {
            header: Header::stack("Message request", None),
            items,
            offset: Offset::Center,
            bumper: Bumper::Footer(Footer::stack(Some("Accept"), accept, Some(("Decline".into(), decline)))),
            lifecycle: None,
            identity: Some(format!("message-request:{}", room.id())), reveal_child: None, edge_to_edge: false,
        })
    }

    pub fn direct_contact(&self, me: Name) -> Option<Name> {
        if self.is_group() || !self.members.contains(&me) {return None;}
        let contact = self.members.iter().copied().find(|name| *name != me).unwrap_or(me);
        self.members.iter().all(|name| *name == me || *name == contact).then_some(contact)
    }

    pub fn start_notifications(ctx: &Context) {
        ctx.air.start::<super::notifications::MessageNotifications>(());
    }

    pub fn find_direct(ctx: &Context, recipient: Name) -> Option<Instance<Self>> {
        let me = ctx.air.me();
        // Received and older DMs may have a different creator or init ID.
        ctx.air.instances::<Self>().list().into_values().filter(|instance| {
            let room = instance.pending();
            !room.is_group() && room.members.contains(&me) && room.members.contains(&recipient)
                && room.members.iter().all(|name| *name == me || *name == recipient)
        }).min_by_key(|instance| {
            // Prefer actual conversations over empty duplicates, with a
            // stable tie-breaker independent of HashMap iteration order.
            (instance.pending().messages.is_empty(), instance.id())
        })
    }

    pub fn create(ctx: &mut Context, mut recipients: Vec<Name>) -> Instance<ChatRoom> {
        let me = ctx.air.me();
        recipients.retain(|name| *name != me);
        recipients.sort_unstable();
        recipients.dedup();
        let rooms = ctx.air.instances::<ChatRoom>();
        let id = if recipients.len() <= 1 {
            let recipient = recipients.first().copied().unwrap_or(me);
            if let Some(room) = ChatRoom::find_direct(ctx, recipient) {return room;}
            Id::hash(&recipient)
        } else {
            Id::random()
        };

        let mut room = rooms.create(id);
        let group = recipients.len() > 1;
        if group {room.send(ChatRoomAction::CreateGroup);}

        for recipient in recipients {
            room.share(recipient);
            room.send(if group {ChatRoomAction::AddMember(recipient)}
                else {ChatRoomAction::Share(recipient)});
        }

        room
    }

    pub fn name(&self, ctx: &mut Context) -> String {
        if self.is_group() {return self.group_details().name;}

        let member = match self.members.len() == 1 {
            true => self.members[0],
            false => *self.members.iter().find(|p| **p != ctx.air.me()).unwrap(),
        };

        let profile = Profile::from_name(ctx, member);
        let username = &profile.pending().visible(ctx).username;

        match member == ctx.air.me() {
            true => format!("{username} (You)"), false => username.to_string(),
        }
    }

    pub fn messages(&self, me: Name) -> impl DoubleEndedIterator<Item = &Message> {
        self.messages.iter().filter(move |m| !m.hidden_from.contains(&me))
    }

    pub fn is_group(&self) -> bool {self.group.is_some() || self.members.len() > 2}

    pub fn group_details(&self) -> GroupDetails {self.group.clone().unwrap_or_default()}

    pub fn add_members(ctx: &mut Context, room: &mut Instance<Self>, recipients: Vec<Name>) {
        let current = room.pending();
        if !current.is_group() || !current.members.contains(&ctx.air.me()) {return;}
        let mut recipients: Vec<_> = recipients.into_iter()
            .filter(|name| !current.members.contains(name)).collect();
        recipients.sort_unstable();
        recipients.dedup();
        // Video attachments use separate AIR instances; invitees need those too.
        let videos: Vec<_> = current.messages.iter().filter_map(|message| {
            if let MessageContent::Video(video) = &message.body {Some(video.clone())} else {None}
        }).collect();
        drop(current);
        let clips = if videos.is_empty() {Vec::new()} else {
            ctx.air.instances::<VideoClip>().list().into_values().filter(|clip| {
                videos.iter().any(|video| video.clip == clip.pending().id)
            }).collect()
        };
        for recipient in recipients {
            room.send(ChatRoomAction::AddMember(recipient));
            room.share(recipient);
            for clip in &clips {clip.share(recipient);}
        }
    }

    pub fn append(&mut self, body: MessageContent, metadata: Metadata) -> Id {
        let id = Id::hash(&(metadata.signer, metadata.timestamp));
        self.messages.push(Message {
            author: metadata.signer, timestamp: metadata.timestamp, body, id,
            hidden_from: Vec::new(),
        });
        id
    }

    pub fn append_system(&mut self, notice: SystemMessage, metadata: Metadata) {
        let id = Id::hash(&(
            "GroupNotice.v1", self.id, metadata.signer, metadata.timestamp,
            &notice, self.messages.len(),
        ));
        self.messages.push(Message {
            author: metadata.signer, timestamp: metadata.timestamp,
            body: MessageContent::System(notice), id, hidden_from: Vec::new(),
        });
    }

    pub fn page(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme,
        room: Instance<ChatRoom>, target: Option<Id>, receipts: MessageReceipts,
    ) -> PageType {
        // Do not create previews, readers, media checks, typing or a composer
        // until the recipient has chosen to open this conversation.
        if let Some(request) = ChatRoom::request_page(ctx, &room) {return request;}
        let my_name = ctx.air.me();
        // Read pending first so confirmation between snapshots cannot label a
        // newly confirmed message as still sending.
        let room_data = crate::messages::LeftGroup::view(ctx, &room);
        if !room_data.visible(my_name) {
            return PageType::display("Group message", vec![], None,
                Bumper::Footer(Footer::Alert {notice: "You left this group.".into(), action: None}),
                Offset::End);
        }
        let sent = room_data.confirmed_sent(&room, my_name);
        let is_group = room_data.is_group();
        let has_left = !room.pending().members.contains(&my_name);
        let reads = RoomReadState::open(ctx, room.id());
        let messages: Vec<Message> = room_data.messages(my_name).cloned().collect();
        let received: Vec<Id> = messages.iter().filter(|message| message.author != my_name)
            .map(|message| message.id).collect();

        let mut profiles = room_data.members.clone().into_iter()
            .map(|name| Profile::from_name(ctx, name))
            .filter(|profile| profile.pending().name != Some(my_name)).collect::<Vec<_>>();
        let did_i_block = if !is_group && profiles.len() == 1 {
            let profile = profiles[0].pending().visible(ctx);
            Block::did_i_block(ctx, profile.name.unwrap()).then_some(profile.username.to_string())
        } else {None};
        let am_i_blocked = if !is_group && profiles.len() == 1 {
            let profile = profiles[0].pending().visible(ctx);
            Block::am_i_blocked(ctx, profile.name.unwrap()).then_some(profile.username.to_string())
        } else {None};
        let restriction = crate::Messaging::get(ctx).restriction(ctx);
        let restriction_action = restriction.as_ref().filter(|_| !has_left).map(|_| (
            "View details".into(), crate::Messaging::get(ctx).restriction_action().get(),
        ));
        let is_blocked = restriction.is_some() || has_left || did_i_block.is_some() || am_i_blocked.is_some();
        let display_profiles = profiles.iter_mut()
            .map(|profile| profile.pending().visible(ctx).to_view()).collect();

        let info_room = room.clone();
        let info_invitations = invitations.clone();
        let info = Some(Box::new(move |ctx: &mut Context, theme: &Theme| {
            let page = Page::chat_info(&info_invitations, info_room.clone());
            (Flow::new(vec![page]).build(ctx, theme))(ctx, theme);
        }) as Box<dyn Callback>);
        let title = room_data.name(ctx);
        let avatar = is_group.then(|| room_data.group_details().photo);
        let notice = if has_left {Some("You left this group.".to_string())}
            else if restriction.is_some() {restriction}
            else if let Some(username) = am_i_blocked {Some(format!("{} blocked you.", username))}
            else {did_i_block.map(|username| format!("You blocked {}.", username))};
        drop(room_data);

        let mut groups: Vec<Vec<Message>> = Vec::new();
        for (index, message) in messages.into_iter().enumerate() {
            if groups.last().and_then(|group| group.last()).is_some_and(|last| {
                !index.is_multiple_of(20)
                    && Some(last.id) != target && Some(message.id) != target
                    && !matches!(last.body, MessageContent::System(_))
                    && !matches!(message.body, MessageContent::System(_))
                    && last.author == message.author
                    && last.timestamp.abs_diff(message.timestamp) / 1_000_000_000 <= 60
            }) {groups.last_mut().unwrap().push(message);}
            else {groups.push(vec![message]);}
        }
        let target_index = target.and_then(|target| groups.iter()
            .position(|group| group.iter().any(|message| message.id == target)));
        let mut items: Vec<Item> = groups.into_iter().map(|messages| {
            // Keep groups stable while sending. Show Sent only after the whole
            // group is confirmed; detailed pending status lives in message info.
            let status = messages.last().filter(|message| message.author == my_name
                && !matches!(message.body, MessageContent::System(_))
                && messages.iter().all(|message| sent.contains(&message.id)))
                .map(|_| "Sent".to_string());
            let count = messages.len();
            let room = room.clone();
            let receipts = receipts.clone();
            let invitations = invitations.clone();
            let content = Box::new(move |ctx: &mut Context, _: &Theme, range: std::ops::Range<usize>| {
                let rendered = messages[range].iter().map(|message| {
                    let room = room.clone();
                    let tapped = message.clone();
                    let receipt = receipts.find(message.id);
                    let invitations = invitations.clone();
                    message.to_view(ctx, status.clone(), true, move |ctx: &mut Context, theme: &Theme| {
                        tapped.open(&invitations, ctx, theme, room.clone(), receipt.clone());
                    })
                }).collect();
                vec![Display::messages(rendered, is_group)]
            });
            Item::Display(Display::Deferred {count, content})
        }).collect();
        if !is_blocked {items.push(Item::Display(Display::Typing {room: room.clone()}));}
        let header = Header::messaging(title, display_profiles, avatar, 1, info);
        let approved = ApprovedSend::get(ctx, room.id());
        let footer = match notice {
            Some(notice) => Footer::Alert {notice, action: restriction_action},
            None => Footer::input("Message...",
                ApprovedSend::send_text(ctx, room.clone(), receipts.clone(), approved.clone()),
                |_: &mut Context, value: &mut String| value.is_empty()),
        };
        let identity = Some(room.id().to_string());
        let lifecycle = Box::new(move |ctx: &mut Context, theme: &Theme, _: Option<crate::NavFn>, _: usize| -> PageCallbacks {
            let on_show = RoomReadState::on_show(room.clone(), reads.clone(), received.clone());

            let on_event = ApprovedSend::events(ctx, theme, room.clone(), receipts.clone(), approved.clone());
            (Some(on_event), Some(on_show), None)
        });
        PageType::Content {
            header, items, offset: Offset::End, bumper: Bumper::Footer(footer),
            lifecycle: Some(lifecycle), identity,
            reveal_child: target_index, edge_to_edge: false,
        }
    }
}

#[derive(Debug, Default)]
pub struct ApprovedSend {
    text: Option<String>,
    attachments: Vec<SendEvent>,
    checking: Option<uuid::Uuid>,
    typing: TypingPublisher,
}

impl ApprovedSend {
    pub fn get(ctx: &Context, room: Id) -> Rc<RefCell<ApprovedSend>> {
        crate::Messaging::get(ctx).send_state(ctx.air.me(), room)
    }

    pub fn send_text(
        ctx: &Context, mut room: Instance<ChatRoom>, receipts: MessageReceipts,
        approved: Rc<RefCell<ApprovedSend>>,
    ) -> impl crate::design_system::SendFn {
        let policy = crate::Messaging::get(ctx);
        move |ctx: &mut Context, value: &mut String| {
            if !value.is_empty() && policy.restriction(ctx).is_none()
                && room.pending().can_message(ctx)
                && (!policy.enabled() || approved.borrow_mut().text(value)) {
                receipts.send(&mut room, ChatRoomAction::SendMessage(value.to_string()));
            }
        }
    }

    pub fn events(
        ctx: &mut Context, theme: &Theme, mut room: Instance<ChatRoom>,
        receipts: MessageReceipts, approved: Rc<RefCell<ApprovedSend>>,
    ) -> Box<dyn crate::design_system::PageEvent> {
        let event_theme = theme.clone();
        let policy = crate::Messaging::get(ctx);
        if policy.restriction(ctx).is_some() || !room.pending().can_message(ctx) {
            approved.borrow_mut().typing.stop();
        }
        Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if matches!(event.downcast_ref::<WindowEvent>(), Some(WindowEvent::Focused(false)))
                || matches!(event.downcast_ref::<ptsd::events::TextInput>(),
                    Some(ptsd::events::TextInput::Focused(false))) {
                approved.borrow_mut().typing.stop();
            }
            let text = event.downcast_ref::<TextInputEvent>();
            let send = event.downcast_ref::<SendEvent>();
            let capture = event.downcast_ref::<MessageBarEvent>() == Some(&MessageBarEvent::Capture);
            if text.is_none() && send.is_none() && !capture {return false;}
            let allowed = policy.restriction(ctx).is_none() && room.pending().can_message(ctx);
            if policy.enabled() && let Some(TextInputEvent::Submit {id}) = text {
                let Some((field, _)) = page.composer_state() else {return true;};
                if *id != field {return false;}
                approved.borrow_mut().typing.stop();
                if approved.borrow().checking.is_some_and(|task| page.pending(task)) {return true;}
                if !allowed {
                    page.composer_error(ctx, Some(policy.restriction(ctx)
                        .unwrap_or_else(|| "You cannot send messages in this conversation.".into())));
                    return true;
                }
                let Some(draft) = page.composer_draft() else {return true;};
                if draft.preparing || (draft.text.is_empty() && draft.attachments.is_empty()) {return true;}
                page.composer_error(ctx, None);
                let check = policy.check(ctx, draft.text.clone(),
                    draft.attachments.iter().map(|(_, media)| media.clone()).collect());
                let (policy, room, complete_state) = (policy.clone(), room.clone(), approved.clone());
                let owner = ctx.air.me();
                let delivered = Cell::new(false);
                let complete = move |ctx: &mut Context, page: &mut PageView, result: Result<(), String>| {
                    page.composer_pending(ctx, false);
                    if delivered.get() || ctx.air.me() != owner || !page.focused() {return;}
                    complete_state.borrow_mut().checking = None;
                    if let Some(reason) = policy.restriction(ctx) {
                        page.composer_error(ctx, Some(reason));
                        return;
                    }
                    if !room.pending().can_message(ctx) {
                        page.composer_error(ctx, Some("You cannot send messages in this conversation.".into()));
                        return;
                    }
                    if let Err(error) = result {page.composer_error(ctx, Some(error)); return;}
                    complete_state.borrow_mut().approve(&draft);
                    if page.composer_commit(ctx, &draft) {
                        delivered.set(true);
                    } else {
                        complete_state.borrow_mut().clear();
                        page.composer_error(ctx, Some("Your message changed while it was being checked. Press Send to check it again.".into()));
                    }
                };
                page.composer_pending(ctx, true);
                approved.borrow_mut().checking = Some(page.spawn(check, complete));
                return true;
            }
            if let Some(text) = text && let Some((field, focused)) = page.composer_state() {
                match text {
                    TextInputEvent::Changed {id, value} if *id == field => {
                        if page.focused() && allowed && focused {
                            approved.borrow_mut().typing.edit(ctx, &room, !value.is_empty());
                            let typing = approved.clone();
                            page.after(Duration::from_secs(3), move |_: &mut Context| {
                                typing.borrow_mut().typing.stop();
                            });
                        } else {approved.borrow_mut().typing.stop();}
                    }
                    TextInputEvent::Submit {id} if *id == field => approved.borrow_mut().typing.stop(),
                    _ => {}
                }
            }
            if capture {
                approved.borrow_mut().typing.stop();
                if !allowed {return true;}
                let camera = PageType::camera(|ctx: &mut Context, photo: Photo| {
                    ctx.emit(ptsd::navigation::NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                        ctx.emit(crate::design_system::AttachmentEvent(SendEvent::Photo(photo.clone())));
                    }));
                });
                (Flow::new(vec![Page::Static(Box::new(camera))]).build(ctx, &event_theme))(
                    ctx, &event_theme,
                );
                return true;
            }
            if let Some(send) = send {
                approved.borrow_mut().typing.stop();
                if !allowed {return true;}
                if policy.enabled() && !approved.borrow_mut().attachment(send) {return true;}
                match send {
                    SendEvent::Sticker(sticker) => {
                        receipts.send(&mut room, ChatRoomAction::SendSticker(sticker.clone()));
                    }
                    SendEvent::Gif(gif) => {receipts.send(&mut room, ChatRoomAction::SendGif(gif.clone()));}
                    SendEvent::Photo(photo) => {receipts.send(&mut room, ChatRoomAction::SendPhoto(photo.clone()));}
                    SendEvent::Video(video) => {
                        let members = room.pending().members.clone();
                        let video = video.share(ctx, &members);
                        receipts.send(&mut room, ChatRoomAction::SendVideo(video));
                    }
                }
            }
            false
        })
    }

    pub fn clear(&mut self) {
        self.text = None;
        self.attachments.clear();
    }

    pub fn approve(&mut self, draft: &crate::ComposerDraft) {
        self.text = (!draft.text.is_empty()).then(|| draft.text.clone());
        self.attachments = draft.attachments.iter().map(|(_, media)| media.clone()).collect();
    }
    pub fn text(&mut self, text: &str) -> bool {
        if self.text.as_deref() == Some(text) {self.text = None; true} else {false}
    }
    pub fn attachment(&mut self, media: &SendEvent) -> bool {
        let Some(index) = self.attachments.iter().position(|allowed| match (allowed, media) {
            (SendEvent::Photo(a), SendEvent::Photo(b)) => a == b,
            (SendEvent::Sticker(a), SendEvent::Sticker(b)) => a == b,
            (SendEvent::Gif(a), SendEvent::Gif(b)) => a == b,
            (SendEvent::Video(a), SendEvent::Video(b)) => a.mp4 == b.mp4 && a.poster == b.poster && a.duration == b.duration,
            _ => false,
        }) else {return false;};
        self.attachments.remove(index);
        true
    }
}

impl Drop for ApprovedSend {
    fn drop(&mut self) {self.typing.stop();}
}

// Old rooms are (members, messages, id), nested inside AIR's cached instances.
// An empty first vector was impossible in the old schema (the creator never
// left). Reserve it as a version marker, without reading past an old room into
// the surrounding cache. Ordinary DMs retain their exact existing encoding.
#[derive(Serialize, Deserialize)]
enum GroupStorage<M, T, D> {
    V1 {members: M, messages: T, details: D},
}

struct RoomVisitor;
impl<'de> serde::de::Visitor<'de> for RoomVisitor {
    type Value = ChatRoom;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {f.write_str("a chat room")}
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<ChatRoom, A::Error> {
        let members: Vec<Name> = seq.next_element()?
            .ok_or_else(|| serde::de::Error::invalid_length(0, &self))?;
        let (members, messages, group) = if members.is_empty() {
            let GroupStorage::V1 {members, messages, details} = seq
                .next_element::<GroupStorage<Vec<Name>, Vec<Message>, GroupDetails>>()?
                .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
            (members, messages, Some(details))
        } else {
            let messages = seq.next_element()?
                .ok_or_else(|| serde::de::Error::invalid_length(1, &self))?;
            (members, messages, None)
        };
        let id = seq.next_element()?.ok_or_else(|| serde::de::Error::invalid_length(2, &self))?;
        Ok(ChatRoom {members, messages, id, group})
    }
}
