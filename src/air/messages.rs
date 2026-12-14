use prism::{Context, air::{Air, Contract, Id, Instance, Metadata, Name}};
use prism::hardware::Hardware;
use serde::{Deserialize, Serialize};

use std::collections::{BTreeMap, BTreeSet};

use crate::profile::Profile;
use crate::{ListWatch, Watch, Watcher};
pub use crate::design_system::{MessageContent, SystemMessage, Sticker, StickerPack, Gif};
pub use crate::design_system::{Photo, Video, VideoClip};
pub use super::chat_room::{
    ChatRoom, ChatRoomAction, GroupDetails,
};

pub use super::archived_chat::{ArchivedChat, RoomView};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Eq, Hash)]
pub struct Message {
    pub body: MessageContent,
    pub author: Name,
    pub timestamp: u64,
    pub hidden_from: Vec<Name>,
    pub id: Id,
}

impl Message {
    pub fn current(&self, ctx: &Context, room: &Instance<ChatRoom>) -> Option<Self> {
        let data = RoomView::new(ctx, room);
        let me = ctx.air.me();
        if !data.visible(me) {return None;}
        data.messages(me).find(|message| message.id == self.id).cloned()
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

impl RoomReadState {
    pub fn badge(air: &Air, _: &Hardware) -> Watch<bool> {
        let me = air.me();
        let air = air.clone();
        Watch::new(
            (ListWatch::new(air.instances::<ChatRoom>()),
             ListWatch::new(air.instances::<RoomReadState>())),
            async |watchers| {watchers.next().await;},
            move |(rooms, reads)| {
                let reads = reads.snapshot().into_iter().filter_map(|instance| {
                    let read = instance.pending();
                    (read.owner == me).then(|| (read.room, read.clone()))
                }).collect::<BTreeMap<_, _>>();
                rooms.snapshot().iter().any(|instance| {
                    let room = instance.pending();
                    if !room.members.contains(&me) {return false;}
                    match room.acceptance(me) {
                        Some(false) => false,
                        None => true,
                        Some(true) => {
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

    pub fn unread<'a>(room: &'a ChatRoom, owner: Name, read: Option<&'a RoomReadState>) -> impl Iterator<Item = Id> + 'a {
        room.messages(owner).filter(move |message| {
            (message.author != owner
                || matches!(message.body, MessageContent::System(SystemMessage::Announcement {..})))
                && read.is_none_or(|read| !read.read.contains(&message.id))
        }).map(|message| message.id)
    }
}
