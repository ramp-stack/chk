use futures::{FutureExt, StreamExt, future::{LocalBoxFuture, Shared}, stream::FuturesUnordered};
use prism::{Context, air::{Id, Instance, Name}};

use std::{
    cell::{OnceCell, RefCell}, collections::{HashMap, HashSet, VecDeque}, fmt::Debug, future::Future,
    pin::Pin, rc::{Rc, Weak},
};

use crate::{Action, ActionItem, App, Bumper, Display, Flow, Moderation, Offset, Page, PageType, Theme, Watcher};
use crate::design_system::{MediaProgress, MediaProgressWeak, MediaState, SendEvent, VideoClip};
use crate::messages::{ChatRoom, Message, MessageContent};

type SendStates = Rc<RefCell<HashMap<(Name, Id), Weak<RefCell<crate::messages::ApprovedSend>>>>>;

type MediaWork = Shared<LocalBoxFuture<'static, ()>>;

type LeftGroupCache = Rc<RefCell<HashMap<(Name, Id), Option<Rc<crate::messages::LeftGroup>>>>>;

type MessagingFactory = Rc<dyn Fn(&Context) -> Messaging>;

pub type MessagingCheck = Pin<Box<dyn Future<Output = Result<(), String>>>>;
/// True only when the app's local check flags received media for a warning.
pub type MediaCheck = Pin<Box<dyn Future<Output = bool>>>;
/// Preparing a received-media check may download it or find a saved verdict.
/// Keep this work separate so a cached photo never waits for an animation scan.
pub type MediaPreparation = Pin<Box<dyn Future<Output = PreparedMediaCheck>>>;

pub enum PreparedMediaCheck {
    Ready(bool),
    Scan(MediaCheck),
    /// The view may play only the prefix approved by this local check.
    Progressive {check: MediaCheck, progress: ptsd::media::MediaProgress},
}

/// Application-owned messaging rules. CHK supplies the UI and retains drafts;
/// the application chooses its checks, reporting destination, and ban authority.
pub trait MessagingPolicy: Debug + 'static {
    fn restriction(&self, _ctx: &Context) -> Option<String> {None}
    fn restriction_page(&self, _ctx: &mut Context) -> Option<Page> {None}
    fn check(&self, _ctx: &mut Context, _text: String, _attachments: Vec<SendEvent>) -> MessagingCheck {
        Box::pin(async {Ok(())})
    }
    fn check_received(&self, _ctx: &mut Context, _body: &MessageContent) -> Option<MediaCheck> {None}
    fn prepare_received(&self, ctx: &mut Context, body: &MessageContent) -> Option<MediaPreparation> {
        self.check_received(ctx, body)
            .map(|check| Box::pin(async move {PreparedMediaCheck::Scan(check)}) as MediaPreparation)
    }
    fn report_action(&self, _ctx: &mut Context, _name: Name) -> Option<ActionItem> {None}
    fn report_message_action(&self, ctx: &mut Context, _room: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        self.report_action(ctx, message.author)
    }
    fn appeal_action(&self, _ctx: &mut Context) -> Option<ActionItem> {None}
    fn changed(&self) -> Pin<Box<dyn Future<Output = ()>>> {Box::pin(std::future::pending())}
}

#[derive(Clone, Debug, Default)]
pub struct Messaging {
    policy: Option<Rc<dyn MessagingPolicy>>,
    consent: Rc<MediaConsent>,
    left_groups: LeftGroupCache,
    sending: SendStates,
}

impl Messaging {
    pub fn get(ctx: &Context) -> Messaging {
        match ctx.resource::<MessagingFactory>() {
            Some(initialize) => initialize(ctx),
            None => ctx.resource_or_default(),
        }
    }

    /// Registers a fresh session without constructing its policy or messaging state.
    pub fn configure<A: App>(ctx: &mut Context) {
        let messaging = OnceCell::new();
        let initialize: MessagingFactory = Rc::new(move |ctx| {
            messaging.get_or_init(|| {
                let policy = A::moderation().map(|config| {
                    Rc::new(Moderation::new(ctx, config, A::media_filter(ctx))) as Rc<dyn MessagingPolicy>
                });
                Messaging {
                    policy, consent: Rc::new(MediaConsent::default()),
                    left_groups: Rc::default(), sending: Rc::default(),
                }
            }).clone()
        });
        ctx.set_resource(initialize);
    }

