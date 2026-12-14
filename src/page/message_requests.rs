use prism::{Context, air::Instance};
use ptsd::layout::Offset;

use std::{cell::Cell, rc::Rc};

use crate::air::profile::{Profile, PublicProfile};
use crate::design_system::{Callback, Bumper, Header, TextPurpose, Theme};
use crate::messages::{ChatRoom, ChatRoomAction};
use crate::{Display, Item, Page};

impl ChatRoom {
    pub fn request_page(ctx: &mut Context, room: &Instance<ChatRoom>) -> Option<Page> {
        let owner = ctx.air.me();
        let data = room.pending();
        let contact = data.direct_contact(owner)?;
        if data.acceptance(owner) == Some(true) {return None;}
        drop(data);

        let chosen = Rc::new(Cell::new(false));
        let accepted = chosen.clone();
        let mut accept_room = room.clone();
        let accept = Box::new(move |ctx: &mut Context, _: &Theme| {
            if ctx.air.me() != owner || accept_room.pending().direct_contact(owner) != Some(contact)
                || accepted.replace(true) {return;}
            accept_room.send(ChatRoomAction::Respond(true));
            accept_room.notify(true);
            PublicProfile::share(&ctx.air, contact);
        }) as Box<dyn Callback>;
        let mut decline_room = room.clone();
        let decline = Box::new(move |ctx: &mut Context, _: &Theme| {
            if ctx.air.me() != owner || decline_room.pending().direct_contact(owner) != Some(contact)
                || chosen.replace(true) {return;}
            decline_room.send(ChatRoomAction::Respond(false));
            decline_room.notify(false);
            // Keep the sender reachable from Contacts without granting DM consent.
            Profile::from_name(ctx, contact);
            ctx.emit(ptsd::navigation::NavigationEvent::Pop);
        }) as Box<dyn Callback>;
        let mut items = Vec::new();
        if let Some(profile) = PublicProfile::find(&ctx.air, contact) {
            let profile = profile.pending();
            items.push(Item::Display(Display::avatar(profile.avatar.clone(), crate::AvatarPurpose::None)));
            items.push(Item::Display(Display::Text {
                text: profile.username.clone(), purpose: TextPurpose::Label,
            }));
        }
        items.push(Item::Display(Display::Text {
            text: format!("AirName: {contact}"), purpose: TextPurpose::Caption,
        }));
        Some(Page::Content {
            header: Header::stack("Message request", None),
            items,
            offset: Offset::Center,
            bumper: Bumper::stack(Some("Accept"), accept, Some(("Decline".into(), decline))),
            lifecycle: None,
            identity: Some(format!("message-request:{}", room.id())), reveal_child: None, edge_to_edge: false,
        })
    }
}
