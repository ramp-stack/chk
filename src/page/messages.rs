use prism::{Context, air::{Id, Instance, Name}};
use prism::events::{DynEvent, WindowEvent};
use ptsd::layout::Offset;

use std::{cell::RefCell, collections::HashMap, rc::{Rc, Weak}};

use crate::air::profile::{Profile, PublicProfile};
use crate::blocking::Block;
use crate::design_system::{
    AvatarContent, Bumper, Header, MessageBarEvent, PageCallbacks, PageView,
    Photo, SendEvent, TextInputEvent, Theme,
};
use crate::items::{Action, Display, Item, ListItem};
use crate::messages::{ChatRoom, ChatRoomAction, Message, MessageContent,
    RoomReadState, RoomView, SystemMessage};
use crate::{ContactInvitations, Flow, ListWatch, Page, ProfileFeature};

type SendStates = Rc<RefCell<HashMap<(Name, Id), Weak<RefCell<ApprovedSend>>>>>;

impl ChatRoom {
    pub fn search(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Page {
        let invitations = invitations.clone();
        Page::search("Messages", (
            ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
            ListWatch::<RoomReadState>::default(), ListWatch::<PublicProfile>::default(),
        ), move |ctx, _, (rooms, profiles, reads, _), query| {
            let query = query.to_lowercase();
            let terms = query.split_whitespace().collect::<Vec<_>>();
            let messages = if terms.is_empty() {Vec::new()} else {
                SearchMessage::history(ctx, &rooms, &profiles).into_iter()
                    .filter(|entry| terms.iter().all(|term| entry.text.contains(term)))
                    .map(|entry| entry.item(&invitations, &terms, features.clone())).collect()
            };
            let items = ChatRoom::list_items(&invitations, ctx, rooms, profiles, reads, features.clone(), &query);
            if terms.is_empty() {return vec![Display::list(None, items, Some("No messages yet."))];}
            if items.is_empty() && messages.is_empty() {
                return vec![Display::list(None, vec![], Some("No matching conversations or messages."))];
            }
            let mut sections = Vec::new();
            if !items.is_empty() {sections.push(Display::list(Some("Conversations"), items, None));}
            if !messages.is_empty() {sections.push(Display::list(Some("Messages"), messages, None));}
            sections
        })
    }

    pub fn page(
        invitations: &ContactInvitations, ctx: &mut Context,
        room: Instance<ChatRoom>, target: Option<Id>,
        features: Vec<ProfileFeature>,
    ) -> Page {
        // Do not create previews, readers, media checks, typing or a composer
        // until the recipient has chosen to open this conversation.
        if let Some(request) = ChatRoom::request_page(ctx, &room) {return request;}
        let my_name = ctx.air.me();
        // Read pending first so confirmation between snapshots cannot label a
        // newly confirmed message as still sending.
        let room_data = crate::messages::RoomView::new(ctx, &room);
        if !room_data.visible(my_name) {
            return Page::display("Group message", vec![], None,
                Bumper::Alert {notice: "You left this group.".into(), action: None},
                Offset::End);
        }
        let sent = room_data.confirmed_sent(&room, my_name);
        let is_group = room_data.group.is_some();
        let has_left = !room.pending().members.contains(&my_name);
        let reads = RoomReadState::open(ctx, room.id());
        let messages: Vec<Message> = room_data.messages(my_name).cloned().collect();
        let received: Vec<Id> = messages.iter().filter(|message| {
            message.author != my_name
                || matches!(message.body, MessageContent::System(SystemMessage::Announcement {..}))
        }).map(|message| message.id).collect();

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
        let restriction = crate::Moderation::restriction(ctx);
        let restriction_action = restriction.as_ref().filter(|_| !has_left).map(|_| (
            "View details".into(), Action::messaging_restriction().get(),
        ));
        let is_blocked = restriction.is_some() || has_left || did_i_block.is_some() || am_i_blocked.is_some();
        let display_profiles = profiles.iter_mut()
            .map(|profile| profile.pending().visible(ctx).to_view()).collect();

        let title = room_data.name(ctx);
        let avatar = is_group.then(|| room_data.group.as_ref().unwrap().photo.clone());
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
            // group is confirmed; message info checks confirmation individually.
            let status = messages.last().filter(|message| message.author == my_name
                && !matches!(message.body, MessageContent::System(_))
                && messages.iter().all(|message| sent.contains(&message.id)))
                .map(|_| "Sent".to_string());
            let count = messages.len();
            let room = room.clone();
            let invitations = invitations.clone();
            let features = features.clone();
            let content = Box::new(move |ctx: &mut Context, _: &Theme, range: std::ops::Range<usize>| {
                let rendered = messages[range].iter().map(|message| {
                    let room = room.clone();
                    let tapped = message.clone();
                    let invitations = invitations.clone();
                    let features = features.clone();
                    message.to_view(ctx, status.clone(), true, move |ctx: &mut Context, theme: &Theme| {
                        tapped.open(&invitations, ctx, theme, room.clone(), features.clone());
                    })
                }).collect();
                vec![Display::messages(rendered, is_group)]
            });
            Item::Display(Display::Deferred {count, content})
        }).collect();
        if !is_blocked {items.push(Item::Display(Display::Typing {room: room.clone()}));}
        let header = Header::messaging(title, display_profiles, avatar, 1, Some({
            let room = room.clone();
            let invitations = invitations.clone();
            let features = features.clone();
            Box::new(move |ctx: &mut Context, theme: &Theme| {
                Flow::from(Page::chat_info(
                    &invitations, room.clone(), features.clone(),
                )).show(ctx, theme);
            })
        }));
        let approved = ApprovedSend::get(ctx, room.id());
        let footer = match notice {
            Some(notice) => Bumper::Alert {notice, action: restriction_action},
            None => Bumper::input("Message...",
                ApprovedSend::send_text(room.clone(), approved.clone()),
                |_: &mut Context, value: &mut String| value.is_empty()),
        };
        let identity = Some(room.id().to_string());
        let lifecycle = Box::new(move |ctx: &mut Context, theme: &Theme, _: Option<crate::NavFn>, _: usize| -> PageCallbacks {
            let read_room = room.clone();
            let mut reads = reads.clone();
            let received = received.clone();
            let on_show = Box::new(move |ctx: &mut Context| {
            let data = read_room.pending();
            if !data.members.contains(&ctx.air.me())
                || data.acceptance(ctx.air.me()) != Some(true) {return;}
            drop(data);
            let unread = {
                let reads = reads.pending();
                received.iter().copied().filter(|id| !reads.read.contains(id)).collect::<Vec<_>>()
            };
            if !unread.is_empty() {reads.send(unread);}
        });

            let on_event = ApprovedSend::events(ctx, theme, room.clone(), approved.clone());
            (Some(on_event), Some(on_show), None)
        });
        Page::Content {
            header, items, offset: Offset::End, bumper: footer,
            lifecycle: Some(lifecycle), identity,
            reveal_child: target_index, edge_to_edge: false,
        }
    }

    pub fn list_items(
        invitations: &ContactInvitations, ctx: &mut Context, rooms: Vec<Instance<ChatRoom>>,
        profiles: Vec<Instance<Profile>>, reads: Vec<Instance<RoomReadState>>, features: Vec<ProfileFeature>, query: &str,
    ) -> Vec<ListItem> {
        let me = ctx.air.me();
        let query = query.to_lowercase();
        let profiles = profiles.into_iter().filter_map(|instance| {
            let profile = instance.pending().visible(ctx);
            Some((profile.name?, profile.username.clone()))
        }).collect::<HashMap<Name, String>>();
        let reads = reads.into_iter().filter_map(|instance| {
            let read = instance.pending();
            (read.owner == me).then(|| (read.room, read.clone()))
        }).collect::<HashMap<_, _>>();
        let mut entries = rooms.into_iter().filter_map(|instance| {
                let id = instance.id();
                let room = RoomView::new(ctx, &instance);
                if !room.visible(me) {return None;}
                let status = room.acceptance(me);
                if status == Some(false) {return None;}
                let chat = Flow::from(Page::messaging(
                    ctx, invitations, instance.clone(), None, features.clone(),
                ));
                if status.is_none() {
                    let name = room.direct_contact(me)?;
                    let profile = PublicProfile::find(&ctx.air, name);
                    let mut text = format!("message request tap to preview {name}");
                    if let Some(profile) = &profile {text.push_str(&format!(" {}", profile.pending().username));}
                    let text = text.to_lowercase();
                    return query.split_whitespace().all(|term| text.contains(term)).then(|| (
                        room.messages(me).last().map_or(0, |message| message.timestamp), id,
                        ListItem {
                            avatar: profile.map(|profile| profile.pending().avatar.clone()),
                            title: "Message request".into(), subtitle: "Tap to preview".into(),
                            secondary: None, action: Some(Action::flow(chat)), badge: true, flair: None,
                        },
                    ));
                }
                let members = room.members.iter().copied()
                    .filter(|name| *name != me).collect::<Vec<_>>();
                let name = room.name(ctx);
                let avatar = if let Some(group) = &room.group {
                    group.photo.clone()
                } else {
                    Profile::from_name(ctx, members.first().copied().unwrap_or(me)).pending().visible(ctx).avatar
                };
                let (timestamp, last) = match room.messages(me).last() {
                    Some(last) => (last.timestamp, last.preview(ctx, room.group.is_some())),
                    None => (0, "No messages yet.".into()),
                };
                let unread = !matches!(&room, crate::messages::RoomView::Left(_)) && RoomReadState::unread(&room, me, reads.get(&id)).next().is_some();
                let mut text = format!("{name} {last}");
                for member in &room.members {
                    text.push_str(&format!(" {member}"));
                    if let Some(username) = profiles.get(member) {
                        text.push_str(&format!(" {username}"));
                    }
                }
                let text = text.to_lowercase();
                query.split_whitespace().all(|term| text.contains(term)).then(|| (
                    timestamp, id,
                    ListItem::avatar(avatar, &name, &last, None, Some(Action::flow(chat)), unread, None),
                ))
        }).collect::<Vec<_>>();
        entries.sort_by_key(|(timestamp, id, _)| (std::cmp::Reverse(*timestamp), *id));
        entries.into_iter().map(|(_, _, entry)| entry).collect()
    }
}

