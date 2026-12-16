use air::{Id, Name, live::{Air, Instance, Ref}};
use serde::{Deserialize, Serialize};

use std::{collections::HashSet, ops::Deref, rc::Rc};

use crate::{Data, Hardware, messages::ChatRoom};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchivedChat {
    pub owner: Name,
    pub room: Id,
    pub state: ChatRoom,
    pub sent: HashSet<Id>,
}
impl ArchivedChat {
    pub fn capture(air: &Air, room: &Instance<ChatRoom>) -> Self {
        let owner = air.me();
        ArchivedChat {
            owner, room: room.id(), state: room.pending().clone(),
            sent: room.confirmed().map(|confirmed| confirmed.messages(owner)
                .filter(|message| message.author == owner).map(|message| message.id).collect())
                .unwrap_or_default(),
        }
    }
    pub fn key(owner: Name, room: Id) -> String {format!("chk.left-group.v1.{owner}.{room}")}
    pub fn save(air: &Air, room: &Instance<ChatRoom>, hardware: &Hardware) {
        let archive = ArchivedChat::capture(air, room);
        let key = ArchivedChat::key(air.me(), room.id());
        if let Ok(json) = serde_json::to_string(&archive) {
            let _ = hardware.set_cache(&key, &Data::Text(json));
        }
    }
    pub fn load(air: &Air, room: Id, hardware: &Hardware) -> Option<Rc<ArchivedChat>> {
        match hardware.get_cache(&ArchivedChat::key(air.me(), room)) {
            Some(Data::Text(json)) => serde_json::from_str(&json).ok().map(Rc::new),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub enum RoomView<'a> {
    Live(Ref<'a, ChatRoom>), Left(Rc<ArchivedChat>),
}
impl<'a> RoomView<'a> {
    pub fn new(owner: Name, state: Ref<'a, ChatRoom>, archive: impl FnOnce() -> Option<Rc<ArchivedChat>>) -> Self {
        if state.members.contains(&owner) {return RoomView::Live(state);}
        if let Some(archive) = archive() {return RoomView::Left(archive);}
        RoomView::Live(state)
    }
    pub fn visible(&self, owner: Name) -> bool {self.members.contains(&owner) || matches!(self, RoomView::Left(_))}
    pub fn sent(&self, owner: Name, confirmed: Option<&ChatRoom>) -> HashSet<Id> {
        match self {
            RoomView::Left(archive) => archive.sent.clone(),
            RoomView::Live(_) => confirmed.map(|state| state.messages(owner)
                .filter(|message| message.author == owner).map(|message| message.id).collect())
                .unwrap_or_default(),
        }
    }
}
impl Deref for RoomView<'_> {
    type Target = ChatRoom;
    fn deref(&self) -> &Self::Target {
        match self {RoomView::Live(room) => room, RoomView::Left(archive) => &archive.state}
    }
}
