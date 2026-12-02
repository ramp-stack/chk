//! Design-independent presentation data and constructor mappings.
//! An application supplies its design system; CHK keeps its controllers and flows.
pub use prism::Context;
pub use ptsd::{colors, Color, TextSize, image};
pub use ptsd::utils::{Assets, Timestamp, ValidationFn};
pub use ptsd::icons::Icons;
pub use ptsd::avatar::{AvatarContent, AvatarIconStyle, AvatarValue};
pub use ptsd::number::Number;
pub use ptsd::media::{
    Photo, Video, VideoClip, Sticker, StickerPack, Gif, MessageContent, SystemMessage,
    SendEvent, AttachmentEvent, MediaProgress, MediaProgressWeak,
};
pub use ptsd::task::Task;
pub use ptsd::content::{Content, FormEvent};
pub use ptsd::input::{TextInputEvent, MessageBarEvent};
use prism::air::{Id, Name};
use prism::drawable::{Drawable, text::Align};
use prism::events::ListenCallback;
use ptsd::layout::Offset;
use ptsd::Validate;
use uuid::Uuid;

use std::{
    any::Any, cell::RefCell, collections::{HashMap, HashSet, VecDeque}, fmt::Debug, future::{Future, poll_fn},
    ops::Range, pin::Pin, rc::Rc, sync::{Arc, Mutex, Weak}, task::{Poll, Wake, Waker},
};

pub use crate::design::{PageView, AvatarView, CameraView, VideoView};
use crate::design::{Control, PageSurface};
pub use crate::Selector;

pub type PageCallbacks = (
    Option<Box<dyn PageEvent>>, Option<Box<dyn ptsd::utils::Callback>>,
    Option<ListenCallback<PageView>>,
);

pub type GifBytes = Pin<Box<dyn Future<Output = Result<Arc<[u8]>, String>>>>;
pub type ListItemView = Box<dyn Drawable>;
pub type MessageGroups = Box<dyn Drawable>;
pub type TypingIndicator = Box<dyn Drawable>;

type LeftGroupCache = Rc<RefCell<HashMap<(Name, Id), Option<Rc<crate::messages::LeftGroup>>>>>;

#[derive(Clone, Copy, Debug)]
pub enum TextStyle {Heading, Primary, Secondary, Error, Keyboard, Label(Color)}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrubPhase {Start, Move, End}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackAction {Toggle, Scrub(f32, ScrubPhase)}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlaybackBadge {Loading, Unplayable, Play, None}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileView {
    pub name: Name,
    pub username: String,
    pub pfp: AvatarContent,
}

#[derive(Debug, Clone)]
pub struct MessageView {
    pub id: Id,
    pub body: MessageContent,
    pub obscured: bool,
    pub checking: bool,
    /// Play only this source's approved prefix. A completed handle may remain
    /// attached to preserve the current playhead when `checking` becomes false.
    pub progress: Option<MediaProgress>,
    pub timestamp: Timestamp,
    pub author: ProfileView,
    pub status: Option<String>,
    pub show_info: bool,
    pub on_click: Box<dyn Callback>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaState {Visible, Checking, Covered}

struct MediaReview {
    key: (Name, Id, bool),
    preparation: Option<crate::messaging::MediaPreparation>,
    check: Option<crate::messaging::MediaCheck>,
    preparing: bool,
    requested: bool,
}

#[derive(Debug, Default)]
struct MediaWake(Mutex<Vec<Weak<Mutex<Option<Waker>>>>>);

impl Wake for MediaWake {
    fn wake(self: Arc<Self>) {self.wake_by_ref();}

