use air::{Contract, Id, Metadata, Name};
use air_live::{Air, Instance};
use serde::{Deserialize, Serialize};

use std::{cmp::Reverse, collections::{BTreeMap, BTreeSet}, rc::Rc};

use crate::{Action, Activity, Context, Data, Display, Image, ListItem, Outcome, Tone, Value, Visual};
use super::{media::Media, profile::{Block, Profile, PublicProfile}};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MessageContent {
    Text(String), Media(Id), MemberAdded(Name), MemberLeft(Name), System(String),
}
impl MessageContent {
    pub fn is_system(&self) -> bool {
        matches!(self, MessageContent::System(_) | MessageContent::MemberAdded(_) | MessageContent::MemberLeft(_))
    }
    fn summary(&self) -> &str {
        match self {
            MessageContent::Text(t) | MessageContent::System(t) => t,
            MessageContent::Media(_) => "Media",
            MessageContent::MemberAdded(_) | MessageContent::MemberLeft(_) => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Message {
    pub body: MessageContent,
    pub author: Name,
    pub timestamp: u64,
    pub hidden_from: Vec<Name>,
    pub id: Id,
}
impl Message {
    pub fn text(&self) -> &str {self.body.summary()}
    fn is_gif_url(text: &str) -> bool {
        let text = text.trim();
        if text.chars().any(char::is_whitespace) {return false;}
        let Some(rest) = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")) else {
            return false;
        };
        let Some((host, path)) = rest.split_once('/') else {return false;};
        let Some(path) = path.split(['?', '#']).next() else {return false;};
        path.to_ascii_lowercase().ends_with(".gif") || matches!(
            host.to_ascii_lowercase().as_str(),
            "giphy.com" | "www.giphy.com" | "i.giphy.com" | "media.giphy.com"
        )
    }
    fn preview(&self, air: &Air, me: Name, group: bool) -> Option<String> {
        let text = match &self.body {
            MessageContent::System(t) => return Some(t.clone()),
            MessageContent::MemberAdded(n) => return Some(if *n == me {"You were added".into()}
                else {format!("{} was added", Profile::username(air, *n))}),
            MessageContent::MemberLeft(n) => return Some(if *n == me {"You left".into()}
                else {format!("{} left", Profile::username(air, *n))}),
            MessageContent::Text(t) if Message::is_gif_url(t) => "GIF".into(),
            MessageContent::Text(t) => t.clone(),
            MessageContent::Media(id) => Media::preview(air, *id)?,
        };
        Some(if self.author == me {format!("You: {text}")}
        else if group {format!("{}: {text}", Profile::username(air, self.author))}
        else {text})
    }
}

#[derive(Debug, Clone, Hash, Serialize, Deserialize)]
pub enum ChatRoomAction {
    Send(Id, MessageContent), DeleteMessage(Id),
    CreateGroup, RenameGroup(String), SetGroupPhoto(Option<Media>),
    AddMember(Name), LeaveGroup, Respond(bool), Typing(bool),
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GroupDetails {
    pub name: String,
    pub photo: Option<Media>,
}
impl Default for GroupDetails {
    fn default() -> GroupDetails {GroupDetails {name: "Group message".into(), photo: None}}
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatRoom {
    pub members: Vec<Name>,
    pub typing: Vec<Name>,
    pub messages: Vec<Message>,
    pub id: Id,
    pub group: Option<GroupDetails>,
    pub previous: Vec<Id>,
    pub left: Option<Name>,
    accepted: BTreeMap<Name, bool>,
}
impl Contract for ChatRoom {
    type Message = ChatRoomAction;
    type Init = (Id, Option<GroupDetails>, Vec<Name>, Vec<Id>, BTreeMap<Name, bool>);
    type Result = Option<Id>;

    fn id() -> Id {Id::hash("ChatRoom.v4")}
    fn init(
        (id, group, mut members, previous, mut accepted): (
            Id, Option<GroupDetails>, Vec<Name>, Vec<Id>, BTreeMap<Name, bool>,
        ),
        metadata: Metadata,
    ) -> ChatRoom {
        if !members.contains(&metadata.signer) {members.insert(0, metadata.signer);}
        let mut seen = BTreeSet::new();
        members.retain(|n| seen.insert(*n));
        accepted.insert(metadata.signer, true);
        ChatRoom {
            members, typing: Vec::new(), messages: Vec::new(), id, group, previous,
            left: None, accepted,
        }
    }
    fn apply(&mut self, message: ChatRoomAction, metadata: Metadata) -> Option<Id> {
        if !self.members.contains(&metadata.signer) {return None;}
        if self.left.is_some() && !matches!(message, ChatRoomAction::Respond(false)) {return None;}
        match message {
            ChatRoomAction::Respond(v) => {
                let prev = self.accepted.insert(metadata.signer, v);
                if !v {self.typing.retain(|n| *n != metadata.signer);}
                if v && prev != Some(true) && self.group.is_some()
                    && let Some(i) = self.messages.iter()
                        .rposition(|m| m.body == MessageContent::MemberAdded(metadata.signer))
                {
                    let mut msg = self.messages.remove(i);
                    msg.timestamp = metadata.timestamp;
                    self.messages.push(msg);
                }
            }
            ChatRoomAction::Typing(active) => {
                self.typing.retain(|n| *n != metadata.signer);
                if active && self.acceptance(metadata.signer) == Some(true) {
                    self.typing.push(metadata.signer);
                    self.typing.sort_unstable();
                }
            }
            ChatRoomAction::Send(_, MessageContent::MemberAdded(_) | MessageContent::MemberLeft(_)) => {}
            ChatRoomAction::Send(id, body) => {
                let id = Id::hash(&(metadata.signer, id));
                if self.messages.iter().any(|m| m.id == id) {return None;}
                if !body.is_system() {self.typing.retain(|n| *n != metadata.signer);}
                self.messages.push(Message {
                    author: metadata.signer, timestamp: metadata.timestamp, body, id,
                    hidden_from: Vec::new(),
                });
                return Some(id);
            }
            ChatRoomAction::DeleteMessage(id) => {
                if let Some(i) = self.messages.iter().position(|m| m.id == id)
                    && !self.messages[i].body.is_system()
                {
                    if self.messages[i].author == metadata.signer {self.messages.remove(i);}
                    else if !self.messages[i].hidden_from.contains(&metadata.signer) {
                        self.messages[i].hidden_from.push(metadata.signer);
                    }
                }
            }
            ChatRoomAction::CreateGroup if self.members.len() == 1 && self.messages.is_empty() => {
                self.group.get_or_insert_with(GroupDetails::default);
            }
            ChatRoomAction::RenameGroup(n) => if let Some(g) = &mut self.group {g.name = n;},
            ChatRoomAction::SetGroupPhoto(p) => if let Some(g) = &mut self.group {g.photo = p;},
            ChatRoomAction::AddMember(r) if (self.group.is_some() || self.members.len() == 1)
                && !self.members.contains(&r) => {
                self.members.push(r);
                if self.group.is_some() {
                    self.append_system(MessageContent::MemberAdded(r), metadata);
                }
            }
            ChatRoomAction::LeaveGroup if self.group.is_some() => {
                self.members.retain(|n| *n != metadata.signer);
                self.typing.retain(|n| *n != metadata.signer);
                self.left = Some(metadata.signer);
                self.append_system(MessageContent::MemberLeft(metadata.signer), metadata);
            }
            _ => {}
        }
        None
    }
}
impl ChatRoom {
    fn acceptance(&self, owner: Name) -> Option<bool> {
        self.accepted.get(&owner).copied()
    }
    fn can_send(&self, air: &Air) -> bool {
        let tip = ChatRoom::chain(air, self.id).unwrap().0;
        let room = tip.pending();
        let me = air.me();
        room.members.contains(&me) && room.acceptance(me) == Some(true)
            && room.direct_contact(me).filter(|name| *name != me).is_none_or(|name| {
                !Block::blocked(air, me, name) && !Block::blocked(air, name, me)
            })
    }
    fn validate_members(air: &Air, members: &[Name]) -> Result<(), String> {
        let me = air.me();
        for &member in members {
            if Block::blocked(air, member, me) {
                return Err(format!("{} blocked you. You cannot add them.", Profile::username(air, member)));
            }
            if Block::blocked(air, me, member) {
                return Err(format!("Unblock {} before adding them.", Profile::username(air, member)));
            }
        }
        Ok(())
    }
    fn direct_contact(&self, me: Name) -> Option<Name> {
        if self.group.is_some() || !self.members.contains(&me) {return None;}
        let c = self.members.iter().copied().find(|n| *n != me).unwrap_or(me);
        self.members.iter().all(|n| *n == me || *n == c).then_some(c)
    }
    fn visible_messages<'a>(&'a self, me: Name, hidden: Option<&'a RoomMessageIds>) -> impl DoubleEndedIterator<Item = &'a Message> {
        self.messages.iter().filter(move |m| {
            !m.hidden_from.contains(&me) && hidden.is_none_or(|set| !set.ids.contains(&m.id))
        })
    }
    fn append_system(&mut self, body: MessageContent, metadata: Metadata) {
        let id = Id::hash(&("GroupNotice.v1", self.id, metadata.signer, metadata.timestamp, &body, self.messages.len()));
        self.messages.push(Message {
            author: metadata.signer, timestamp: metadata.timestamp,
            body, id, hidden_from: Vec::new(),
        });
    }
    fn grouped(air: &Air) -> Vec<(Instance<ChatRoom>, Vec<Instance<ChatRoom>>)> {
        let me = air.me();
        let mut groups: BTreeMap<Id, Vec<Instance<ChatRoom>>> = BTreeMap::new();
        for i in air.instances::<ChatRoom>().list().into_values() {
            let root = {
                let r = i.pending();
                if !r.members.contains(&me) && r.left != Some(me) {continue;}
                r.previous.first().copied().unwrap_or(i.id())
            };
            groups.entry(root).or_default().push(i);
        }
        groups.into_values().map(|mut list| {
            list.sort_by_key(|i| (i.pending().previous.len(), i.id()));
            let old: BTreeSet<Id> = list.iter().flat_map(|i| i.pending().previous.clone()).collect();
            let tip = list.iter().enumerate().filter(|(_, i)| !old.contains(&i.id()))
                .max_by_key(|(_, i)| (i.pending().previous.len(), Reverse(i.id())))
                .map(|(idx, _)| idx).unwrap_or(list.len() - 1);
            (list.remove(tip), list)
        }).collect()
    }
    fn chain(air: &Air, id: Id) -> Option<(Instance<ChatRoom>, Vec<Instance<ChatRoom>>)> {
        ChatRoom::grouped(air).into_iter().find(|(tip, hist)| {
            tip.id() == id || tip.pending().id == id
                || hist.iter().any(|i| i.id() == id || i.pending().id == id)
        })
    }
    fn all_instances<'a>(tip: &'a Instance<ChatRoom>, hist: &'a [Instance<ChatRoom>]) -> Vec<&'a Instance<ChatRoom>> {
        let mut chain: Vec<_> = hist.iter().collect();
        chain.push(tip);
        chain.sort_by_key(|i| (i.pending().previous.len(), i.id()));
        chain
    }
    fn writable(&self, air: &Air) -> Instance<ChatRoom> {
        let (me, cur) = (air.me(), ChatRoom::chain(air, self.id).unwrap().0);
        let create = {
            let r = cur.pending();
            (r.left.is_some() && r.members.contains(&me)).then(|| {
                let mut prev = r.previous.clone();
                prev.push(cur.id());
                let mut accepted = r.accepted.clone();
                accepted.retain(|n, _| r.members.contains(n));
                (r.group.clone(), r.members.clone(), prev, accepted)
            })
        };
        let Some((group, members, prev, accepted)) = create else {return cur;};
        let next = air.instances::<ChatRoom>().create((Id::random(), group, members.clone(), prev, accepted));
        next.notify(cur.notifications_enabled());
        cur.notify(false);
        for m in members {
            if m == me {continue;}
            PublicProfile::share_with(air, m);
            next.share(m);
        }
        next
    }
    fn title_for(&self, air: &Air) -> String {
        if let Some(g) = &self.group {return g.name.clone();}
        let me = air.me();
        let m = if self.members.len() == 1 {self.members[0]}
            else {*self.members.iter().find(|n| **n != me).unwrap()};
        if m == me {format!("{} (You)", Profile::username(air, m))} else {Profile::username(air, m)}
    }
    fn avatar_for(&self, air: &Air) -> Option<Image> {
        if let Some(g) = &self.group {g.photo.as_ref().and_then(Media::image)}
        else {self.direct_contact(air.me()).and_then(|c| Profile::for_air(air, c).avatar_image())}
    }
    fn visual_for(&self, air: &Air) -> Option<Visual> {
        if self.group.is_some() {
            Some(self.avatar_for(air).map(Visual::Image).unwrap_or_else(|| Visual::Icon("group".into())))
        } else {self.direct_contact(air.me()).map(Visual::Identity)}
    }
    fn all_messages(&self, air: &Air) -> Vec<Message> {
        let (me, (tip, hist)) = (air.me(), ChatRoom::chain(air, self.id).unwrap());
        let hidden = RoomMessageIds::find(air, RoomMessageIds::hidden_key(&tip));
        let hidden = hidden.as_ref().map(Instance::pending);
        let chain = ChatRoom::all_instances(&tip, &hist);
        let mut accepted = BTreeSet::new();
        let mut gens: BTreeMap<usize, Vec<&Instance<ChatRoom>>> = BTreeMap::new();
        for i in chain {
            let r = i.pending();
            accepted.extend(r.accepted.iter().filter(|&(_, &v)| v).map(|(&n, _)| n));
            gens.entry(r.previous.len()).or_default().push(i);
        }
        let (mut seen, mut out) = (BTreeSet::new(), Vec::new());
        for list in gens.into_values() {
            let concurrent = list.len() > 1;
            let mut batch: Vec<Message> = list.into_iter()
                .flat_map(|i| i.pending().visible_messages(me, hidden.as_deref())
                    .filter(|m| !matches!(&m.body, MessageContent::MemberAdded(n) if !accepted.contains(n)))
                    .cloned().collect::<Vec<_>>()).collect();
            if concurrent {batch.sort_by_key(|m| (m.timestamp, m.id));}
            out.extend(batch.into_iter().filter(|m| seen.insert(m.id)));
        }
        out
    }
    fn unread_ids(&self, air: &Air) -> Vec<Id> {
        let me = air.me();
        if self.left == Some(me) {return Vec::new();}
        let (tip, hist) = ChatRoom::chain(air, self.id).unwrap();
        let ids: BTreeSet<Id> = ChatRoom::all_instances(&tip, &hist).into_iter().map(Instance::id).collect();
        let mut read = BTreeSet::new();
        for i in air.instances::<RoomMessageIds>().list().into_values() {
            let s = i.pending();
            if s.owner == me && ids.contains(&s.room) {read.extend(s.ids.iter().copied());}
        }
        self.all_messages(air).into_iter()
            .filter(|m| (m.author != me || matches!(m.body, MessageContent::System(_))) && !read.contains(&m.id))
            .map(|m| m.id).collect()
    }
    fn is_muted_air(&self, air: &Air) -> bool {
        match self.direct_contact(air.me()) {
            Some(c) => Mute::is_muted_air(air, c),
            None => ChatRoom::chain(air, self.id).unwrap().0.notifications_muted(),
        }
    }
    pub fn is_unread(&self, air: &Air) -> bool {
        let me = air.me();
        if self.left == Some(me) || self.is_muted_air(air) {return false;}
        match self.acceptance(me) {
            Some(false) => false,
            None => true,
            Some(true) => !self.unread_ids(air).is_empty(),
        }
    }
    fn preview(&self, air: &Air) -> Option<String> {
        let me = air.me();
        if self.acceptance(me).is_none() {
            return Some(if self.is_group() {
                format!("{} sent you a group request", self.request_sender_air(air).0)
            } else {
                "Sent you a message request".into()
            });
        }
        if self.left == Some(me) {return Some("You left this group".into());}
        let typing = self.typing_names(air);
        if !typing.is_empty() {
            return Some(match typing.as_slice() {
                [one] => format!("{one} is typing..."),
                [first, second] => format!("{first} and {second} are typing..."),
                _ => format!("{} and {} others are typing...", typing[0], typing.len() - 1),
            });
        }
        self.all_messages(air).into_iter().next_back().map_or_else(
            || Some("No messages yet.".into()), |m| m.preview(air, me, self.is_group()),
        )
    }

    pub fn find_direct(air: &Air, recipient: Name) -> Option<Instance<ChatRoom>> {
        let me = air.me();
        air.instances::<ChatRoom>().list().into_values().filter(|i| {
            let r = i.pending();
            r.group.is_none() && r.left.is_none() && r.members.contains(&me)
                && r.members.contains(&recipient) && r.members.iter().all(|n| *n == me || *n == recipient)
        }).min_by_key(|i| (i.pending().messages.is_empty(), i.id()))
    }
    pub fn direct(ctx: &Context, recipient: Name) -> Option<ChatRoom> {
        ChatRoom::find_direct(&ctx.air(), recipient).map(|r| r.pending().clone())
    }
    pub fn get(ctx: &Context, id: Id) -> ChatRoom {ChatRoom::chain(&ctx.air(), id).unwrap().0.pending().clone()}
    pub fn list(air: &Air) -> Vec<ChatRoom> {
        let me = air.me();
        let mut rooms: Vec<ChatRoom> = ChatRoom::grouped(air).into_iter()
            .map(|(tip, _)| tip.pending().clone())
            .filter(|r| r.acceptance(me) != Some(false)).collect();
        rooms.sort_by_cached_key(|r| (Reverse(r.last_message_time(air).unwrap_or(0)), r.id));
        rooms
    }
    pub fn last_message_time(&self, air: &Air) -> Option<u64> {
        self.all_messages(air).last().map(|message| message.timestamp)
    }
    pub fn has_unread_air(air: &Air) -> bool {ChatRoom::list(air).into_iter().any(|r| r.is_unread(air))}
    pub fn has_unread(ctx: &Context) -> bool {ChatRoom::has_unread_air(&ctx.air())}
    pub fn start(ctx: &Context, mut recipients: Vec<Name>) -> Result<ChatRoom, String> {
        let (air, me) = (ctx.air(), ctx.air().me());
        recipients.retain(|n| *n != me);
        recipients.sort_unstable();
        recipients.dedup();
        let id = if recipients.len() <= 1 {
            let r = recipients.first().copied().unwrap_or(me);
            if let Some(i) = ChatRoom::find_direct(&air, r) {return Ok(i.pending().clone());}
            Id::hash(&(me, r))
        } else {Id::random()};
        ChatRoom::validate_members(&air, &recipients)?;
        let instance = air.instances::<ChatRoom>().create((id, None, Vec::new(), Vec::new(), BTreeMap::new()));
        let muted = recipients.len() == 1 && Mute::is_muted_air(&air, recipients[0]);
        instance.notify(!muted);
        if recipients.len() > 1 {instance.clone().send(ChatRoomAction::CreateGroup);}
        let mut owners = Vec::with_capacity(recipients.len() + 1);
        owners.push(me);
        owners.extend_from_slice(&recipients);
        PublicProfile::share_group(&air, &owners, &recipients);
        for r in recipients {
            instance.share(r);
            instance.clone().send(ChatRoomAction::AddMember(r));
        }
        Ok(instance.pending().clone())
    }
    pub fn save(ctx: &Context, id: Id, values: &[Value]) -> Result<(), String> {
        let (air, room) = (ctx.air(), ChatRoom::get(ctx, id));
        let cur_photo = room.group.as_ref().and_then(|g| g.photo.clone());
        let cur_name = room.group.as_ref().map(|g| g.name.as_str()).unwrap_or_default();
        let photo = match values.first() {
            Some(Value::Data(Some(Data::Image(img)))) => Some(Some(Media::new(Data::Image(img.clone())))),
            Some(Value::Data(None)) => Some(None),
            _ => None,
        }.filter(|p| *p != cur_photo);
        let name = match values.get(1) {
            Some(Value::String(n)) if n != cur_name => Some(n.clone()),
            _ => None,
        };
        if photo.is_none() && name.is_none() {return Ok(());}
        let mut target = room.writable(&air);
        if let Some(p) = photo {target.send(ChatRoomAction::SetGroupPhoto(p));}
        if let Some(n) = name {target.send(ChatRoomAction::RenameGroup(n));}
        Ok(())
    }
    pub fn list_recent_messages(ctx: &Context, open: impl Fn(&Context, Id) -> Activity + 'static) -> Vec<ListItem> {
        let (air, open) = (ctx.air(), Rc::new(open));
        ChatRoom::list(&air).into_iter().map(|r| {
            let (id, open) = (r.id, open.clone());
            let muted = r.members.contains(&air.me()) && r.is_muted_air(&air);
            // let secondary = r.acceptance(air.me()).is_none().then(|| "Request".into());
            ListItem {
                id, title: r.title_for(&air), subtitle: r.preview(&air), secondary: None, visual: r.visual_for(&air),
                badge: r.is_unread(&air), flair: muted.then(|| ("mute".into(), Tone::Default)),
                action: Some(Action::run("Open", move |ctx| Ok(Outcome::Open(open(ctx, id))))),
            }
        }).collect()
    }
    pub fn list_contacts(ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static) -> Vec<ListItem> {
        Profile::contact_items(ctx, open)
    }
    pub fn search_items(ctx: &Context, open: impl Fn(&Context, Id) -> Activity + 'static) -> Vec<ListItem> {
        let (air, me, open) = (ctx.air(), ctx.air().me(), Rc::new(open));
        ChatRoom::list(&air).into_iter().flat_map(|r| {
            let (id, title, visual, group, open) = (r.id, r.title_for(&air), r.visual_for(&air), r.is_group(), open.clone());
            let mut subs: Vec<Option<String>> = r.all_messages(&air).into_iter().rev()
                .map(|m| m.preview(&air, me, group)).collect();
            if subs.is_empty() {subs.push(None);}
            subs.into_iter().map(move |subtitle| {
                let open = open.clone();
                ListItem {
                    id, title: title.clone(), subtitle, secondary: None, visual: visual.clone(),
                    badge: false, flair: None,
                    action: Some(Action::run("Open", move |ctx| Ok(Outcome::Open(open(ctx, id))))),
                }
            })
        }).collect()
    }

    pub fn respond(&self, ctx: &Context, accept: bool) {
        let air = ctx.air();
        let me = air.me();
        let muted = self.direct_contact(me).is_some_and(|c| Mute::is_muted_air(&air, c));
        if accept {
            for &m in &self.members {
                if m != me {PublicProfile::share_with(&air, m);}
            }
        }
        let mut instance = if accept {self.writable(&air)} else {self.instance(ctx)};
        instance.notify(accept && !muted);
        instance.send(ChatRoomAction::Respond(accept));
    }
    pub fn on_received(air: &Air, room: &Instance<ChatRoom>) {
        let (me, r) = (air.me(), room.pending());
        if r.left != Some(me) && r.acceptance(me) != Some(false) {
            match r.direct_contact(me) {
                Some(c) => room.notify(!Mute::is_muted_air(air, c)),
                None if !room.notifications_muted() => room.notify(true),
                None => {}
            }
        }
    }
    pub fn sync_group_profiles(air: &Air, shared: &mut BTreeSet<(Id, Name)>) {
        let me = air.me();
        let Some(mine) = PublicProfile::lookup(air, me) else {return;};
        let profile_id = mine.id();
        for (tip, _) in ChatRoom::grouped(air) {
            let room = tip.pending();
            if room.group.is_none() || room.left == Some(me) || !room.members.contains(&me)
                || room.acceptance(me) != Some(true) {continue;}
            for &member in &room.members {
                if member == me || Block::blocked(air, me, member) {continue;}
                if shared.insert((profile_id, member)) {mine.share(member);}
            }
        }
    }
    pub fn is_group(&self) -> bool {self.group.is_some()}
    pub fn has_accepted(&self, member: Name) -> bool {self.acceptance(member) == Some(true)}
    pub fn is_accepted_air(&self, air: &Air) -> bool {self.has_accepted(air.me())}
    pub fn is_accepted(&self, ctx: &Context) -> bool {self.is_accepted_air(&ctx.air())}
    pub fn can_send_in(&self, ctx: &Context) -> bool {self.can_send(&ctx.air())}
    pub fn typing_names(&self, air: &Air) -> Vec<String> {
        let me = air.me();
        if self.left == Some(me) || self.acceptance(me) != Some(true) {return Vec::new();}
        self.typing.iter().copied()
            .filter(|&name| name != me && self.members.contains(&name)
                && !Block::blocked(air, me, name) && !Block::blocked(air, name, me))
            .map(|name| Profile::username(air, name))
            .collect()
    }
    pub fn instance(&self, ctx: &Context) -> Instance<ChatRoom> {ChatRoom::chain(&ctx.air(), self.id).unwrap().0}
    pub fn is_muted(&self, ctx: &Context) -> bool {self.is_muted_air(&ctx.air())}
    pub fn set_muted(&self, ctx: &Context, muted: bool) {
        match self.direct_contact(ctx.air().me()) {
            Some(c) => Mute::set(ctx, c, muted),
            None => self.instance(ctx).notify(!muted),
        }
    }
    pub fn title(&self, ctx: &Context) -> String {self.title_for(&ctx.air())}
    pub fn avatar(&self, ctx: &Context) -> Option<Image> {self.avatar_for(&ctx.air())}
    fn request_sender_air(&self, air: &Air) -> (String, Visual) {
        let me = air.me();
        let sender = if self.group.is_some() {
            let (tip, hist) = ChatRoom::chain(air, self.id).unwrap();
            ChatRoom::all_instances(&tip, &hist).into_iter().rev()
                .find_map(|i| i.pending().messages.iter().rev()
                    .find(|m| m.body == MessageContent::MemberAdded(me))
                    .map(|m| m.author))
                .unwrap_or_else(|| self.members.iter().copied().find(|&m| m != me).unwrap_or(me))
        } else {
            self.direct_contact(me).unwrap()
        };
        (
            PublicProfile::lookup(air, sender).map(|profile| profile.pending().username.clone())
                .unwrap_or_else(|| Profile::short_name(sender)),
            Visual::Identity(sender),
        )
    }
    pub fn request_sender(&self, ctx: &Context) -> (String, Visual) {
        self.request_sender_air(&ctx.air())
    }
    pub fn request_text(&self, ctx: &Context) -> String {
        let kind = if self.is_group() {"group message"} else {"message"};
        format!("You received a {kind} request from\n{}", self.request_sender(ctx).0)
    }
    pub fn list_members(&self, ctx: &Context, open: impl Fn(&Context, Name) -> Activity + 'static) -> Vec<ListItem> {
        let (air, me, open) = (ctx.air(), ctx.air().me(), Rc::new(open));
        self.members.iter().map(|&m| {
            let (p, open) = (Profile::for_air(&air, m), open.clone());
            ListItem {
                id: Id::hash(&m),
                title: if m == me {format!("{} (You)", p.username)} else {p.username.clone()},
                subtitle: Some(Profile::short_name(m)), secondary: None, visual: Some(Visual::Identity(m)),
                badge: false, flair: None,
                action: Some(Action::run("Open", move |ctx| Ok(Outcome::Open(open(ctx, m))))),
            }
        }).collect()
    }
    pub fn mark_read(&self, ctx: &Context) {
        let (air, me) = (ctx.air(), ctx.air().me());
        let tip = ChatRoom::chain(&air, self.id).unwrap().0;
        let active = {let r = tip.pending(); r.left != Some(me) && r.acceptance(me) == Some(true)};
        if !active {return;}
        let unread = self.unread_ids(&air);
        if unread.is_empty() {return;}
        RoomMessageIds::record(&air, tip.id(), unread);
    }
    pub fn messages(&self, ctx: &Context) -> Vec<Message> {self.all_messages(&ctx.air())}
    pub fn confirmed_message_ids(&self, ctx: &Context) -> BTreeSet<Id> {
        let air = ctx.air();
        let (me, (tip, hist)) = (air.me(), ChatRoom::chain(&air, self.id).unwrap());
        let hidden = RoomMessageIds::find(&air, RoomMessageIds::hidden_key(&tip));
        let hidden = hidden.as_ref().map(Instance::pending);
        let media = air.instances::<Media>().list();
        let mut confirmed = BTreeSet::new();
        for instance in ChatRoom::all_instances(&tip, &hist) {
            if let Some(room) = instance.confirmed() {
                confirmed.extend(room.visible_messages(me, hidden.as_deref()).filter(|message| {
                    message.author != me || match &message.body {
                        MessageContent::Media(id) => media.get(id)
                            .is_some_and(|instance| instance.confirmed().is_some()),
                        _ => true,
                    }
                }).map(|message| message.id));
            }
        }
        confirmed
    }
    pub fn message_info(&self, ctx: &Context, message: &Message) -> Vec<(String, String)> {
        let (air, me) = (ctx.air(), ctx.air().me());
        let mine = message.author == me;
        let mut rows = vec![("Sender".into(), if mine {"You".into()} else {Profile::username(&air, message.author)})];
        if mine {
            let sent = self.confirmed_message_ids(ctx).contains(&message.id);
            rows.push(("Status".into(), if sent {"Sent"} else {"Sending..."}.into()));
        }
        rows.push((if mine {"Sent at"} else {"Received at"}.into(), message.timestamp.to_string()));
        rows
    }
    pub fn delete_for_me(ctx: &Context, room: Id, message: Id) -> Result<(), String> {
        let air = ctx.air();
        let (tip, history) = ChatRoom::chain(&air, room).ok_or("Conversation unavailable.")?;
        let found = ChatRoom::all_instances(&tip, &history).into_iter().any(|instance| {
            instance.pending().messages.iter().any(|m| m.id == message && !m.body.is_system())
        });
        if found {RoomMessageIds::record(&air, RoomMessageIds::hidden_key(&tip), vec![message]);}
        Ok(())
    }
    fn deletable_room(ctx: &Context, room: Id, message: Id) -> Option<Instance<ChatRoom>> {
        let air = ctx.air();
        let (tip, _) = ChatRoom::chain(&air, room)?;
        let current = tip.pending();
        let me = air.me();
        if current.left.is_some() || !current.members.contains(&me) {return None;}
        current.messages.iter().any(|m| {
            m.id == message && m.author == me && !m.body.is_system()
        }).then(|| tip.clone())
    }
    pub fn delete_action(room: Id, message: Id, pops: usize) -> Action {
        Action::run("Delete", move |ctx| {
            let (prompt, label, secondary) = if ChatRoom::deletable_room(ctx, room, message).is_some() {
                let everyone = Action::run("Everyone", move |ctx| {
                    if let Some(mut current) = ChatRoom::deletable_room(ctx, room, message) {
                        current.send(ChatRoomAction::DeleteMessage(message));
                    } else {
                        ChatRoom::delete_for_me(ctx, room, message)?;
                    }
                    Ok(Outcome::Back(pops))
                });
                ("Delete this message just for you or for everyone?", "Just me", everyone)
            } else {
                ("Delete this message just for you?", "Delete", Action::Cancel)
            };
            Ok(Outcome::Open(Activity::view(
                Some(Action::run(label, move |ctx| {
                    ChatRoom::delete_for_me(ctx, room, message)?;
                    Ok(Outcome::Back(pops))
                })),
                Some(secondary), None,
                move |_| ("Delete message".into(), None, vec![
                    Display::avatar(None, "delete", None),
                    Display::text(prompt),
                ]),
            )))
        })
    }
    pub fn add_members(&self, ctx: &Context, members: Vec<Name>) -> Result<(), String> {
        if members.is_empty() {return Ok(());}
        let air = ctx.air();
        ChatRoom::validate_members(&air, &members)?;
        let (tip, hist) = ChatRoom::chain(&air, self.id).unwrap();
        let mut media = BTreeSet::new();
        for instance in ChatRoom::all_instances(&tip, &hist) {
            for message in &instance.pending().messages {
                if let MessageContent::Media(id) = &message.body {media.insert(*id);}
            }
        }
        for id in media {Media::share(&air, id, &members);}
        let mut target = self.writable(&air);
        let existing = target.pending().members.clone();
        let mut added = Vec::new();
        for m in members {
            if existing.contains(&m) || added.contains(&m) {continue;}
            target.share(m);
            target.send(ChatRoomAction::AddMember(m));
            added.push(m);
        }
        if !added.is_empty() {
            PublicProfile::share_group(&air, &existing, &added);
            let mut all = existing;
            all.extend_from_slice(&added);
            PublicProfile::share_group(&air, &added, &all);
        }
        Ok(())
    }
    pub fn send_message(&self, ctx: &Context, value: &Value) -> Result<(), String> {
        let air = ctx.air();
        if !self.can_send(&air) {return Err("You cannot send messages in this conversation.".into());}
        let media = match value {
            Value::String(text) | Value::Gif(text) => {
                self.writable(&air).send(ChatRoomAction::Send(Id::random(), MessageContent::Text(text.clone())));
                return Ok(());
            }
            Value::Data(Some(data)) => Media::new(data.clone()),
            _ => return Ok(()),
        };
        let mut target = self.writable(&air);
        let members = {target.pending().members.clone()};
        let media = Media::create(&air, media, &members);
        target.send(ChatRoomAction::Send(Id::random(), MessageContent::Media(media)));
        Ok(())
    }
    pub fn send_system(&self, ctx: &Context, text: impl Into<String>) -> Result<(), String> {
        let air = ctx.air();
        if !self.can_send(&air) {return Err("You cannot send messages in this conversation.".into());}
        self.writable(&air).send(ChatRoomAction::Send(Id::random(), MessageContent::System(text.into())));
        Ok(())
    }
    pub fn leave(&self, ctx: &Context) {
        let (air, me) = (ctx.air(), ctx.air().me());
        let can_leave = {
            let tip = ChatRoom::chain(&air, self.id).unwrap().0;
            let r = tip.pending();
            r.left != Some(me) && r.group.is_some()
        };
        if !can_leave {return;}
        let mut target = self.writable(&air);
        target.notify(false);
        target.send(ChatRoomAction::LeaveGroup);
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mute {
    pub muter: Name,
    pub muted: Name,
    pub is_muted: bool,
}
impl Contract for Mute {
    type Message = bool;
    type Init = Name;
    type Result = ();

    fn id() -> Id {Id::hash("Mute.v1")}
    fn init(muted: Name, metadata: Metadata) -> Mute {
        Mute {muter: metadata.signer, muted, is_muted: true}
    }
    fn apply(&mut self, muted: bool, metadata: Metadata) {
        if metadata.signer == self.muter {self.is_muted = muted;}
    }
}
impl Mute {
    pub fn is_muted_air(air: &Air, target: Name) -> bool {
        air.instances::<Mute>().list().into_values()
            .any(|i| {let m = i.pending(); m.muter == air.me() && m.muted == target && m.is_muted})
    }
    pub fn is_muted(ctx: &Context, target: Name) -> bool {Mute::is_muted_air(&ctx.air(), target)}
    pub fn set(ctx: &Context, target: Name, muted: bool) {
        let air = ctx.air();
        air.instances::<Mute>().list().into_values()
            .find(|i| {let m = i.pending(); m.muter == air.me() && m.muted == target})
            .unwrap_or_else(|| air.instances::<Mute>().create(target))
            .send(muted);
        if let Some(room) = ChatRoom::find_direct(&air, target) {room.notify(!muted);}
    }
}

// Read and hidden message IDs use separate private instances with the same stored format.
#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
#[serde(rename = "RoomReadState")]
pub struct RoomMessageIds {
    room: Id,
    owner: Name,
    #[serde(rename = "read")]
    ids: BTreeSet<Id>,
}
impl Contract for RoomMessageIds {
    type Message = Vec<Id>;
    type Init = Id;
    type Result = ();

    fn id() -> Id {Id::hash("Orange.RoomReadState.v2")}
    fn init(room: Id, metadata: Metadata) -> RoomMessageIds {
        RoomMessageIds {room, owner: metadata.signer, ids: BTreeSet::new()}
    }
    fn apply(&mut self, messages: Vec<Id>, metadata: Metadata) {
        if metadata.signer == self.owner {self.ids.extend(messages);}
    }
}
impl RoomMessageIds {
    fn hidden_key(tip: &Instance<ChatRoom>) -> Id {
        let root = tip.pending().previous.first().copied().unwrap_or(tip.id());
        Id::hash(&("CHK.HiddenMessages.v1", root))
    }

    fn find(air: &Air, room: Id) -> Option<Instance<RoomMessageIds>> {
        let me = air.me();
        air.instances::<RoomMessageIds>().list().into_values().find(|instance| {
            let state = instance.pending();
            state.owner == me && state.room == room
        })
    }

    fn record(air: &Air, room: Id, ids: Vec<Id>) {
        RoomMessageIds::find(air, room)
            .unwrap_or_else(|| air.instances::<RoomMessageIds>().create(room))
            .send(ids);
    }
}
