use air::{Contract, Id, Metadata, Name, live::{Air, Instance}};
use serde::{Deserialize, Serialize};
use serde_with::serde_as;

use std::{cmp::Reverse, collections::BTreeSet, rc::Rc};

use crate::{
    Action, Activity, Attachment, Context, Data, Hardware, Image, ListItem, RgbaImage, Value,
    archived_chat::{ArchivedChat, RoomView},
    media::{Gif, MessageContent, Photo, Sticker, SystemMessage},
    profile::{Profile, PublicProfile},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub struct Message {
    pub body: MessageContent,
    pub author: Name,
    pub timestamp: u64,
    pub hidden_from: Vec<Name>,
    pub id: Id,
}


#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct RoomReadState {
    pub room: Id,
    pub owner: Name,
    pub read: BTreeSet<Id>,
}

impl Contract for RoomReadState {
    type Message = Vec<Id>;
    type Init = Id;
    type Result = ();

    fn id() -> Id {Id::hash("Orange.RoomReadState.v1")}
    fn init(room: Id, metadata: Metadata) -> Self {
        RoomReadState {room, owner: metadata.signer, read: BTreeSet::new()}
    }
    fn apply(&mut self, messages: Vec<Id>, metadata: Metadata) {
        if metadata.signer == self.owner {
            self.read.extend(messages);
        }
    }
}


#[serde_as]
#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ChatRoomAction {
    Send(Id, MessageContent), DeleteMessage(Id),
    CreateGroup, RenameGroup(String), SetGroupPhoto(#[serde_as(as = "Option<Attachment>")] Option<RgbaImage>),
    AddMember(Name), LeaveGroup,
    Announce {id: Id, text: String},
    Respond(bool),
    Typing(bool),
}