    fn wake_by_ref(self: &Arc<Self>) {
        let waiters = {
            let mut waiters = self.0.lock().unwrap();
            waiters.retain(|waiter| waiter.strong_count() > 0);
            waiters.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        };
        for waiter in waiters {
            let waker = waiter.lock().unwrap().take();
            if let Some(waker) = waker {waker.wake();}
        }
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
    fn new(progress: MediaProgress) -> Self {
        Self {weak: progress.downgrade(), unclaimed: Some(progress)}
    }

    fn claim(&mut self) -> Option<MediaProgress> {
        let progress = self.weak.upgrade();
        self.unclaimed = None;
        progress
    }

}

#[derive(Debug, Default)]
struct MediaConsentState {
    enabled: bool,
    revealed: HashSet<(Name, Id)>,
    checked: HashMap<(Name, Id, bool), MediaState>,
    progress: HashMap<(Name, Id, bool), MediaProgressEntry>,
    reviews: VecDeque<MediaReview>,
    active: Option<MediaReview>,
    generation: u64,
    wake: Arc<MediaWake>,
}

/// Local viewing choices for this app session, shared by its pages and themes.
#[derive(Debug)]
pub struct MediaConsent {
    state: Rc<RefCell<MediaConsentState>>,
    observed: u64,
    waiter: Arc<Mutex<Option<Waker>>>,
}

impl MediaConsent {
    fn subscribe(state: Rc<RefCell<MediaConsentState>>, observed: u64) -> Self {
        let waiter = Arc::new(Mutex::new(None));
        {
            let state = state.borrow();
            let mut waiters = state.wake.0.lock().unwrap();
            waiters.retain(|waiter| waiter.strong_count() > 0);
            waiters.push(Arc::downgrade(&waiter));
        }
        Self {state, observed, waiter}
    }

    fn notify(&self) {
        let wake = {
            let mut state = self.state.borrow_mut();
            state.generation = state.generation.wrapping_add(1);
            state.wake.clone()
        };
        wake.wake_by_ref();
    }

    fn set_enabled(&self, enabled: bool) {
        let changed = {
            let mut state = self.state.borrow_mut();
            let changed = state.enabled != enabled;
            state.enabled = enabled;
            changed
        };
        if changed {self.notify();}
    }

    fn media_state(&self, ctx: &mut Context, theme: &Theme, author: Name, id: Id, body: &MessageContent) -> MediaState {
        let me = ctx.air.me();
        if me == author || !matches!(body, MessageContent::Photo(_) | MessageContent::Video(_)
            | MessageContent::Sticker(_) | MessageContent::Gif(_)) {return MediaState::Visible;}
        {
            let state = self.state.borrow();
            if state.revealed.contains(&(me, id)) {return MediaState::Visible;}
            if state.enabled {return MediaState::Covered;}
        }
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
        let preparation = theme.messaging().prepare_received(ctx, theme, body);
        let status = if preparation.is_some() {MediaState::Checking} else {MediaState::Visible};
        {
            let mut state = self.state.borrow_mut();
            state.checked.insert(key, status);
            if let Some(preparation) = preparation {
                state.reviews.push_back(MediaReview {
                    key, preparation: Some(preparation), check: None, preparing: false, requested: false,
                });
            }
        }
        self.notify();
        status
    }