    pub fn new(policy: Option<Rc<dyn MessagingPolicy>>) -> Self {
        Messaging {
            policy, consent: Rc::new(MediaConsent::default()),
            left_groups: Rc::default(), sending: Rc::default(),
        }
    }
    pub fn send_state(&self, owner: Name, room: Id) -> Rc<RefCell<crate::messages::ApprovedSend>> {
        let mut sending = self.sending.borrow_mut();
        sending.retain(|_, state| state.strong_count() > 0);
        if let Some(state) = sending.get(&(owner, room)).and_then(Weak::upgrade) {return state;}
        let state = Rc::new(RefCell::new(crate::messages::ApprovedSend::default()));
        sending.insert((owner, room), Rc::downgrade(&state));
        state
    }

    pub fn left_group(&self, ctx: &Context, room: Id) -> Option<Rc<crate::messages::LeftGroup>> {
        let key = (ctx.air.me(), room);
        if let Some(snapshot) = self.left_groups.borrow().get(&key) {return snapshot.clone();}
        let snapshot = crate::messages::LeftGroup::load(ctx, room).map(Rc::new);
        self.left_groups.borrow_mut().insert(key, snapshot.clone());
        snapshot
    }
    pub fn remember_left_group(&self, snapshot: crate::messages::LeftGroup) {
        self.left_groups.borrow_mut().insert((snapshot.owner, snapshot.room), Some(Rc::new(snapshot)));
    }
    pub fn media_state(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
        self.consent.media_state(ctx, author, id, body)
    }
    pub fn media_progress(&self, ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
        self.consent.progress(ctx, id, body)
    }
    pub fn media_obscured(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> bool {
        self.media_state(ctx, author, id, body) != MediaState::Visible
    }
    pub fn request_media(&self, me: Name, messages: impl Iterator<Item = Id>) {self.consent.request(me, messages);}
    pub fn reveal_media(&self, me: Name, id: Id) {self.consent.reveal(me, id);}
    pub fn media_consent(&self) -> MediaConsent {self.consent.subscribe()}
    pub fn enabled(&self) -> bool {self.policy.is_some()}
    pub fn restriction(&self, ctx: &Context) -> Option<String> {
        self.policy.as_ref().and_then(|policy| policy.restriction(ctx))
    }
    pub fn check(&self, ctx: &mut Context, text: String, attachments: Vec<SendEvent>) -> MessagingCheck {
        self.policy.as_ref().map(|policy| policy.check(ctx, text, attachments))
            .unwrap_or_else(|| Box::pin(async {Ok(())}))
    }
    pub fn check_received(&self, ctx: &mut Context, body: &MessageContent) -> Option<MediaCheck> {
        self.policy.as_ref().and_then(|policy| policy.check_received(ctx, body))
    }
    pub fn prepare_received(&self, ctx: &mut Context, body: &MessageContent) -> Option<MediaPreparation> {
        self.policy.as_ref().and_then(|policy| policy.prepare_received(ctx, body))
    }
    pub fn report_action(&self, ctx: &mut Context, name: Name) -> Option<ActionItem> {
        self.policy.as_ref().and_then(|policy| policy.report_action(ctx, name))
    }
    pub fn report_message_action(&self, ctx: &mut Context, room: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        self.policy.as_ref().and_then(|policy| policy.report_message_action(ctx, room, message))
    }
    pub fn appeal_action(&self, ctx: &mut Context) -> Option<ActionItem> {
        self.policy.as_ref().and_then(|policy| policy.appeal_action(ctx))
    }
    pub fn restriction_page(&self, ctx: &mut Context) -> Page {
        if let Some(page) = self.policy.as_ref().and_then(|policy| policy.restriction_page(ctx)) {
            return page;
        }
        let mut items = vec![Display::instructions(&self.restriction(ctx)
            .unwrap_or_else(|| "Messaging is unavailable.".into()))];
        if let Some(appeal) = self.appeal_action(ctx) {
            items.push(Display::actions(vec![appeal], false));
        }
        Page::Static(Box::new(PageType::display(
            "Messaging", items, None, Bumper::Done, Offset::Center,
        )))
    }

    pub fn restriction_action(&self) -> Action {
        let policy = self.clone();
        Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            Flow::new(vec![policy.restriction_page(ctx)])
        })
    }
}

