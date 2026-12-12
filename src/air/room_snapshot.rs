use prism::{Context, air::{Id, Instance, Name, Ref}, hardware::{Data, Hardware}};
use serde::{Deserialize, Serialize};

use std::{collections::HashSet, ops::Deref, rc::Rc};

use crate::design_system::{MessageContent, Task};
use crate::messages::ChatRoom;

/// A private device snapshot, separate from the shared group's evolving state.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeftGroup {
    pub owner: Name,
    pub room: Id,
    pub state: ChatRoom,
    pub sent: HashSet<Id>,
}

impl LeftGroup {
    pub fn capture(ctx: &Context, room: &Instance<ChatRoom>) -> LeftGroup {
        let owner = ctx.air.me();
        let state = room.pending().clone();
        assert!(state.is_group() && state.members.contains(&owner));
        let sent = room.confirmed().map(|confirmed| {
            confirmed.messages(owner).filter(|message| message.author == owner)
                .map(|message| message.id).collect()
        }).unwrap_or_default();
        LeftGroup {owner, room: room.id(), state, sent}
    }

    pub async fn save(self, hardware: Hardware) -> Result<LeftGroup, String> {
        let (snapshot, content, authors) = Task::spawn(move || {
            let content = serde_json::to_string(&self).map_err(|error| error.to_string())?;
            // Familiarity checks need only authors, not a photo-rich archive decode.
            let authors = self.state.messages(self.owner).filter(|message| {
                !matches!(message.body, MessageContent::System(_))
            }).map(|message| message.author).collect::<HashSet<_>>();
            let authors = if authors.contains(&self.owner) {authors} else {HashSet::new()};
            let authors = serde_json::to_string(&(self.owner, self.room, authors))
                .map_err(|error| error.to_string())?;
            Ok::<_, String>((self, content, authors))
        }).next().await.ok_or("The group snapshot could not be prepared. Try leaving again.")??;
        hardware.set_cache(&LeftGroup::key(snapshot.owner, snapshot.room), &Data::Text(content))?;
        hardware.set_cache(&LeftGroup::authors_key(snapshot.owner, snapshot.room), &Data::Text(authors))?;
        Ok(snapshot)
    }

    pub fn load(ctx: &Context, room: Id) -> Option<LeftGroup> {
        let owner = ctx.air.me();
        let Data::Text(value) = ctx.hardware.get_cache(&LeftGroup::key(owner, room))? else {
            log::warn!("The saved left-group snapshot has an invalid cache type.");
            return None;
        };
        let snapshot = match serde_json::from_str::<LeftGroup>(&value) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                log::warn!("Could not read the saved left-group snapshot: {error}");
                return None;
            }
        };
        if snapshot.owner != owner || snapshot.room != room || !snapshot.state.is_group()
            || !snapshot.state.members.contains(&owner) {
            log::warn!("The saved left-group snapshot does not match this account and room.");
            return None;
        }
        Some(snapshot)
    }

    pub fn known(hardware: &Hardware, owner: Name, room: Id) -> HashSet<Name> {
        let Some(Data::Text(value)) = hardware.get_cache(&LeftGroup::authors_key(owner, room)) else {
            return HashSet::new();
        };
        let Ok((stored_owner, stored_room, authors)) =
            serde_json::from_str::<(Name, Id, HashSet<Name>)>(&value) else {
            return HashSet::new();
        };
        if stored_owner != owner || stored_room != room || !authors.contains(&owner) {
            return HashSet::new();
        }
        authors
    }

    pub fn view<'a>(ctx: &Context, room: &'a Instance<ChatRoom>) -> RoomView<'a> {
        let state = room.pending();
        if state.members.contains(&ctx.air.me()) {return RoomView::Live(state);}
        if let Some(snapshot) = crate::Messaging::get(ctx).left_group(ctx, room.id()) {
            return RoomView::Left(snapshot);
        }
        RoomView::Live(state)
    }

    pub fn key(owner: Name, room: Id) -> String {format!("chk.left-group.v1.{owner}.{room}")}
    pub fn authors_key(owner: Name, room: Id) -> String {format!("chk.left-group-authors.v1.{owner}.{room}")}
}

#[derive(Debug)]
pub enum RoomView<'a> {
    Live(Ref<'a, ChatRoom>),
    Left(Rc<LeftGroup>),
}

impl RoomView<'_> {
    pub fn is_left(&self) -> bool {matches!(self, RoomView::Left(_))}
    pub fn visible(&self, owner: Name) -> bool {self.members.contains(&owner) || self.is_left()}

    pub fn confirmed_sent(&self, room: &Instance<ChatRoom>, owner: Name) -> HashSet<Id> {
        match self {
            RoomView::Left(snapshot) => snapshot.sent.clone(),
            RoomView::Live(_) => room.confirmed().map(|confirmed| {
                confirmed.messages(owner).filter(|message| message.author == owner)
                    .map(|message| message.id).collect()
            }).unwrap_or_default(),
        }
    }
}

impl Deref for RoomView<'_> {
    type Target = ChatRoom;
    fn deref(&self) -> &ChatRoom {
        match self {
            RoomView::Live(room) => room,
            RoomView::Left(snapshot) => &snapshot.state,
        }
    }
}
