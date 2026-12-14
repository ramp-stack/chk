use prism::{Context, air::{Contract, Id, Instance, Metadata, Name}};
use serde::{Deserialize, Serialize};

use crate::blocking::Block;
use crate::design_system::{
    AvatarContent, AvatarIconStyle, Gif, Icons,
    MessageContent, Photo, Sticker, SystemMessage, Video, VideoClip,
};
use crate::profile::{Profile, PublicProfile};
use super::messages::Message;

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ChatRoomAction {
    SendMessage(Id, String), SendSticker(Id, Sticker), SendGif(Id, Gif), SendPhoto(Id, Photo),
    SendVideo(Id, Video), DeleteMessage(Message),
    CreateGroup, RenameGroup(String), SetGroupPhoto(AvatarContent),
    AddMember(Name), LeaveGroup,
    Announce {id: Id, text: String},
    Respond(bool),
    Typing(bool),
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

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatRoom {
    pub members: Vec<Name>,
    pub typing: Vec<Name>,
    messages: Vec<Message>,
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
            ChatRoomAction::SendMessage(id, message) => {
                return Some(self.append(id, MessageContent::Text(message), metadata));
            }
            ChatRoomAction::SendSticker(id, sticker) => {
                return Some(self.append(id, MessageContent::Sticker(sticker), metadata));
            }
            ChatRoomAction::SendGif(id, gif) => {return Some(self.append(id, MessageContent::Gif(gif), metadata));}
            ChatRoomAction::SendPhoto(id, photo) => {
                return Some(self.append(id, MessageContent::Photo(photo), metadata));
            }
            ChatRoomAction::SendVideo(id, video) => {
                return Some(self.append(id, MessageContent::Video(video), metadata));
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
    pub fn can_message(&self, ctx: &mut Context) -> bool {
        let me = ctx.air.me();
        self.members.contains(&me)
            && self.acceptance(me) == Some(true)
            && self.direct_contact(me).filter(|name| *name != me)
            .is_none_or(|name| !Block::did_i_block(ctx, name) && !Block::am_i_blocked(ctx, name))
    }

    pub fn acceptance(&self, owner: Name) -> Option<bool> {
        if self.group.is_some() || self.members.first() == Some(&owner) {return Some(true);}
        self.accepted
    }

    pub fn direct_contact(&self, me: Name) -> Option<Name> {
        if self.group.is_some() || !self.members.contains(&me) {return None;}
        let contact = self.members.iter().copied().find(|name| *name != me).unwrap_or(me);
        self.members.iter().all(|name| *name == me || *name == contact).then_some(contact)
    }

    pub fn find_direct(ctx: &Context, recipient: Name) -> Option<Instance<Self>> {
        let me = ctx.air.me();
        ctx.air.instances::<Self>().list().into_values().filter(|instance| {
            let room = instance.pending();
            room.group.is_none() && room.members.contains(&me) && room.members.contains(&recipient)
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
        room.notify(true);
        let group = recipients.len() > 1;
        if group {room.send(ChatRoomAction::CreateGroup);}

        for recipient in recipients {
            PublicProfile::share(&ctx.air, recipient);
            room.share(recipient);
            room.send(ChatRoomAction::AddMember(recipient));
        }

        room
    }

    pub fn name(&self, ctx: &mut Context) -> String {
        if let Some(group) = &self.group {return group.name.clone();}

        let member = match self.members.len() == 1 {
            true => self.members[0],
            false => *self.members.iter().find(|p| **p != ctx.air.me()).unwrap(),
        };

        let username = &Profile::from_name(ctx, member).pending().visible(ctx).username;

        match member == ctx.air.me() {
            true => format!("{username} (You)"), false => username.to_string(),
        }
    }

    pub fn messages(&self, me: Name) -> impl DoubleEndedIterator<Item = &Message> {
        self.messages.iter().filter(move |m| !m.hidden_from.contains(&me))
    }



    pub fn add_members(ctx: &mut Context, room: &mut Instance<Self>, recipients: Vec<Name>) {
        let current = room.pending();
        if current.group.is_none() || !current.members.contains(&ctx.air.me()) {return;}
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
            PublicProfile::share(&ctx.air, recipient);
            room.send(ChatRoomAction::AddMember(recipient));
            room.share(recipient);
            for clip in &clips {clip.share(recipient);}
        }
    }

    pub fn append(&mut self, id: Id, body: MessageContent, metadata: Metadata) -> Id {
        let id = Id::hash(&(metadata.signer, id));
        self.typing.retain(|name| *name != metadata.signer);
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
}