impl Watcher for Messaging {
    type Output = ();
    async fn next(&mut self) -> Option<()> {
        self.policy.as_ref()?.changed().await;
        Some(())
    }
    fn get(&mut self, _: &mut Context) {}
}

/// Local viewing choices for this app session, shared by its pages.
#[derive(Debug)]
pub struct MediaConsent {
    state: Rc<RefCell<MediaConsentState>>,
    changes: tokio::sync::watch::Receiver<u64>,
}

impl MediaConsent {
    /// Start observing the shared state from its current generation.
    pub fn subscribe(&self) -> MediaConsent {
        MediaConsent {state: self.state.clone(), changes: self.state.borrow().changed.subscribe()}
    }

    pub fn notify(&self) {
        self.state.borrow().changed.send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub fn media_state(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
        let me = ctx.air.me();
        if me == author || !matches!(body, MessageContent::Photo(_) | MessageContent::Video(_)
            | MessageContent::Sticker(_) | MessageContent::Gif(_)) {return MediaState::Visible;}
        if self.state.borrow().revealed.contains(&(me, id)) {return MediaState::Visible;}
        // A video's poster and its downloaded clip are different checks. A clip
        // arriving later must not inherit the poster's result.
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(),
            _ => true,
        };
        let key = (me, id, complete);
        {
            let mut state = self.state.borrow_mut();
            let released: Vec<_> = state.progress.iter()
                .filter(|(_, entry)| entry.weak.upgrade().is_none())
                .map(|(key, _)| *key).collect();
            for key in released {
                state.progress.remove(&key);
                // Reopening an animation rehydrates its exact checked source
                // from the app's persistent verdict cache. Failed reviews retry;
                // neither can fall through to unchecked URL playback.
                if state.checked.get(&key) != Some(&MediaState::Covered) {
                    state.checked.remove(&key);
                }
            }
        }
        if let Some(state) = self.state.borrow().checked.get(&key) {return *state;}
        let preparation = crate::Messaging::get(ctx).prepare_received(ctx, body);
        let status = if preparation.is_some() {MediaState::Checking} else {MediaState::Visible};
        {
            let mut state = self.state.borrow_mut();
            state.checked.insert(key, status);
            if let Some(preparation) = preparation {
                state.reviews.push_back(MediaReview::new(key, preparation, Rc::downgrade(&self.state)));
            }
        }
        self.notify();
        status
    }

    pub fn result(complete: bool, flagged: bool) -> MediaState {
        if flagged {MediaState::Covered}
        else if complete {MediaState::Visible}
        // A clean poster is not approval to play an unseen video.
        // The clip watcher starts its full check when bytes arrive.
        else {MediaState::Checking}
    }

    pub fn progress(&self, ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(),
            _ => true,
        };
        self.state.borrow_mut().progress.get_mut(&(ctx.air.me(), id, complete))?.claim()
    }

    pub fn request(&self, me: Name, messages: impl Iterator<Item = Id>) {
        let mut changed = false;
        {
            let mut state = self.state.borrow_mut();
            for id in messages {
                for review in &mut state.reviews {
                    if review.key.0 == me && review.key.1 == id && !review.requested {
                        review.requested = true;
                        changed = true;
                    }
                }
            }
        }
        // A redraw of an already requested picture must not cause another update.
        if changed {self.notify();}
    }

    pub fn reveal(&self, me: Name, id: Id) {
        let changed = self.state.borrow_mut().revealed.insert((me, id));
        if changed {self.notify();}
    }
}

impl Default for MediaConsent {
    fn default() -> Self {
        let state = Rc::new(RefCell::new(MediaConsentState::default()));
        let changes = state.borrow().changed.subscribe();
        MediaConsent {state, changes}
    }
}

impl Clone for MediaConsent {
    fn clone(&self) -> Self {MediaConsent {state: self.state.clone(), changes: self.changes.clone()}}
}

impl crate::Watcher for MediaConsent {
    type Output = ();