#[serde_as]
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupDetails {
    pub name: String,
    #[serde_as(as = "Option<Attachment>")]
    pub photo: Option<RgbaImage>,
}
impl Default for GroupDetails {
    fn default() -> Self {
        GroupDetails {
            name: "Group message".into(),
            photo: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatRoom {
    pub members: Vec<Name>,
    pub typing: Vec<Name>,
    pub messages: Vec<Message>,
    pub id: Id,
    pub group: Option<GroupDetails>,
    accepted: Option<bool>,
}

impl Contract for ChatRoom {
    type Message = ChatRoomAction;
    type Init = Id;
    type Result = Option<Id>;

    fn id() -> Id {Id::hash("ChatRoom")}

    fn init(init: Id, metadata: Metadata) -> Self {
        ChatRoom {
            members: vec![metadata.signer], typing: vec![], messages: vec![],
            id: init, group: None, accepted: None,
        }
    }

    fn apply(&mut self, message: ChatRoomAction, metadata: Metadata) -> Option<Id> {
        if !self.members.contains(&metadata.signer) {return None;}
        match message {
            ChatRoomAction::Typing(active) => {
                self.typing.retain(|name| *name != metadata.signer);
                if active && self.acceptance(metadata.signer) == Some(true) {
                    self.typing.push(metadata.signer);
                    self.typing.sort_unstable();
                }
            }
            ChatRoomAction::Respond(accepted) => {
                if self.group.is_none() && self.members.len() == 2
                    && self.members[1] == metadata.signer {
                    self.accepted = Some(accepted);
                    if !accepted {self.typing.clear();}
                }
            }
            ChatRoomAction::Announce {id, text} => {
                if self.group.is_none() || text.trim().is_empty()
                    || self.messages.iter().any(|message| message.id == id) {return None;}
                self.messages.push(Message {
                    author: metadata.signer, timestamp: metadata.timestamp,
                    body: MessageContent::System(SystemMessage::Announcement {
                        author: metadata.signer, text,
                    }), id, hidden_from: Vec::new(),
                });
                return Some(id);
            }
            ChatRoomAction::Send(_, ref body) if body.notice().is_some() => return None,
            ChatRoomAction::Send(id, body) => {
                let id = Id::hash(&(metadata.signer, id));
                self.typing.retain(|name| *name != metadata.signer);
                self.messages.push(Message {
                    author: metadata.signer, timestamp: metadata.timestamp, body, id,
                    hidden_from: Vec::new(),
                });
                return Some(id);
            }
            ChatRoomAction::DeleteMessage(id) => {
                if let Some(i) = self.messages.iter().position(|stored| stored.id == id) {
                    let message = &mut self.messages[i];
                    if message.body.notice().is_some() {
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
                if let Some(group) = &mut self.group && !name.is_empty() && name.chars().count() <= 80 {
                    group.name = name.into();
                }
            }
            ChatRoomAction::SetGroupPhoto(photo) => {
                if let Some(group) = &mut self.group {group.photo = photo;}
            }
            ChatRoomAction::AddMember(recipient) => {
                let group = self.group.is_some();
                if (group || self.members.len() == 1) && !self.members.contains(&recipient) {
                    self.members.push(recipient);
                    if group {self.append_system(SystemMessage::MemberAdded(recipient), metadata);}
                }
            }
            ChatRoomAction::LeaveGroup => {
                if self.group.is_some() {
                    self.members.retain(|name| *name != metadata.signer);
                    self.typing.retain(|name| *name != metadata.signer);
                    self.append_system(SystemMessage::MemberLeft(metadata.signer), metadata);
                }
            }
        }

        None
    }
}


impl ChatRoom {
    pub fn acceptance(&self, owner: Name) -> Option<bool> {
        if self.group.is_some() || self.members.first() == Some(&owner) {return Some(true);}
        self.accepted
    }

    pub fn direct_contact(&self, me: Name) -> Option<Name> {
        if self.group.is_some() || !self.members.contains(&me) {return None;}
        let contact = self.members.iter().copied().find(|name| *name != me).unwrap_or(me);
        self.members.iter().all(|name| *name == me || *name == contact).then_some(contact)
    }

    pub fn messages(&self, me: Name) -> impl DoubleEndedIterator<Item = &Message> {
        self.messages.iter().filter(move |m| !m.hidden_from.contains(&me))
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
}

impl ChatRoom {
    pub fn find_direct(
        air: &Air, recipient: Name,
    ) -> Option<Instance<ChatRoom>> {
        let me = air.me();
        air.instances::<ChatRoom>().list().into_values().filter(|instance| {
            let room = instance.pending();
            room.group.is_none() && room.members.contains(&me) && room.members.contains(&recipient)
                && room.members.iter().all(|name| *name == me || *name == recipient)
        }).min_by_key(|instance| (instance.pending().messages.is_empty(), instance.id()))
    }

    pub fn create(
        air: &Air, mut recipients: Vec<Name>,
    ) -> Instance<ChatRoom> {
        let me = air.me();
        recipients.retain(|name| *name != me);
        recipients.sort_unstable();
        recipients.dedup();
        let id = if recipients.len() <= 1 {
            let recipient = recipients.first().copied().unwrap_or(me);
            if let Some(room) = ChatRoom::find_direct(air, recipient) {return room;}
            Id::hash(&recipient)
        } else {Id::random()};
        let room = air.instances::<ChatRoom>().create(id);
        room.notify(true);
        if recipients.len() > 1 {room.clone().send(ChatRoomAction::CreateGroup);}
        let public = air.instances::<crate::profile::PublicProfile>().list().into_values().find(|profile| {
            let profile = profile.pending();
            profile.name == me && profile.initialized
        });
        for recipient in recipients {
            if let Some(profile) = &public {profile.share(recipient);}
            room.share(recipient);
            room.clone().send(ChatRoomAction::AddMember(recipient));
        }
        room
    }
}

impl Message {
    pub fn preview_with(&self, me: Name, group: bool, mut username: impl FnMut(Name) -> String) -> String {
        if let Some(notice) = self.body.notice() {return notice.text_for(me, &username(notice.member()));}
        let text = self.body.summary();
        if self.author == me {format!("You: {text}")}
        else if group {format!("{}: {text}", username(self.author))}
        else {text.to_string()}
    }

    pub fn excerpt(
        &self, me: Name, group: bool, username: impl FnMut(Name) -> String, terms: &[&str],
    ) -> Option<String> {
        let preview = self.preview_with(me, group, username);
        let lowercase = preview.to_lowercase();
        if !terms.iter().all(|term| lowercase.contains(term)) {return None;}
        let text = preview.split_whitespace().collect::<Vec<_>>().join(" ");
        let lowercase = text.to_lowercase();
        let matched = terms.iter().filter_map(|term| lowercase.find(term)).min().unwrap_or(0);
        // Lowercasing can expand a Unicode character, so translate the match
        // back to a character offset before cutting the original text.
        let mut bytes = 0;
        let characters = text.chars().collect::<Vec<_>>();
        let start = text.chars().take_while(|character| {
            bytes += character.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= matched
        }).count().saturating_sub(16);
        let end = (start + 100).min(characters.len());
        Some(format!("{}{}{}", if start > 0 {"…"} else {""},
            characters[start..end].iter().collect::<String>(),
            if end < characters.len() {"…"} else {""}))
    }
    pub fn can_report(&self, viewer: Name) -> bool {self.author != viewer && self.body.notice().is_none()}
    pub fn text(&self) -> &str {
        match &self.body {
            MessageContent::Gif(gif) => &gif.url,
            _ => self.body.summary(),
        }
    }
    pub fn copy_action(&self) -> Option<Action> {
        match &self.body {
            MessageContent::Text(text) => Some(Action::copy_text(text.clone())),
            MessageContent::Photo(photo) => photo.to_image().ok().map(Action::copy_image),
            MessageContent::Sticker(sticker) => {
                Some(Action::copy_image(Attachment::to_image(&sticker.image)))
            }
            MessageContent::Gif(gif) => Some(Action::copy_text(gif.url.clone())),
            MessageContent::Video(_) | MessageContent::System(_) => None,
        }
    }
    pub fn share_action(&self) -> Option<Action> {
        match &self.body {
            MessageContent::Text(text) => Some(Action::share_text(text.clone())),
            MessageContent::Photo(photo) => photo.to_image().ok().map(Action::share_image),
            MessageContent::Sticker(sticker) => {
                Some(Action::share_image(Attachment::to_image(&sticker.image)))
            }
            MessageContent::Gif(gif) => Some(Action::share_text(gif.url.clone())),
            MessageContent::Video(_) | MessageContent::System(_) => None,
        }
    }
}

impl RoomReadState {
    pub fn for_room(air: &Air, room: Id) -> Instance<RoomReadState> {
        air.instances::<RoomReadState>().list().into_values().find(|instance| {
            let state = instance.pending();
            state.room == room && state.owner == air.me()
        }).unwrap_or_else(|| air.instances::<RoomReadState>().create(room))
    }
    pub fn unread<'a>(
        room: &'a ChatRoom, owner: Name, read: Option<&'a RoomReadState>,
    ) -> impl Iterator<Item = Id> + 'a {
        room.messages(owner).filter(move |message| {
            (message.author != owner || matches!(message.body.notice(), Some(SystemMessage::Announcement {..})))
                && read.is_none_or(|read| !read.read.contains(&message.id))
        }).map(|message| message.id)
    }
    pub fn has_unread(room: &ChatRoom, owner: Name, read: Option<&RoomReadState>) -> bool {
        room.members.contains(&owner) && match room.acceptance(owner) {
            Some(false) => false, None => true,
            Some(true) => RoomReadState::unread(room, owner, read).next().is_some(),
        }
    }
}

impl ChatRoom {
    pub fn can_send(&self, air: &Air) -> bool {
        let me = air.me();
        self.members.contains(&me) && self.acceptance(me) == Some(true)
            && self.direct_contact(me).filter(|name| *name != me).is_none_or(|name| {
                !crate::profile::Block::blocked(air, me, name)
                    && !crate::profile::Block::blocked(air, name, me)
            })
    }
    pub fn title(&self, owner: Name, mut username: impl FnMut(Name) -> String) -> String {
        if let Some(group) = &self.group {return group.name.clone();}
        let member = if self.members.len() == 1 {self.members[0]} else {
            *self.members.iter().find(|name| **name != owner).unwrap()
        };
        if member == owner {format!("{} (You)", username(member))} else {username(member)}
    }
    pub fn received(&self, owner: Name) -> impl Iterator<Item = Id> + '_ {
        self.messages(owner).filter(move |message| message.author != owner
            || matches!(message.body.notice(), Some(SystemMessage::Announcement {..})))
            .map(|message| message.id)
    }
    pub fn open(air: &Air, hardware: &Hardware, id: Id) -> Option<Room> {
        air.instances::<ChatRoom>().list().into_values().find(|item| item.id() == id).map(|instance| {
            let archive = ArchivedChat::load(air, id, hardware);
            Room {air: air.clone(), instance, archive}
        })
    }
    pub fn get(ctx: &Context, id: Id) -> Room {
        ChatRoom::open(&ctx.air(), &ctx.hardware, id).unwrap()
    }
    pub fn save(ctx: &Context, id: Id, values: &[Value]) -> Result<(), String> {
        ChatRoom::open(&ctx.air(), &ctx.hardware, id)
            .ok_or_else(|| "Chat room not found.".to_string())?
            .save_group(values)
    }
    pub fn list(air: &Air, hardware: &Hardware) -> Vec<Room> {
        let mut rooms = air.instances::<ChatRoom>().list().into_values().filter_map(|instance| {
            let archive = ArchivedChat::load(air, instance.id(), hardware);
            let room = Room {air: air.clone(), instance, archive};
            room.is_visible().then_some(room)
        }).collect::<Vec<_>>();
        rooms.sort_by(|a, b| Reverse(a.last_timestamp()).cmp(&Reverse(b.last_timestamp())).then_with(|| a.id().cmp(&b.id())));
        rooms
    }
    pub fn has_unread(air: &Air, hardware: &Hardware) -> bool {
        ChatRoom::list(air, hardware).into_iter().any(|room| room.has_unread())
    }
    pub fn direct(air: &Air, recipient: Name) -> Option<Room> {
        ChatRoom::find_direct(air, recipient).map(|instance| Room {air: air.clone(), instance, archive: None})
    }
    pub fn start(air: &Air, recipients: Vec<Name>) -> Room {
        Room {air: air.clone(), instance: ChatRoom::create(air, recipients), archive: None}
    }
    pub fn list_recent_messages(
        ctx: &Context, open: impl Fn(&Context, Id) -> Activity + 'static,
    ) -> Vec<ListItem> {
        let open = Rc::new(open);
        ChatRoom::list(&ctx.air(), &ctx.hardware).into_iter().map(|room| {
            let room_id = room.id();
            let open = open.clone();
            ListItem {
                title: room.title(),
                subtitle: room.preview(),
                secondary: room.badge_label(),
                avatar: room.avatar(),
                badge: room.has_unread(),
                action: Some(Action::run("Open", move |ctx| Ok(Some(open(ctx, room_id))))),
            }
        }).collect()
    }
    pub fn list_contacts(
        ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static,
    ) -> Vec<ListItem> {
        Profile::contact_items(ctx, open)
    }
    pub fn search_items(
        ctx: &Context, open: impl Fn(&Context, Id) -> Activity + 'static,
    ) -> Vec<ListItem> {
        let open = Rc::new(open);
        let mut items = Vec::new();
        for room in ChatRoom::list(&ctx.air(), &ctx.hardware) {
            let title = room.title();
            let avatar = room.avatar();
            let room_id = room.id();
            let previews = room.message_previews();
            let subtitles: Vec<Option<String>> = if previews.is_empty() {vec![None]}
                else {previews.into_iter().map(Some).collect()};
            for subtitle in subtitles {
                let open = open.clone();
                items.push(ListItem {
                    title: title.clone(),
                    subtitle,
                    secondary: None,
                    avatar: avatar.clone(),
                    badge: false,
                    action: Some(Action::run("Open", move |ctx| Ok(Some(open(ctx, room_id))))),
                });
            }
        }
        items
    }
}

#[derive(Clone)]
pub struct Room {
    air: Air,
    instance: Instance<ChatRoom>,
    archive: Option<Rc<ArchivedChat>>,
}

impl Room {
    fn view(&self) -> RoomView<'_> {
        RoomView::new(self.air.me(), self.instance.pending(), || self.archive.clone())
    }
    pub fn id(&self) -> Id {self.instance.id()}
    pub fn instance(&self) -> Instance<ChatRoom> {self.instance.clone()}
    pub fn is_visible(&self) -> bool {self.view().visible(self.air.me())}
    pub fn is_group(&self) -> bool {self.view().group.is_some()}
    pub fn is_accepted(&self) -> bool {self.acceptance() == Some(true)}
    pub fn is_left(&self) -> bool {matches!(self.view(), RoomView::Left(_))}
    pub fn is_muted(&self) -> bool {!self.instance.notifications_enabled()}
    pub fn set_muted(&self, muted: bool) {self.instance.notify(!muted);}
    pub fn acceptance(&self) -> Option<bool> {self.view().acceptance(self.air.me())}
    pub fn can_send(&self) -> bool {!self.is_left() && self.view().can_send(&self.air)}
    pub fn direct_contact(&self) -> Option<Name> {self.view().direct_contact(self.air.me())}
    pub fn title(&self) -> String {
        self.view().title(self.air.me(), |name| Profile::username(&self.air, name))
    }
    pub fn name(&self) -> String {self.title()}
    pub fn members(&self) -> Vec<Name> {self.view().members.clone()}
    pub fn member_count(&self) -> usize {self.view().members.len()}
    pub fn member_labels(&self) -> Vec<String> {
        let me = self.air.me();
        self.view().members.iter().map(|member| {
            let suffix = if *member == me {" (You)".into()}
                else {format!(" ({})", Profile::short_name(*member))};
            format!("{}{}", Profile::username(&self.air, *member), suffix)
        }).collect()
    }
    pub fn list_members(
        &self, open: impl Fn(&Context, Name) -> Activity + 'static,
    ) -> Vec<ListItem> {
        let me = self.air.me();
        let open = Rc::new(open);
        self.view().members.iter().map(|&member| {
            let profile = Profile::get(&self.air, member);
            let open = open.clone();
            let title = if member == me {format!("{} (You)", profile.username)}
                else {profile.username.clone()};
            ListItem {
                title,
                subtitle: Some(Profile::short_name(member)),
                secondary: None,
                avatar: profile.avatar_image(),
                badge: false,
                action: Some(Action::run("Open", move |ctx| Ok(Some(open(ctx, member))))),
            }
        }).collect()
    }
    pub fn typing_names(&self) -> Vec<String> {
        let me = self.air.me();
        self.view().typing.iter().filter(|name| **name != me)
            .map(|name| Profile::username(&self.air, *name)).collect()
    }
    pub fn avatar(&self) -> Option<Image> {
        let me = self.air.me();
        let view = self.view();
        if let Some(group) = &view.group {
            group.photo.as_ref().map(Attachment::to_image)
        } else if let Some(contact) = view.direct_contact(me) {
            Profile::get(&self.air, contact).avatar_image()
        } else {None}
    }
    pub fn avatar_image(&self) -> Option<Image> {self.avatar()}
    pub fn preview(&self) -> Option<String> {
        let me = self.air.me();
        let view = self.view();
        if view.acceptance(me).is_none() {return Some("Message request".into());}
        if matches!(view, RoomView::Left(_)) {return Some("You left this group".into());}
        view.messages(me).next_back().map(|msg| {
            msg.preview_with(me, view.group.is_some(), |name| Profile::username(&self.air, name))
        })
    }
    pub fn badge_label(&self) -> Option<String> {
        if self.acceptance().is_none() {Some("Request".into())}
        else if self.is_muted() {Some("Muted".into())}
        else {None}
    }
    pub fn status(&self) -> &'static str {
        if self.is_left() {"Left group"}
        else if self.is_muted() {"Muted"}
        else {"Notifications enabled"}
    }
    pub fn request_text(&self) -> String {
        match self.direct_contact() {
            Some(name) => format!(
                "{} ({}) wants to send you a message.",
                Profile::username(&self.air, name),
                Profile::short_name(name),
            ),
            None => format!("{} wants to send you a message.", self.title()),
        }
    }
    pub fn last_timestamp(&self) -> u64 {
        self.view().messages(self.air.me()).next_back().map_or(0, |msg| msg.timestamp)
    }
    pub fn has_unread(&self) -> bool {
        if self.is_left() {return false;}
        let owner = self.air.me();
        let read_instance = RoomReadState::for_room(&self.air, self.instance.id());
        let read = read_instance.pending();
        let room = self.instance.pending();
        RoomReadState::has_unread(&room, owner, Some(&read))
    }
    pub fn mark_read(&self) {
        if self.is_left() || self.acceptance() != Some(true) {return;}
        let owner = self.air.me();
        let mut read_instance = RoomReadState::for_room(&self.air, self.instance.id());
        let unread: Vec<Id> = {
            let read = read_instance.pending();
            let room = self.instance.pending();
            RoomReadState::unread(&room, owner, Some(&read)).collect()
        };
        if !unread.is_empty() {read_instance.send(unread);}
    }
    pub fn messages(&self) -> Vec<Message> {
        self.view().messages(self.air.me()).cloned().collect()
    }
    pub fn is_confirmed(&self, message: &Message) -> bool {
        let me = self.air.me();
        if let RoomView::Left(archive) = self.view() {
            return message.author != me || archive.sent.contains(&message.id);
        }
        self.instance.confirmed()
            .is_some_and(|room| room.messages(me).any(|stored| stored.id == message.id))
    }
    pub fn message_title(&self, message: &Message) -> &'static str {
        if message.author == self.air.me() {"Sent message"} else {"Received message"}
    }
    pub fn message_info(&self, message: &Message) -> Vec<(String, String)> {
        let me = self.air.me();
        let mine = message.author == me;
        let sender = if mine {"You".into()} else {Profile::username(&self.air, message.author)};
        let mut rows = vec![("Sender".into(), sender)];
        if mine {
            let status = if self.is_confirmed(message) {"Sent"} else {"Sending…"};
            rows.push(("Status".into(), status.into()));
        }
        rows.push(("Timestamp".into(), message.timestamp.to_string()));
        rows
    }
    pub fn can_delete(&self, message: &Message) -> bool {
        !self.is_left() && self.is_confirmed(message) && message.body.notice().is_none()
    }
    pub fn can_report(&self, message: &Message) -> bool {
        self.is_confirmed(message) && message.can_report(self.air.me())
    }
    pub fn message_previews(&self) -> Vec<String> {
        let me = self.air.me();
        let view = self.view();
        view.messages(me).rev().map(|msg| {
            msg.preview_with(me, view.group.is_some(), |name| Profile::username(&self.air, name))
        }).collect()
    }
    pub fn add_member(&self, member: Name) {
        let already_member = {self.instance.pending().members.contains(&member)};
        if already_member {return;}
        PublicProfile::share_with(&self.air, member);
        self.instance.share(member);
        self.instance.clone().send(ChatRoomAction::AddMember(member));
    }
    pub fn rename(&self, name: &str) {
        self.instance.clone().send(ChatRoomAction::RenameGroup(name.trim().to_string()));
    }
    pub fn set_photo(&self, image: &Image) -> Result<(), String> {
        let rgba = Attachment::from_image(image)?;
        self.instance.clone().send(ChatRoomAction::SetGroupPhoto(Some(rgba)));
        Ok(())
    }
    pub fn save_group(&self, values: &[Value]) -> Result<(), String> {
        let (current_photo, current_name) = {
            let pending = self.instance.pending();
            (
                pending.group.as_ref().and_then(|group| group.photo.clone()),
                pending.group.as_ref().map(|group| group.name.clone()).unwrap_or_default(),
            )
        };
        match values.first() {
            Some(Value::Data(Some(Data::Image(image)))) => {
                let rgba = Attachment::from_image(image)?;
                if current_photo.as_ref() != Some(&rgba) {
                    self.instance.clone().send(ChatRoomAction::SetGroupPhoto(Some(rgba)));
                }
            }
            Some(Value::Data(None)) if current_photo.is_some() => {
                self.instance.clone().send(ChatRoomAction::SetGroupPhoto(None));
            }
            _ => {}
        }
        let Some(Value::String(name)) = values.get(1) else {
            return Err("Enter a group name.".into());
        };
        let trimmed = name.trim();
        if trimmed.is_empty() {return Err("Enter a group name.".into());}
        if trimmed != current_name {self.rename(trimmed);}
        Ok(())
    }
    pub fn send_text(&self, text: &str) -> Result<(), String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {return Err("Enter a message.".into());}
        let content = MessageContent::Text(Gif::pasted_url(trimmed).unwrap_or_else(|| trimmed.to_string()));
        self.instance.clone().send(ChatRoomAction::Send(Id::random(), content));
        self.instance.clone().send(ChatRoomAction::Typing(false));
        Ok(())
    }
    pub fn send_photo(&self, image: &Image) -> Result<(), String> {
        let photo = Photo::from_image(image)?;
        self.instance.clone().send(ChatRoomAction::Send(Id::random(), MessageContent::Photo(photo)));
        self.instance.clone().send(ChatRoomAction::Typing(false));
        Ok(())
    }
    pub fn send_gif(&self, gif: &Gif) {
        self.instance.clone().send(ChatRoomAction::Send(Id::random(), MessageContent::Gif(gif.clone())));
        self.instance.clone().send(ChatRoomAction::Typing(false));
    }
    pub fn send_sticker(&self, sticker: &Sticker) {
        self.instance.clone().send(ChatRoomAction::Send(Id::random(), MessageContent::Sticker(sticker.clone())));
        self.instance.clone().send(ChatRoomAction::Typing(false));
    }
    pub fn send_message(&self, value: &Value) -> Result<(), String> {
        if !self.can_send() {return Err("You cannot send messages in this conversation.".into());}
        match value {
            Value::String(text) => self.send_text(text),
            Value::Data(Some(Data::Image(image))) => self.send_photo(image),
            Value::Gif(gif) => {
                self.send_gif(gif);
                Ok(())
            }
            Value::Sticker(sticker) => {
                self.send_sticker(sticker);
                Ok(())
            }
            _ => Err("Enter a message or attach media.".into()),
        }
    }
    pub fn leave(&self, hardware: &Hardware) {
        ArchivedChat::save(&self.air, &self.instance, hardware);
        self.instance.notify(false);
        self.instance.clone().send(ChatRoomAction::LeaveGroup);
    }
}