#[derive(Debug, Default)]
pub struct ApprovedSend {
    text: Option<String>,
    attachments: Vec<SendEvent>,
    typing: Option<Instance<ChatRoom>>,
}

impl ApprovedSend {
    pub fn typing(&mut self, ctx: &Context, room: &Instance<ChatRoom>, active: bool) {
        if !active {self.stop_typing(); return;}
        let mut room = room.clone();
        if !room.pending().typing.contains(&ctx.air.me()) {room.send(ChatRoomAction::Typing(true));}
        self.typing = Some(room);
    }

    pub fn stop_typing(&mut self) {
        if let Some(mut room) = self.typing.take() {room.send(ChatRoomAction::Typing(false));}
    }

    pub fn get(ctx: &Context, room: Id) -> Rc<RefCell<ApprovedSend>> {
        let sending = ctx.resource_or_default::<SendStates>();
        let mut sending = sending.borrow_mut();
        sending.retain(|_, state| state.strong_count() > 0);
        let key = (ctx.air.me(), room);
        if let Some(state) = sending.get(&key).and_then(Weak::upgrade) {return state;}
        let state = Rc::new(RefCell::new(ApprovedSend::default()));
        sending.insert(key, Rc::downgrade(&state));
        state
    }

    pub fn send_text(
        mut room: Instance<ChatRoom>, approved: Rc<RefCell<ApprovedSend>>,
    ) -> impl crate::design_system::SendFn {
        move |ctx: &mut Context, value: &mut String| {
            if !value.is_empty() && crate::Moderation::restriction(ctx).is_none()
                && room.pending().can_message(ctx)
                && approved.borrow_mut().text(value) {
                room.send(ChatRoomAction::SendMessage(Id::random(), value.to_string()));
            }
        }
    }