    async fn next(&mut self) -> Option<()> {
        loop {
            let mut work = {
                let mut state = self.state.borrow_mut();
                if state.active.is_none()
                    && let Some(index) = state.reviews.iter()
                        .rposition(|review| review.requested && review.check.is_some()) {
                    state.active = state.reviews.remove(index);
                    for review in &mut state.reviews {review.requested = false;}
                }
                let mut work = FuturesUnordered::new();
                for review in &mut state.reviews {
                    if (review.requested || review.preparing)
                        && let Some(preparation) = &review.preparation {
                        review.preparing = true;
                        work.push(preparation.clone());
                    }
                }
                if let Some(check) = state.active.as_ref().and_then(|review| review.check.as_ref()) {
                    work.push(check.clone());
                }
                work
            };
            tokio::select! {
                changed = self.changes.changed() => return changed.ok().map(|_| ()),
                _ = work.next(), if !work.is_empty() => {},
            }
        }
    }

    fn get(&mut self, _: &mut Context) {drop(self.changes.borrow_and_update());}
}

struct MediaReview {
    key: (Name, Id, bool),
    preparation: Option<MediaWork>,
    check: Option<MediaWork>,
    preparing: bool,
    requested: bool,
}

impl MediaReview {
    pub fn new(key: (Name, Id, bool), preparation: MediaPreparation, state: Weak<RefCell<MediaConsentState>>) -> Self {
        MediaReview {
            key, check: None, preparing: false, requested: false,
            preparation: Some(async move {
                let prepared = preparation.await;
                if let Some(state) = state.upgrade() {MediaReview::prepared(&state, key, prepared);}
            }.boxed_local().shared()),
        }
    }

    pub fn prepared(state: &Rc<RefCell<MediaConsentState>>, key: (Name, Id, bool), prepared: PreparedMediaCheck) {
        let weak = Rc::downgrade(state);
        let mut state = state.borrow_mut();
        let Some(index) = state.reviews.iter().position(|review| review.key == key) else {return;};
        let check = match prepared {
            PreparedMediaCheck::Ready(flagged) => {
                state.reviews.remove(index);
                state.checked.insert(key, MediaConsent::result(key.2, flagged));
                state.changed.send_modify(|revision| *revision = revision.wrapping_add(1));
                return;
            }
            PreparedMediaCheck::Scan(check) => check,
            PreparedMediaCheck::Progressive {check, progress} => {
                state.progress.insert(key, MediaProgressEntry::new(progress));
                check
            }
        };
        let review = &mut state.reviews[index];
        review.preparation = None;
        review.preparing = false;
        review.check = Some(async move {
            let flagged = check.await;
            if let Some(state) = weak.upgrade() {MediaReview::complete(&state, key, flagged);}
        }.boxed_local().shared());
        state.changed.send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub fn complete(state: &Rc<RefCell<MediaConsentState>>, key: (Name, Id, bool), flagged: bool) {
        let mut state = state.borrow_mut();
        state.active = None;
        let progress = state.progress.get(&key).and_then(|entry| entry.weak.upgrade());
        let failed = progress.as_ref().is_some_and(|progress| progress.snapshot().failed);
        if let Some(progress) = progress && !failed {progress.finish(flagged);}
        let result = if failed && !flagged {MediaState::Checking}
            else {MediaConsent::result(key.2, flagged)};
        if flagged {state.progress.remove(&key);}
        state.checked.insert(key, result);
        for review in &mut state.reviews {review.requested = false;}
        state.changed.send_modify(|revision| *revision = revision.wrapping_add(1));
    }
}

impl Debug for MediaReview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MediaReview").field("key", &self.key).finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct MediaProgressEntry {
    unclaimed: Option<MediaProgress>,
    weak: MediaProgressWeak,
}

impl MediaProgressEntry {
    pub fn new(progress: MediaProgress) -> Self {
        MediaProgressEntry {weak: progress.downgrade(), unclaimed: Some(progress)}
    }

    pub fn claim(&mut self) -> Option<MediaProgress> {
        let progress = self.weak.upgrade();
        self.unclaimed = None;
        progress
    }

}

#[derive(Debug)]
struct MediaConsentState {
    revealed: HashSet<(Name, Id)>,
    checked: HashMap<(Name, Id, bool), MediaState>,
    progress: HashMap<(Name, Id, bool), MediaProgressEntry>,
    reviews: VecDeque<MediaReview>,
    active: Option<MediaReview>,
    changed: tokio::sync::watch::Sender<u64>,
}

impl Default for MediaConsentState {
    fn default() -> Self {
        MediaConsentState {
            revealed: HashSet::new(), checked: HashMap::new(),
            progress: HashMap::new(), reviews: VecDeque::new(), active: None,
            changed: tokio::sync::watch::channel(0).0,
        }
    }
}
