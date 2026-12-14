use air::{Id, Name, live::Air};

use std::{cell::RefCell, fmt, rc::Rc};

use crate::{Step, FormComplete, FormValues};
use crate::air::archived_chat::ArchivedChat;
use crate::messages::{ChatRoom, ChatRoomAction};
use crate::profile::{Block, BlockAction};

#[derive(Clone)]
pub enum Action {
    Custom {label: String, action: Rc<RefCell<dyn FnMut(&FormValues) -> FormComplete>>},
    Flow {flow: Vec<Step>},
    Message {recipient: Name},
    Block {recipient: Name, blocked: bool},
    Mute {room: Id, muted: bool},
    LeaveGroup {room: Id},
    Copy {data: String},
    Share {data: String},
    None,
}
impl Action {
    pub fn message(recipient: Name) -> Self {Action::Message {recipient}}
    pub fn block(recipient: Name) -> Self {Action::Block {recipient, blocked: true}}
    pub fn unblock(recipient: Name) -> Self {Action::Block {recipient, blocked: false}}
    pub fn mute(room: Id, muted: bool) -> Self {Action::Mute {room, muted}}
    pub fn leave_group(room: Id) -> Self {Action::LeaveGroup {room}}
    pub fn flow(flow: Vec<Step>) -> Self {Action::Flow {flow}}
    pub fn copy(data: &str) -> Self {Action::Copy {data: data.into()}}
    pub fn share(data: &str) -> Self {Action::Share {data: data.into()}}
    pub fn label(&self) -> &str {
        match self {
            Action::Custom {label, ..} => label,
            Action::Flow {..} => "Continue",
            Action::Message {..} => "Message",
            Action::Block {blocked: true, ..} => "Block",
            Action::Block {blocked: false, ..} => "Unblock",
            Action::Mute {muted: true, ..} => "Mute",
            Action::Mute {muted: false, ..} => "Unmute",
            Action::LeaveGroup {..} => "Leave group",
            Action::Copy {..} => "Copy",
            Action::Share {..} => "Share",
            Action::None => "Continue",
        }
    }
}
impl Action {
    pub fn new(label: impl Into<String>, submit: impl FnMut(&FormValues) -> FormComplete + 'static) -> Self {
        Action::Custom {label: label.into(), action: Rc::new(RefCell::new(submit))}
    }
    pub fn run(&self, values: &FormValues) -> FormComplete {
        match self {
            Action::Custom {action, ..} => (action.borrow_mut())(values),
            Action::None => FormComplete::Continue,
            _ => FormComplete::Action(self.clone()),
        }
    }
    pub fn execute(
        &self, air: &Air, values: &FormValues, can_start_chat: bool,
        archive: impl FnOnce(ArchivedChat),
    ) -> FormComplete {
        match self {
            Action::Custom {action, ..} => (action.borrow_mut())(values),
            Action::None => FormComplete::Continue,
            Action::Flow {flow} => FormComplete::Open(flow.clone()),
            Action::Message {recipient} => {
                if ChatRoom::find_direct(air, *recipient).is_none() {
                    if !can_start_chat {return FormComplete::Stay;}
                    ChatRoom::create(air, vec![*recipient]);
                }
                FormComplete::Continue
            }
            Action::Block {recipient, blocked} => {
                let block = Block::open(air, *recipient);
                block.clone().send(if *blocked {BlockAction::Block} else {BlockAction::Unblock});
                FormComplete::Continue
            }
            Action::Mute {room, muted} => {
                let room = air.instances::<ChatRoom>().list().remove(room).unwrap();
                room.notify(!muted);
                FormComplete::Continue
            }
            Action::LeaveGroup {room} => {
                let room = air.instances::<ChatRoom>().list().remove(room).unwrap();
                archive(ArchivedChat::capture(air, &room));
                room.clone().send(ChatRoomAction::LeaveGroup);
                room.notify(false);
                FormComplete::Home
            }
            Action::Copy {..} | Action::Share {..} => FormComplete::Action(self.clone()),
        }
    }
}
impl fmt::Debug for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Action::Custom {label, ..} => f.debug_tuple("Custom").field(label).finish_non_exhaustive(),
            Action::Flow {flow} => f.debug_tuple("Flow").field(flow).finish(),
            Action::Message {recipient} => f.debug_tuple("Message").field(recipient).finish(),
            Action::Block {recipient, blocked} => f.debug_tuple("Block").field(recipient).field(blocked).finish(),
            Action::Mute {room, muted} => f.debug_tuple("Mute").field(room).field(muted).finish(),
            Action::LeaveGroup {room} => f.debug_tuple("LeaveGroup").field(room).finish(),
            Action::Copy {data} => f.debug_tuple("Copy").field(data).finish(),
            Action::Share {data} => f.debug_tuple("Share").field(data).finish(),
            Action::None => f.write_str("None"),
        }
    }
}
