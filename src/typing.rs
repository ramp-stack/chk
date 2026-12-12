use prism::Context;
use prism::{air::{Instance, Name}, drawable::Component, events::{Timer, OnChange, on_change}};
use ptsd::layout::Column;

use std::{collections::HashMap, time::{Duration, Instant}};

use crate::design_system::{Theme, TypingIndicator};
use crate::{Watcher, ListWatch, messages::ChatRoom, profiles::Profile, blocking::Block};
use crate::air::typing::{TypingState, TypingAction};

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

#[derive(Clone, Debug, Component)]
pub struct TypingPanel {
    layout: Column,
    indicators: Vec<TypingIndicator>,
    #[skip] watch: ListWatch<TypingState>,
    #[skip] expiry: Timer,
    #[skip] room: Instance<ChatRoom>,
    #[skip] theme: Theme,
    #[skip] shown: Vec<(Name, String)>,
}
impl TypingPanel {
    pub fn new(ctx: &mut Context, theme: &Theme, room: Instance<ChatRoom>) -> Self {
        let mut watch = ListWatch::new(ctx.air.instances::<TypingState>());
        let (group, shown) = TypingPanel::snapshot(ctx, &room, &mut watch);
        let indicators = shown.iter()
            .map(|(_, name)| theme.typing_indicator(group.then_some(name.as_str()))).collect();
        let expiry = if shown.is_empty() {Timer::default()}
            else {Timer::new(Duration::from_millis(250))};
        TypingPanel {
            layout: Column::start(12.0), indicators, watch, expiry,
            room, theme: theme.clone(), shown,
        }
    }

    pub fn refresh(&mut self, ctx: &mut Context) {
        let (group, shown) = TypingPanel::snapshot(ctx, &self.room, &mut self.watch);
        if shown != self.shown {
            self.indicators = shown.iter()
                .map(|(_, name)| self.theme.typing_indicator(group.then_some(name.as_str())))
                .collect();
            self.shown = shown;
        }
        if self.shown.is_empty() {self.expiry.cancel();}
        else {self.expiry.reset(Duration::from_millis(250));}
    }

    pub fn snapshot(
        ctx: &mut Context, room: &Instance<ChatRoom>, watch: &mut ListWatch<TypingState>,
    ) -> (bool, Vec<(Name, String)>) {
        let id = room.id();
        let room = room.pending();
        let me = ctx.air.me();
        let group = room.is_group();
        let now = TypingState::now();
        let active = watch.get(ctx).into_iter().filter(|instance| {
            let state = instance.pending();
            state.room == id && state.author != me && room.members.contains(&state.author)
                && state.is_typing(now, None) && !Block::did_i_block(ctx, state.author)
                && !Block::am_i_blocked(ctx, state.author)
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
                (state.author, Profile::from_name(ctx, state.author).pending().visible(ctx).username)
            })
        }).collect::<Vec<_>>();
        shown.sort_by_key(|(name, _)| *name);
        shown.dedup_by_key(|(name, _)| *name);
        (group, shown)
    }
}

#[on_change(async {if self.watch.next().await.is_none() {std::future::pending::<()>().await;}})]
impl OnChange<()> for TypingPanel {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}
}

#[on_change(self.expiry.next())]
impl OnChange<()> for TypingPanel {
    fn on_change(&mut self, ctx: &mut Context, _: ()) {self.refresh(ctx);}
}
