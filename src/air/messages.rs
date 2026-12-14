use crate::{Attachment, RgbaImage};
use serde_with::serde_as;
use air::{Contract, Id, Metadata, Name};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use air::live::{Air, Instance};
use crate::media::{MessageContent, SystemMessage};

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
}
