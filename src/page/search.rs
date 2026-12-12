use prism::air::{Id, Instance, Name};
use prism::Context;

use std::{collections::HashMap, rc::Rc};

use crate::design_system::{AvatarContent, Theme};
use crate::items::{Action, Display, ListItem};
use crate::messages::{ChatRoom, RoomView, MessageRequest, MessageRequestStatus, MessageRequests, RoomReadState};
use crate::profiles::{Profile, PublicProfile};
use crate::{ContactInvitations, Flow, ListWatch, Page, ProfileFeature};

#[derive(Debug, Clone)]
pub enum SearchSource {
    Contacts(ListWatch<Profile>),
    Messages((ListWatch<ChatRoom>, ListWatch<Profile>, ListWatch<RoomReadState>, ListWatch<MessageRequest>)),
}
impl SearchSource {
    pub fn label(&self) -> &'static str {
        match self {SearchSource::Contacts(_) => "Contacts", SearchSource::Messages(_) => "Messages"}
    }

    pub fn contact_items(
        invitations: &ContactInvitations, ctx: &mut Context,
        profiles: Vec<Instance<Profile>>, features: Vec<ProfileFeature>,
    ) -> Vec<ListItem> {
        SearchEntry::contacts(invitations, ctx, profiles, features).into_iter()
            .map(|entry| entry.item).collect()
    }

    pub fn message_items(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, rooms: Vec<Instance<ChatRoom>>,
        profiles: Vec<Instance<Profile>>, reads: Vec<Instance<RoomReadState>>, features: Vec<ProfileFeature>,
    ) -> Vec<ListItem> {
        SearchEntry::messages(invitations, ctx, theme, rooms, profiles, reads, features).into_iter()
            .map(|entry| entry.item).collect()
    }

    pub fn page(self, invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Page {
        let invitations = invitations.clone();
        match self {
            SearchSource::Contacts(watch) => Page::search("Contacts", (watch, ListWatch::<PublicProfile>::default()),
                move |ctx, _, (profiles, _), query| {
                    let entries = SearchEntry::contacts(&invitations, ctx, profiles, features.clone());
                    SearchEntry::filter(&invitations, &entries, &[], true, query, features.clone())
                }),
            SearchSource::Messages(watch) => Page::search("Messages", (watch, ListWatch::<PublicProfile>::default()),
                move |ctx, theme, ((rooms, profiles, reads, _), _), query| {
                    let history = SearchMessage::history(ctx, theme, &rooms, &profiles);
                    let entries = SearchEntry::messages(
                        &invitations, ctx, theme, rooms, profiles, reads, features.clone(),
                    );
                    SearchEntry::filter(&invitations, &entries, &history, false, query, features.clone())
                }),
        }
    }
}

#[derive(Debug, Clone)]
struct SearchEntry {
    item: ListItem,
    text: String,
}
impl SearchEntry {
    pub fn filter(
        invitations: &ContactInvitations, entries: &[Self], history: &[SearchMessage],
        contacts: bool, query: &str, features: Vec<ProfileFeature>,
    ) -> Vec<Display> {
        let query = query.to_lowercase();
        let terms = query.split_whitespace().collect::<Vec<_>>();
        let items: Vec<_> = entries.iter()
            .filter(|entry| terms.iter().all(|term| entry.text.contains(term)))
            .map(|entry| entry.item.clone()).collect();
        let empty = match (contacts, terms.is_empty()) {
            (true, true) => "No contacts yet.", (true, false) => "No matching contacts.",
            (false, true) => "No messages yet.",
            (false, false) => "No matching conversations or messages.",
        };
        if contacts || terms.is_empty() {return vec![Display::list(None, items, Some(empty))];}
        let messages: Vec<_> = history.iter()
            .filter(|entry| terms.iter().all(|term| entry.text.contains(term)))
            .map(|entry| entry.item(invitations, &terms, features.clone())).collect();
        if items.is_empty() && messages.is_empty() {
            return vec![Display::list(None, vec![], Some(empty))];
        }
        let mut sections = Vec::new();
        if !items.is_empty() {sections.push(Display::list(Some("Conversations"), items, None));}
        if !messages.is_empty() {sections.push(Display::list(Some("Messages"), messages, None));}
        sections
    }

    pub fn contacts(
        invitations: &ContactInvitations, ctx: &mut Context,
        profiles: Vec<Instance<Profile>>, features: Vec<ProfileFeature>,
    ) -> Vec<SearchEntry> {
        let me = ctx.air.me();
        let mut entries = profiles.into_iter().filter_map(|mut instance| {
            let name = instance.pending().name?;
            if name == me {return None;}
            let view = Flow::new(vec![Page::profile(invitations, ctx, &mut instance, features.clone())]);
            let profile = instance.pending().visible(ctx);
            Some((name, SearchEntry {
                text: format!("{} {}", profile.username, name).to_lowercase(),
                item: ListItem::avatar(profile.avatar.clone(), &profile.username,
                    &profile.name(), None, Some(Action::flow(view)), false, None),
            }))
        }).collect::<Vec<_>>();
        entries.sort_by_cached_key(|(name, entry)| (entry.item.title.to_lowercase(), *name));
        entries.into_iter().map(|(_, entry)| entry).collect()
    }

