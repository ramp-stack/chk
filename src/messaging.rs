use futures::{FutureExt, StreamExt, future::{LocalBoxFuture, Shared}, stream::FuturesUnordered};
use prism::{Context, air::{Id, Name}};
use ptsd::navigation::NavigationEvent;

use std::{
    cell::{Cell, OnceCell, RefCell}, collections::{HashMap, HashSet, VecDeque}, fmt::Debug, future::Future,
    pin::Pin, rc::{Rc, Weak},
};

use crate::{Action, App, Bumper, Display, Flow, Icons, Offset, Page, PageType, Theme, Watcher};
use crate::moderation::filtering::LocalFilter;
use crate::design_system::{MediaProgress, MediaProgressWeak, MediaState, MessageView, VideoClip};
use crate::messages::MessageContent;

type MediaWork = Shared<LocalBoxFuture<'static, ()>>;

type ReceivedMediaFactory = Rc<dyn Fn(&Context) -> ReceivedMedia>;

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

/// Session-owned received-media checks, playback progress and viewing choices.
#[derive(Clone, Debug)]
pub struct ReceivedMedia {
    state: Rc<RefCell<ReceivedMediaState>>,
    changes: tokio::sync::watch::Receiver<u64>,
    filter: Option<LocalFilter>,
}

impl ReceivedMedia {
    pub fn configure<A: App>(ctx: &mut Context) {
        let media = OnceCell::new();
        let initialize: ReceivedMediaFactory = Rc::new(move |ctx| {
            media.get_or_init(|| ReceivedMedia::new(A::media_filter(ctx))).subscribe()
        });
        ctx.set_resource(initialize);
    }

    pub fn protect_view(mut view: MessageView, ctx: &mut Context) -> MessageView {
        let state = ReceivedMedia::get(ctx).state(ctx, view.author.name, view.id, &view.body);
        view.obscured = state == MediaState::Covered;
        view.checking = state == MediaState::Checking;
        if view.checking {
            let (id, author, body, mut open) =
                (view.id, view.author.name, view.body.clone(), view.on_click);
            view.on_click = Box::new(move |ctx: &mut Context, theme: &Theme| {
                if ReceivedMedia::get(ctx).state(ctx, author, id, &body) == MediaState::Visible {
                    open(ctx, theme);
                }
            });
        }
        if view.obscured {
            let (id, author, body, mut open) =
                (view.id, view.author.name, view.body.clone(), view.on_click);
            view.on_click = Box::new(move |ctx: &mut Context, theme: &Theme| {
                if ReceivedMedia::get(ctx).state(ctx, author, id, &body) == MediaState::Visible {
                    open(ctx, theme);
                    return;
                }
                let owner = ctx.air.me();
                let open = open.clone();
                let accepted = Rc::new(Cell::new(false));
                let proceed = Action::custom(move |ctx: &mut Context, theme: &Theme| {
                    if ctx.air.me() != owner || accepted.replace(true) {return;}
                    let theme = theme.clone();
                    let mut open = open.clone();
                    // Close the warning before constructing the original media page.
                    ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                        if ctx.air.me() != owner {return;}
                        ReceivedMedia::get(ctx).reveal(owner, id);
                        open(ctx, &theme);
                    }));
                });
                let warning = PageType::display(
                    "Media warning",
                    vec![
                        Display::icon(Icons::Info),
                        Display::confirmation_message("This media may contain sensitive content."),
                        Display::instructions("Only continue if you want to view it."),
                    ],
                    None, Bumper::double("View anyway", proceed, "Cancel", Action::None),
                    Offset::Center,
                );
                (Flow::new(vec![Page::Static(Box::new(warning))]).build(ctx, theme))(ctx, theme);
            });
        }
        view
    }

    pub fn new(filter: Option<LocalFilter>) -> Self {
        let state = Rc::new(RefCell::new(ReceivedMediaState::default()));
        let changes = state.borrow().changed.subscribe();
        ReceivedMedia {state, changes, filter}
    }

    pub fn get(ctx: &Context) -> ReceivedMedia {
        match ctx.resource::<ReceivedMediaFactory>() {
            Some(initialize) => initialize(ctx),
            None => ctx.resource_or_default::<ReceivedMedia>().subscribe(),
        }
    }

    /// Start observing the shared state from its current generation.
    pub fn subscribe(&self) -> ReceivedMedia {
        ReceivedMedia {
            state: self.state.clone(), changes: self.state.borrow().changed.subscribe(),
            filter: self.filter.clone(),
        }
    }

    pub fn notify(&self) {
        self.state.borrow().changed.send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub fn state(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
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
        let preparation = self.filter.as_ref().and_then(|filter| filter.prepare_received(ctx, body));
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

impl Default for ReceivedMedia {
    fn default() -> Self {
        let state = Rc::new(RefCell::new(ReceivedMediaState::default()));
        let changes = state.borrow().changed.subscribe();
        ReceivedMedia {state, changes, filter: None}
    }
}

impl crate::Watcher for ReceivedMedia {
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
    pub fn new(key: (Name, Id, bool), preparation: MediaPreparation, state: Weak<RefCell<ReceivedMediaState>>) -> Self {
        MediaReview {
            key, check: None, preparing: false, requested: false,
            preparation: Some(async move {
                let prepared = preparation.await;
                if let Some(state) = state.upgrade() {MediaReview::prepared(&state, key, prepared);}
            }.boxed_local().shared()),
        }
    }

    pub fn prepared(state: &Rc<RefCell<ReceivedMediaState>>, key: (Name, Id, bool), prepared: PreparedMediaCheck) {
        let weak = Rc::downgrade(state);
        let mut state = state.borrow_mut();
        let Some(index) = state.reviews.iter().position(|review| review.key == key) else {return;};
        let check = match prepared {
            PreparedMediaCheck::Ready(flagged) => {
                state.reviews.remove(index);
                state.checked.insert(key, ReceivedMedia::result(key.2, flagged));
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

    pub fn complete(state: &Rc<RefCell<ReceivedMediaState>>, key: (Name, Id, bool), flagged: bool) {
        let mut state = state.borrow_mut();
        state.active = None;
        let progress = state.progress.get(&key).and_then(|entry| entry.weak.upgrade());
        let failed = progress.as_ref().is_some_and(|progress| progress.snapshot().failed);
        if let Some(progress) = progress && !failed {progress.finish(flagged);}
        let result = if failed && !flagged {MediaState::Checking}
            else {ReceivedMedia::result(key.2, flagged)};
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
struct ReceivedMediaState {
    revealed: HashSet<(Name, Id)>,
    checked: HashMap<(Name, Id, bool), MediaState>,
    progress: HashMap<(Name, Id, bool), MediaProgressEntry>,
    reviews: VecDeque<MediaReview>,
    active: Option<MediaReview>,
    changed: tokio::sync::watch::Sender<u64>,
}

impl Default for ReceivedMediaState {
    fn default() -> Self {
        ReceivedMediaState {
            revealed: HashSet::new(), checked: HashMap::new(),
            progress: HashMap::new(), reviews: VecDeque::new(), active: None,
            changed: tokio::sync::watch::channel(0).0,
        }
    }
}