    fn poll_reviews(&self) {
        // Worker completions wake every live observer, including when the page
        // that last polled the shared review has since been removed.
        let waker = Waker::from(self.state.borrow().wake.clone());
        let mut cx = std::task::Context::from_waker(&waker);
        let mut changed = false;
        {
            let mut state = self.state.borrow_mut();
            // Cache lookups and downloads for visible media can finish while
            // another item is being scanned. Poll started preparations across
            // redraws, but never start work for offscreen history.
            for index in (0..state.reviews.len()).rev() {
                let review = &mut state.reviews[index];
                if !review.requested && !review.preparing {continue;}
                let Some(preparation) = review.preparation.as_mut() else {continue;};
                review.preparing = true;
                let Poll::Ready(prepared) = preparation.as_mut().poll(&mut cx) else {continue;};
                review.preparation = None;
                review.preparing = false;
                match prepared {
                    crate::messaging::PreparedMediaCheck::Ready(flagged) => {
                        let key = review.key;
                        state.reviews.remove(index);
                        state.checked.insert(key, Self::result(key.2, flagged));
                        changed = true;
                    }
                    crate::messaging::PreparedMediaCheck::Scan(check) => review.check = Some(check),
                    crate::messaging::PreparedMediaCheck::Progressive {check, progress} => {
                        review.check = Some(check);
                        let key = review.key;
                        state.progress.insert(key, MediaProgressEntry::new(progress));
                        changed = true;
                    }
                }
            }
            // Start only media that has entered the viewport, newest first.
            // Retain one expensive scan across redraws and page rebuilds.
            if state.active.is_none() {
                if let Some(index) = state.reviews.iter().rposition(|review| review.requested && review.check.is_some()) {
                    state.active = state.reviews.remove(index);
                    // Completing this check redraws the viewport and requests
                    // what is still visible, rather than draining past scrolls.
                    for review in &mut state.reviews {review.requested = false;}
                }
            }
            if let Some(review) = state.active.as_mut()
                && let Some(check) = review.check.as_mut()
                && let Poll::Ready(flagged) = check.as_mut().poll(&mut cx) {
                    let key = review.key;
                    state.active = None;
                    let progress = state.progress.get(&key).and_then(|entry| entry.weak.upgrade());
                    let failed = progress.as_ref().is_some_and(|progress| progress.snapshot().failed);
                    if let Some(progress) = progress && !failed {progress.finish(flagged);}
                    // A ready cache hit can finish before its first redraw. Keep
                    // its source until a view claims it, then retain only a weak
                    // reference. A failed prefix remains held, never approved.
                    let result = if failed && !flagged {MediaState::Checking}
                        else {Self::result(key.2, flagged)};
                    if flagged {state.progress.remove(&key);}
                    state.checked.insert(key, result);
                    // Demand from a previous viewport may have arrived while
                    // scanning. Let the completion redraw refresh it.
                    for review in &mut state.reviews {review.requested = false;}
                    changed = true;
                }
        }
        if changed {self.notify();}
    }

    fn result(complete: bool, flagged: bool) -> MediaState {
        if flagged {MediaState::Covered}
        else if complete {MediaState::Visible}
        // A clean poster is not approval to play an unseen video.
        // The clip watcher starts its full check when bytes arrive.
        else {MediaState::Checking}
    }

    fn progress(&self, ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(),
            _ => true,
        };
        self.state.borrow_mut().progress.get_mut(&(ctx.air.me(), id, complete))?.claim()
    }

    fn request(&self, me: Name, messages: impl Iterator<Item = Id>) {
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

    fn reveal(&self, me: Name, id: Id) {
        let changed = self.state.borrow_mut().revealed.insert((me, id));
        if changed {self.notify();}
    }
}

impl Default for MediaConsent {
    fn default() -> Self {Self::subscribe(Rc::new(RefCell::new(MediaConsentState::default())), 0)}
}

impl Clone for MediaConsent {
    fn clone(&self) -> Self {Self::subscribe(self.state.clone(), self.observed)}
}

impl crate::Watcher for MediaConsent {
    type Output = ();

    async fn next(&mut self) -> Option<()> {
        poll_fn(|cx| {
            *self.waiter.lock().unwrap() = Some(cx.waker().clone());
            self.poll_reviews();
            let generation = self.state.borrow().generation;
            if self.observed != generation {
                self.observed = generation;
                return Poll::Ready(());
            }
            Poll::Pending
        }).await;
        Some(())
    }

    fn get(&mut self, _: &mut Context) {self.observed = self.state.borrow().generation;}
}

macro_rules! callback {
    ($name:ident, $($signature:tt)+) => {
        pub trait $name: $($signature)+ + dyn_clone::DynClone + 'static {}
        impl<F: $($signature)+ + Clone + 'static> $name for F {}
        dyn_clone::clone_trait_object!($name);
        impl Debug for dyn $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($name))
            }
        }
    };
}