    pub fn messages(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, rooms: Vec<Instance<ChatRoom>>,
        profiles: Vec<Instance<Profile>>, reads: Vec<Instance<RoomReadState>>, features: Vec<ProfileFeature>,
    ) -> Vec<SearchEntry> {
        let me = ctx.air.me();
        let requests = MessageRequests::new(&ctx.air, &ctx.hardware);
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
                let status = requests.status(&room);
                if status == MessageRequestStatus::Declined {return None;}
                let chat = Flow::from(Page::messaging(
                    ctx, invitations, instance.clone(), None, features.clone(),
                ));
                if status == MessageRequestStatus::Pending {
                    let name = room.direct_contact(me)?;
                    let public = PublicProfile::from_name(ctx, name);
                    let (username, avatar) = public.as_ref().map(|profile| {
                        let profile = profile.pending();
                        (profile.username.clone(), profile.avatar.clone())
                    }).unwrap_or_default();
                    let timestamp = room.messages(me).last().map_or(0, |message| message.timestamp);
                    return Some((timestamp, id, SearchEntry {
                        text: format!("message request tap to preview {name} {username}").to_lowercase(),
                        item: ListItem::avatar(avatar, "Message request", "Tap to preview",
                            None, Some(Action::flow(chat)), true, None),
                    }));
                }
                let members = room.members.iter().copied()
                    .filter(|name| *name != me).collect::<Vec<_>>();
                let name = room.name(ctx);
                let avatar = if room.is_group() {
                    room.group_details().photo
                } else {
                    let profile = Profile::from_name(ctx, members.first().copied().unwrap_or(me));
                    profile.pending().visible(ctx).avatar
                };
                let (timestamp, last) = match room.messages(me).last() {
                    Some(last) => (last.timestamp, last.preview(ctx, room.is_group())),
                    None => (0, "No messages yet.".into()),
                };
                let unread = !room.is_left() && RoomReadState::unread(&room, me, reads.get(&id)).next().is_some();
                let mut text = format!("{name} {last}");
                for member in &room.members {
                    text.push_str(&format!(" {member}"));
                    if let Some(username) = profiles.get(member) {
                        text.push_str(&format!(" {username}"));
                    }
                }
                Some((timestamp, id, SearchEntry {
                    text: text.to_lowercase(),
                    item: ListItem::avatar(avatar, &name, &last, None, Some(Action::flow(chat)), unread, None),
                }))
        }).collect::<Vec<_>>();
        entries.sort_by_key(|(timestamp, id, _)| (std::cmp::Reverse(*timestamp), *id));
        entries.into_iter().map(|(_, _, entry)| entry).collect()
    }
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
    pub fn history(ctx: &mut Context, theme: &Theme, rooms: &[Instance<ChatRoom>], profiles: &[Instance<Profile>]) -> Vec<Self> {
        let me = ctx.air.me();
        let requests = MessageRequests::new(&ctx.air, &ctx.hardware);
        let profiles = profiles.iter().filter_map(|instance| {
            let profile = instance.pending().visible(ctx);
            Some((profile.name?, profile.username.clone()))
        }).collect::<HashMap<_, _>>();
        let mut entries = Vec::new();
        for instance in rooms {
            let room = RoomView::new(ctx, instance);
            if !room.visible(me) || requests.status(&room) != MessageRequestStatus::Accepted {
                continue;
            }
            let title = room.name(ctx);
            let avatar = if room.is_group() {room.group_details().photo} else {
                let name = room.direct_contact(me).unwrap_or(me);
                Profile::from_name(ctx, name).pending().visible(ctx).avatar
            };
            let instance = Rc::new(instance.clone());
            for message in room.messages(me) {
                let preview = message.preview_with(me, room.is_group(), |name| {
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
        let index = text.chars().take_while(|character| {
            bytes += character.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= matched
        }).count();
        let characters = text.chars().collect::<Vec<_>>();
        let start = index.saturating_sub(16);
        let end = (start + 100).min(characters.len());
        format!("{}{}{}", if start > 0 {"…"} else {""},
            characters[start..end].iter().collect::<String>(),
            if end < characters.len() {"…"} else {""})
    }

    pub fn item(&self, invitations: &ContactInvitations, terms: &[&str], features: Vec<ProfileFeature>) -> ListItem {
        let timestamp = ptsd::utils::Timestamp::from_u64(self.timestamp);
        let subtitle = format!("{} · {}\n{}",
            timestamp.date(), timestamp.time(), self.excerpt(terms));
        let room = self.room.clone();
        let id = self.id;
        let invitations = invitations.clone();
        let action = Action::custom(move |ctx: &mut Context, theme: &Theme| {
            // A result can become stale between its last refresh and the tap.
            let visible = {
                let data = RoomView::new(ctx, room.as_ref());
                let me = ctx.air.me();
                if !data.visible(me)
                    || MessageRequests::state(ctx, &data) != MessageRequestStatus::Accepted {return;}
                data.messages(me).any(|message| message.id == id)
            };
            if visible {
                let page = Page::messaging(ctx, &invitations, room.as_ref().clone(), Some(id), features.clone());
                let mut flow = Flow::new(vec![page]);
                (flow.build(ctx, theme))(ctx, theme);
            }
        });
        ListItem::avatar(self.avatar.clone(), &self.title, &subtitle, None, Some(action), false, None)
    }
}