    pub fn events(
        ctx: &mut Context, theme: &Theme, mut room: Instance<ChatRoom>,
        approved: Rc<RefCell<ApprovedSend>>,
    ) -> Box<dyn crate::design_system::PageEvent> {
        let event_theme = theme.clone();
        if crate::Moderation::restriction(ctx).is_some() || !room.pending().can_message(ctx) {
            approved.borrow_mut().stop_typing();
        }
        Box::new(move |ctx: &mut Context, page: &mut PageView, event: &dyn DynEvent| {
            if event.is::<ptsd::navigation::NavigationEvent>()
                || matches!(event.downcast_ref::<WindowEvent>(), Some(WindowEvent::Focused(false)))
                || matches!(event.downcast_ref::<ptsd::events::TextInput>(),
                    Some(ptsd::events::TextInput::Focused(false))) {
                approved.borrow_mut().stop_typing();
            }
            let text = event.downcast_ref::<TextInputEvent>();
            let send = event.downcast_ref::<SendEvent>();
            let capture = event.downcast_ref::<MessageBarEvent>() == Some(&MessageBarEvent::Capture);
            if text.is_none() && send.is_none() && !capture {return false;}
            let allowed = crate::Moderation::restriction(ctx).is_none() && room.pending().can_message(ctx);
            if let Some(TextInputEvent::Submit {id}) = text {
                let Some((field, _)) = page.composer_state() else {return true;};
                if *id != field {return false;}
                approved.borrow_mut().stop_typing();
                if !allowed {
                    let reason = crate::Moderation::restriction(ctx)
                        .unwrap_or_else(|| "You cannot send messages in this conversation.".into());
                    page.composer_error(ctx, Some(reason));
                    return true;
                }
                let Some(draft) = page.composer_draft() else {return true;};
                if draft.preparing || (draft.text.is_empty() && draft.attachments.is_empty()) {return true;}
                page.composer_error(ctx, None);
                approved.borrow_mut().approve(&draft);
                if !page.composer_commit(ctx, &draft) {
                    approved.borrow_mut().clear();
                    page.composer_error(ctx, Some("Your message changed. Press Send again.".into()));
                }
                return true;
            }
            if let Some(text) = text && let Some((field, focused)) = page.composer_state() {
                match text {
                    TextInputEvent::Changed {id, value} if *id == field => {
                        if page.focused() && allowed && focused {
                            approved.borrow_mut().typing(ctx, &room, !value.is_empty());
                        } else {approved.borrow_mut().stop_typing();}
                    }
                    TextInputEvent::Submit {id} if *id == field => approved.borrow_mut().stop_typing(),
                    _ => {}
                }
            }
            if capture {
                approved.borrow_mut().stop_typing();
                if !allowed {return true;}
                let camera = Page::camera(|ctx: &mut Context, photo: Photo| {
                    ctx.emit(ptsd::navigation::NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                        ctx.emit(crate::design_system::AttachmentEvent(SendEvent::Photo(photo.clone())));
                    }));
                });
                (Flow::new(vec![camera]).build(ctx, &event_theme))(
                    ctx, &event_theme,
                );
                return true;
            }
            if let Some(send) = send {
                approved.borrow_mut().stop_typing();
                if !allowed {return true;}
                if !approved.borrow_mut().attachment(send) {return true;}
                match send {
                    SendEvent::Sticker(sticker) => {
                        room.send(ChatRoomAction::SendSticker(Id::random(), sticker.clone()));
                    }
                    SendEvent::Gif(gif) => {room.send(ChatRoomAction::SendGif(Id::random(), gif.clone()));}
                    SendEvent::Photo(photo) => {room.send(ChatRoomAction::SendPhoto(Id::random(), photo.clone()));}
                    SendEvent::Video(video) => {
                        let members = room.pending().members.clone();
                        room.send(ChatRoomAction::SendVideo(Id::random(), video.share(ctx, &members)));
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
    fn drop(&mut self) {self.stop_typing();}
}

#[derive(Debug, Clone)]
struct SearchMessage {
    room: Rc<Instance<ChatRoom>>,
    id: Id,
    timestamp: u64,
    avatar: AvatarContent,
    title: String,
    preview: String,
    text: String,
}

impl SearchMessage {
    pub fn history(ctx: &mut Context, rooms: &[Instance<ChatRoom>], profiles: &[Instance<Profile>]) -> Vec<Self> {
        let me = ctx.air.me();
        let profiles = profiles.iter().filter_map(|instance| {
            let profile = instance.pending().visible(ctx);
            Some((profile.name?, profile.username.clone()))
        }).collect::<HashMap<_, _>>();
        let mut entries = Vec::new();
        for instance in rooms {
            let room = RoomView::new(ctx, instance);
            if !room.visible(me) || room.acceptance(me) != Some(true) {
                continue;
            }
            let title = room.name(ctx);
            let avatar = if let Some(group) = &room.group {group.photo.clone()} else {
                Profile::from_name(ctx, room.direct_contact(me).unwrap_or(me)).pending().visible(ctx).avatar
            };
            let instance = Rc::new(instance.clone());
            for message in room.messages(me) {
                let preview = message.preview_with(me, room.group.is_some(), |name| {
                    profiles.get(&name).cloned().unwrap_or_else(|| name.to_string())
                });
                entries.push(SearchMessage {
                    room: instance.clone(), id: message.id, timestamp: message.timestamp,
                    avatar: avatar.clone(), title: title.clone(),
                    text: preview.to_lowercase(), preview,
                });
            }
        }
        entries.sort_by_cached_key(|entry| {
            (std::cmp::Reverse(entry.timestamp), entry.room.id(), entry.id)
        });
        entries
    }

    pub fn excerpt(&self, terms: &[&str]) -> String {
        let text = self.preview.split_whitespace().collect::<Vec<_>>().join(" ");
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
        format!("{}{}{}", if start > 0 {"…"} else {""},
            characters[start..end].iter().collect::<String>(),
            if end < characters.len() {"…"} else {""})
    }

    pub fn item(&self, invitations: &ContactInvitations, terms: &[&str], features: Vec<ProfileFeature>) -> ListItem {
        let timestamp = ptsd::utils::Timestamp::from_u64(self.timestamp);
        let room = self.room.clone();
        let id = self.id;
        let invitations = invitations.clone();
        let action = Action::custom(move |ctx: &mut Context, theme: &Theme| {
            // A result can become stale between its last refresh and the tap.
            let visible = {
                let data = RoomView::new(ctx, room.as_ref());
                let me = ctx.air.me();
                if !data.visible(me)
                    || data.acceptance(ctx.air.me()) != Some(true) {return;}
                data.messages(me).any(|message| message.id == id)
            };
            if visible {
                Flow::new(vec![Page::messaging(
                    ctx, &invitations, room.as_ref().clone(), Some(id), features.clone(),
                )]).show(ctx, theme);
            }
        });
        ListItem::avatar(self.avatar.clone(), &self.title, &format!("{} · {}\n{}",
            timestamp.date(), timestamp.time(), self.excerpt(terms)), None, Some(action), false, None)
    }
}
