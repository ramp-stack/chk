use prism::{Context, air::{Air, Contract, Id, Instance, Metadata, Name}};
use prism::events::Timer;
use serde::{Deserialize, Serialize};

use std::{collections::HashMap, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

use crate::{ContractWatch, ListWatch, Value, Watcher};
use crate::{blocking::Block, messages::ChatRoom, profiles::{Profile, PublicProfile}};

#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub enum TypingAction {
    Share(Name),
    Activity {active: bool, at: u64},
}

/// Activity only, never draft text. Separate from chat history and notifications.
#[derive(Clone, Debug, Hash, Serialize, Deserialize)]
pub struct TypingState {
    pub room: Id,
    pub author: Name,
    pub shared_with: Vec<Name>,
    active: bool,
    updated_at: u64,
}

impl Contract for TypingState {
    type Message = TypingAction;
    type Init = Id;
    type Result = ();
    fn id() -> Id {Id::hash("CHK.TypingState.v1")}
    fn init(room: Id, metadata: Metadata) -> Self {
        TypingState {room, author: metadata.signer, shared_with: vec![], active: false, updated_at: 0}
    }
    fn apply(&mut self, action: TypingAction, metadata: Metadata) {
        if metadata.signer != self.author {return;}
        match action {
            TypingAction::Share(name) => {
                if !self.shared_with.contains(&name) {self.shared_with.push(name);}
            }
            TypingAction::Activity {active, at} if at >= self.updated_at => {
                self.active = active;
                self.updated_at = at;
            }
            _ => {}
        }
    }
}

impl TypingState {
    pub fn indicators(ctx: &mut Context, room: Instance<ChatRoom>) -> Value<Vec<Option<String>>> {
        for member in room.pending().members.iter().copied() {
            if member != ctx.air.me() && !Block::did_i_block(ctx, member)
                && !Block::am_i_blocked(ctx, member) {Profile::from_name(ctx, member);}
        }
        let air = ctx.air.clone();
        let activity = air.clone();
        let current = room.clone();
        Value::watch(
            (ListWatch::new(air.instances::<TypingState>()), ContractWatch::new(room.clone())),
            async move |watchers| {
                let active = !TypingState::snapshot(&activity, &current, &watchers.0).is_empty();
                let mut expiry = if active {Timer::new(Duration::from_millis(250))}
                    else {Timer::default()};
                tokio::select! {
                    _ = watchers.next() => {},
                    _ = expiry.next() => {},
                }
            },
            move |(watch, _), _| {
                let group = room.pending().is_group();
                TypingState::snapshot(&air, &room, watch).into_iter()
                    .map(|(_, name)| group.then_some(name)).collect()
            },
        )
    }

    pub fn snapshot(air: &Air, room: &Instance<ChatRoom>, watch: &ListWatch<TypingState>) -> Vec<(Name, String)> {
        let id = room.id();
        let room = room.pending();
        let me = air.me();
        let now = TypingState::now();
        let blocks = air.instances::<Block>().list();
        let active = watch.snapshot().into_iter().filter(|instance| {
            let state = instance.pending();
            state.room == id && state.author != me && room.members.contains(&state.author)
                && state.is_typing(now, None) && !blocks.values().any(|instance| {
                    let block = instance.pending();
                    block.is_blocked && ((block.blocker == me && block.blocked == state.author)
                        || (block.blocker == state.author && block.blocked == me))
                })
        }).collect::<Vec<_>>();
        let mut sent = HashMap::<Name, u64>::new();
        for message in room.messages(me).rev() {
            if active.iter().all(|instance| sent.contains_key(&instance.pending().author)) {break;}
            if matches!(message.body, crate::messages::MessageContent::System(_)) {continue;}
            if active.iter().any(|instance| instance.pending().author == message.author) {
                // AIR timestamps are nanoseconds; typing timestamps are milliseconds.
                sent.entry(message.author).or_insert(message.timestamp / 1_000_000);
            }
        }
        let mut shown = active.into_iter().filter_map(|instance| {
            let state = instance.pending();
            state.is_typing(now, sent.get(&state.author).copied()).then(|| {
                let profile = PublicProfile::find(air, state.author);
                let name = profile.map(|profile| profile.pending().username.clone())
                    .unwrap_or_else(|| Profile::for_air(air, state.author).pending().username.clone());
                (state.author, name)
            })
        }).collect::<Vec<_>>();
        shown.sort_by_key(|(name, _)| *name);
        shown.dedup_by_key(|(name, _)| *name);
        shown
    }

    pub fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
    }

    pub fn is_typing(&self, now: u64, last_message_at: Option<u64>) -> bool {
        self.active
            // Allow small clock skew, but never display a far-future update.
            && self.updated_at <= now.saturating_add(2_000)
            && now < self.updated_at.saturating_add(6_000)
            && last_message_at.is_none_or(|sent| sent < self.updated_at)
    }
}

#[derive(Clone, Debug, Default)]
pub struct TypingPublisher {
    instance: Option<Instance<TypingState>>,
    last_sent: Option<Instant>,
}

impl TypingPublisher {
    pub fn edit(&mut self, ctx: &mut Context, room: &Instance<ChatRoom>, nonempty: bool) {
        if !nonempty || !room.pending().members.contains(&ctx.air.me()) {self.stop(); return;}
        let now = Instant::now();
        if self.last_sent.is_none_or(|sent| now.duration_since(sent) >= Duration::from_secs(2)) {
            self.last_sent = Some(now);
            let instance = self.instance.get_or_insert_with(|| {
                let instance = ctx.air.instances::<TypingState>().create(room.id());
                instance.notify(false);
                instance
            });
            let members = room.pending().members.clone();
            for member in members {
                if member == ctx.air.me() || Block::did_i_block(ctx, member)
                    || Block::am_i_blocked(ctx, member) {continue;}
                if !instance.pending().shared_with.contains(&member) {
                    instance.share(member);
                    instance.send(TypingAction::Share(member));
                }
            }
            instance.send(TypingAction::Activity {active: true, at: TypingState::now()});
        }
    }

    pub fn stop(&mut self) {
        if self.last_sent.take().is_some() && let Some(instance) = &mut self.instance {
            instance.send(TypingAction::Activity {active: false, at: TypingState::now()});
        }
    }
}