callback!(Callback, FnMut(&mut Context, &Theme));
callback!(PageContent, Fn(&mut Context, &Theme) -> Box<dyn Drawable>);
callback!(PageLifecycle, Fn(&mut Context, &Theme, Option<crate::NavFn>, usize) -> PageCallbacks);
callback!(PageEvent, FnMut(&mut Context, &mut PageView, &dyn prism::events::DynEvent) -> bool);
callback!(QrCodeFound, FnMut(&mut Context, String));
callback!(PlaybackCallback, FnMut(&mut Context, PlaybackAction));
callback!(SendFn, FnMut(&mut Context, &mut String));

pub trait ValidFn: for<'a> Validate<&'a mut String, bool> {}
impl<V: for<'a> Validate<&'a mut String, bool>> ValidFn for V {}
dyn_clone::clone_trait_object!(ValidFn);
impl Debug for dyn ValidFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("ValidFn")}
}

macro_rules! constructors {
    ($($(#[$attribute:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $result:ty;)+) => {
        pub trait DesignSystem: Debug + Any {
            fn new(config: crate::ChkTheme, assets: Assets) -> Self where Self: Sized;
            fn colors(&self) -> &ptsd::ColorResources;
            fn image(&self, name: &str) -> Option<prism::hardware::Image>;
            fn with_image(&self, name: &str, image: prism::hardware::Image) -> Box<dyn DesignSystem>;
            fn fonts(&self) -> &ptsd::FontResources;
            fn configure_gifs(&self, key: &str);
            fn gif_bytes(&self, gif: &Gif) -> GifBytes;
            fn page(&self, theme: &Theme, header: Header, content: Content, footer: Option<Footer>) -> Box<dyn PageSurface>;
            $($(#[$attribute])* fn $name(&self, theme: &Theme, $($arg: $ty),*) -> $result;)+
        }

        #[derive(Debug, Clone)]
        pub struct Theme(Rc<dyn DesignSystem>, Rc<MediaConsent>, crate::Messaging, LeftGroupCache);

        impl Theme {
            pub fn new(backend: impl DesignSystem) -> Self {
                Self(Rc::new(backend), Rc::new(MediaConsent::default()), crate::Messaging::default(), Rc::default())
            }
            pub fn image(&self, name: &str) -> Option<prism::hardware::Image> {self.0.image(name)}
            pub fn with_image(&self, name: &str, image: prism::hardware::Image) -> Self {
                Self(Rc::from(self.0.with_image(name, image)), self.1.clone(), self.2.clone(), self.3.clone())
            }
            pub fn left_group(&self, ctx: &Context, room: Id) -> Option<Rc<crate::messages::LeftGroup>> {
                let key = (ctx.air.me(), room);
                if let Some(snapshot) = self.3.borrow().get(&key) {return snapshot.clone();}
                let snapshot = crate::messages::LeftGroup::load(ctx, room).map(Rc::new);
                self.3.borrow_mut().insert(key, snapshot.clone());
                snapshot
            }
            pub fn remember_left_group(&self, snapshot: crate::messages::LeftGroup) {
                self.3.borrow_mut().insert((snapshot.owner, snapshot.room), Some(Rc::new(snapshot)));
            }
            pub fn with_messaging(mut self, policy: Option<Rc<dyn crate::MessagingPolicy>>) -> Self {
                self.2 = crate::Messaging::new(policy);
                self
            }
            pub fn messaging(&self) -> crate::Messaging {self.2.clone()}
            pub fn with_received_media_warning(self, enabled: bool) -> Self {
                self.1.set_enabled(enabled);
                self
            }
            pub fn media_state(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
                self.1.media_state(ctx, self, author, id, body)
            }
            pub(crate) fn media_progress(&self, ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
                self.1.progress(ctx, id, body)
            }
            pub fn media_obscured(&self, ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> bool {
                self.media_state(ctx, author, id, body) != MediaState::Visible
            }
            pub(crate) fn request_media(&self, me: Name, messages: impl Iterator<Item = Id>) {
                self.1.request(me, messages);
            }
            pub fn reveal_media(&self, me: Name, id: Id) {self.1.reveal(me, id);}
            pub fn media_consent(&self) -> MediaConsent {
                let generation = self.1.state.borrow().generation;
                MediaConsent::subscribe(self.1.state.clone(), generation)
            }
            pub fn downcast_ref<D: DesignSystem>(&self) -> Option<&D> {
                (self.0.as_ref() as &dyn Any).downcast_ref()
            }
            pub fn colors(&self) -> &ptsd::ColorResources {self.0.colors()}
            pub fn fonts(&self) -> &ptsd::FontResources {self.0.fonts()}
            pub fn configure_gifs(&self, key: &str) {self.0.configure_gifs(key);}
            pub fn gif_bytes(&self, gif: &Gif) -> GifBytes {self.0.gif_bytes(gif)}
            #[allow(clippy::too_many_arguments, reason = "Page setup is supplied directly at construction.")]
            pub fn page(
                &self, ctx: &mut Context, header: Header, content: Content, footer: Option<Footer>,
                fields: Vec<(String, Range<usize>)>, disabled: bool, identity: Option<String>,
                on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
                on_create: Option<ListenCallback<PageView>>,
            ) -> PageView {
                PageView::new(
                    ctx, self.0.page(self, header, content, footer), fields, disabled,
                    identity, on_event, on_show, on_create,
                )
            }
            $($(#[$attribute])* pub fn $name(&self, $($arg: $ty),*) -> $result {
                self.0.$name(self, $($arg),*)
            })+
        }
    };
}

constructors! {
    fn interface(ctx: &mut Context, roots: Vec<crate::RootInfo>, keyboard: Option<Box<dyn Drawable>>) -> Box<dyn Drawable>;
    fn edge_to_edge(header: Header, content: Box<dyn Drawable>, inset: bool) -> Box<dyn Drawable>;
    fn slider_input(start: f32, label: Option<&str>, description: Option<&str>) -> Control;
    fn text_input(id: Uuid, preset: Option<&str>, label: Option<&str>, placeholder: &str) -> Control;
    fn choice_input(index: usize, items: Vec<(&str, &str, Box<dyn Callback>)>) -> Control;
    fn currency_input(instructions: &str) -> Control;
    fn number_input(instructions: &str) -> Control;
    fn date_input(instructions: &str) -> Control;
    fn time_input(instructions: &str) -> Control;
    fn keypad() -> Box<dyn Drawable>;
    fn selection_input(selector: Selector) -> Control;
    fn scanner_input(on_find: Box<dyn QrCodeFound>) -> Control;
    fn text_view(text: &str, size: TextSize, style: TextStyle, align: Align) -> Box<dyn Drawable>;
    fn alert_view(text: &str, action: Option<(String, Box<dyn Callback>)>) -> Box<dyn Drawable>;
    fn icon_view(icon: Icons, size: f32) -> Box<dyn Drawable>;
    fn image_view(name: &str, width: f32) -> Box<dyn Drawable>;
    fn data_text(label: &str, data: Option<&str>, instructions: &str, actions: Option<Vec<crate::ActionPresentation>>) -> Box<dyn Drawable>;
    fn data_table(label: &str, items: Vec<(String, String)>, actions: Option<Vec<crate::ActionPresentation>>) -> Box<dyn Drawable>;
    fn data_list(
        label: &str, instructions: Option<&str>, items: Vec<crate::ListItem>,
        actions: Option<Vec<crate::ActionPresentation>>,
    ) -> Box<dyn Drawable>;
    fn currency_view(amount: Number, instructions: &str) -> Box<dyn Drawable>;
    fn number_view(number: Number, instructions: &str) -> Box<dyn Drawable>;
    fn list_section(label: Option<String>, instructions: Option<String>, items: Vec<crate::ListItem>) -> Box<dyn Drawable>;
    fn qr_code(data: &str) -> Box<dyn Drawable>;
    fn avatar_display(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>) -> Box<dyn Drawable>;
    fn quick_actions(offset: Offset, actions: Vec<crate::ActionPresentation>) -> Box<dyn Drawable>;
    fn icon_actions(actions: Vec<(Icons, Box<dyn Callback>)>) -> Box<dyn Drawable>;
    fn list_item(item: &crate::ListItem) -> ListItemView;
    fn avatar_input(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>, action: Option<Box<dyn Callback>>) -> AvatarView;
    fn photo_view(photo: &Photo) -> Box<dyn Drawable>;
    fn video_poster(photo: &Photo, action: Box<dyn PlaybackCallback>) -> VideoView;
    fn video_player(player: prism::hardware::Player, size: (u32, u32), action: Box<dyn PlaybackCallback>) -> VideoView;
    fn camera_view(disabled: bool, capture: Box<dyn Callback>) -> CameraView;
    fn message_group(ctx: &mut Context, messages: Vec<MessageView>, group: bool, room: bool) -> MessageGroups;
    fn typing_indicator(name: Option<&str>) -> TypingIndicator;
}

#[derive(Debug, Clone)]
pub enum Header {
    Stack {title: String, action: Option<(Icons, Box<dyn Callback>)>},
    End {title: String},
    Home {title: String, action: Option<(Icons, Box<dyn Callback>)>},
    Leading {title: String, action: Option<(Icons, Box<dyn Callback>)>},
    Messaging {
        title: String, profiles: Vec<ProfileView>, avatar: Option<AvatarContent>,
        steps: usize, info: Option<Box<dyn Callback>>,
    },
}

impl Header {
    pub fn title(&self) -> &str {
        match self {
            Header::Stack {title, ..} | Header::End {title} | Header::Home {title, ..}
            | Header::Leading {title, ..} | Header::Messaging {title, ..} => title,
        }
    }

    pub fn stack(title: &str, action: Option<(Icons, Box<dyn Callback>)>) -> Self {
        Header::Stack {title: title.into(), action}
    }
    pub fn stack_end(title: &str) -> Self {Header::End {title: title.into()}}
    pub fn home(title: &str, action: Option<(Icons, Box<dyn Callback>)>) -> Self {
        Header::Home {title: title.into(), action}
    }
    pub fn home_leading(title: &str, action: Option<(Icons, Box<dyn Callback>)>) -> Self {
        Header::Leading {title: title.into(), action}
    }
    pub fn messaging(title: String, profiles: Vec<ProfileView>, avatar: Option<AvatarContent>, steps: usize, info: Option<Box<dyn Callback>>) -> Self {
        Header::Messaging {title, profiles, avatar, steps, info}
    }
}

#[derive(Debug, Clone)]
pub enum Footer {
    Stack {
        label: Option<String>, action: Box<dyn Callback>,
        secondary: Option<(String, Box<dyn Callback>)>,
    },
    End {steps: Option<usize>},
    Home {first: Option<(String, Box<dyn Callback>)>, second: Option<(String, Box<dyn Callback>)>},
    Alert {notice: String, action: Option<(String, Box<dyn Callback>)>},
    Input {
        placeholder: String, on_send: Box<dyn SendFn>, valid: Box<dyn ValidFn>, attachments: bool,
    },
}

impl Footer {
    pub fn stack(label: Option<&str>, action: Box<dyn Callback>, secondary: Option<(String, Box<dyn Callback>)>) -> Self {
        Footer::Stack {label: label.map(str::to_owned), action, secondary}
    }
    pub fn stack_end(steps: Option<usize>) -> Self {Footer::End {steps}}
    pub fn home(first: Option<(String, Box<dyn Callback>)>, second: Option<(String, Box<dyn Callback>)>) -> Self {
        Footer::Home {first, second}
    }
    pub fn alert(notice: &str) -> Self {Footer::Alert {notice: notice.into(), action: None}}
    pub fn input(placeholder: &str, on_send: impl SendFn, valid: impl ValidFn) -> Self {
        Footer::Input {
            placeholder: placeholder.into(), on_send: Box::new(on_send), valid: Box::new(valid),
            attachments: true,
        }
    }
    pub fn text_input(placeholder: &str, on_send: impl SendFn, valid: impl ValidFn) -> Self {
        Footer::Input {
            placeholder: placeholder.into(), on_send: Box::new(on_send), valid: Box::new(valid),
            attachments: false,
        }
    }
}
