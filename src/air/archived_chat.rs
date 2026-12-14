use prism::{Context, air::{Id, Instance, Name, Ref}, hardware::Data};
use serde::{Deserialize, Serialize};

use std::{cell::RefCell, collections::{HashMap, HashSet}, ops::Deref, rc::Rc};

use crate::messages::ChatRoom;

type ArchiveCache = Rc<RefCell<HashMap<(Name, Id), Option<Rc<ArchivedChat>>>>>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchivedChat {
    pub owner: Name,
    pub room: Id,
    pub state: ChatRoom,
    pub sent: HashSet<Id>,
}

impl ArchivedChat {
    pub fn capture(ctx: &Context, room: &Instance<ChatRoom>) -> ArchivedChat {
        let owner = ctx.air.me();
        let state = room.pending().clone();
        let sent = room.confirmed().map(|confirmed| {
            confirmed.messages(owner).filter(|message| message.author == owner)
                .map(|message| message.id).collect()
        }).unwrap_or_default();
        ArchivedChat {owner, room: room.id(), state, sent}
    }

    pub fn save(self, ctx: &Context) {
        ctx.hardware.set_cache(
            &ArchivedChat::key(self.owner, self.room),
            &Data::Text(serde_json::to_string(&self).unwrap()),
        ).unwrap();
        ctx.resource_or_default::<ArchiveCache>().borrow_mut()
            .insert((self.owner, self.room), Some(Rc::new(self)));
    }

    pub fn load(ctx: &Context, room: Id) -> Option<Rc<ArchivedChat>> {
        let owner = ctx.air.me();
        let cache = ctx.resource_or_default::<ArchiveCache>();
        if let Some(snapshot) = cache.borrow().get(&(owner, room)) {return snapshot.clone();}
        let Some(data) = ctx.hardware.get_cache(&ArchivedChat::key(owner, room)) else {
            cache.borrow_mut().insert((owner, room), None);
            return None;
        };
        let snapshot = Rc::new(serde_json::from_str::<ArchivedChat>(
            &String::try_from(data).unwrap(),
        ).unwrap());
        cache.borrow_mut().insert((owner, room), Some(snapshot.clone()));
        Some(snapshot)
    }

    pub fn key(owner: Name, room: Id) -> String {format!("chk.left-group.v1.{owner}.{room}")}
}

#[derive(Debug)]
pub enum RoomView<'a> {
    Live(Ref<'a, ChatRoom>),
    Left(Rc<ArchivedChat>),
}

impl RoomView<'_> {
    pub fn new<'a>(ctx: &Context, room: &'a Instance<ChatRoom>) -> RoomView<'a> {
        let state = room.pending();
        if state.members.contains(&ctx.air.me()) {return RoomView::Live(state);}
        if let Some(snapshot) = ArchivedChat::load(ctx, room.id()) {
            return RoomView::Left(snapshot);
        }
        RoomView::Live(state)
    }

    pub fn visible(&self, owner: Name) -> bool {self.members.contains(&owner) || matches!(self, RoomView::Left(_))}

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
