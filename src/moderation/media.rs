use ::moderation::{filtering::MediaChecks, models::ScanMedia};
pub use ::moderation::filtering::{LocalFilter, MediaState};
use prism::air::{Id, Name};
use prism::drawable::Drawable;
use prism::events::{ChangeHandler, ListenCallback, ListenFuture};
use ptsd::navigation::NavigationEvent;

use std::{cell::{Cell, OnceCell}, future::Future, pin::Pin, rc::Rc, sync::Arc};

use crate::design_system::{Context, MediaProgress, MessageView, Theme};
use crate::messages::{MessageContent, VideoClip};
use crate::{Action, App, Display, Flow, Icons, ListWatch, Watcher};

type ReceivedMediaFactory = Rc<dyn Fn(&Context) -> MediaChecks>;

impl Watcher for MediaChecks {
    type Output = ();
    async fn next(&mut self) -> Option<()> {MediaChecks::next(self).await; Some(())}
    fn get(&mut self, _: &mut Context) {self.observe();}
}

#[derive(Clone, Debug)]
pub struct ReceivedMedia {
    inner: Box<dyn Drawable>,
    messages: Vec<MessageView>,
    group: bool,
    room: bool,
    owner: Name,
    theme: Theme,
    updates: (MediaChecks, Option<ListWatch<VideoClip>>),
}

impl ReceivedMedia {
    pub fn configure<A: App>(ctx: &mut Context) {
        let media = OnceCell::new();
        ctx.set_resource::<ReceivedMediaFactory>(Rc::new(move |ctx| {
            media.get_or_init(|| MediaChecks::new(A::media_filter(ctx))).subscribe()
        }));
    }

    pub fn protect_view(mut view: MessageView, ctx: &mut Context) -> MessageView {
        view.state = ReceivedMedia::state(ctx, view.author.name, view.id, &view.body);
        if view.state == MediaState::Checking {
            let (id, author, body, mut open) =
                (view.id, view.author.name, view.body.clone(), view.on_click);
            view.on_click = Box::new(move |ctx: &mut Context, theme: &Theme| {
                if ReceivedMedia::state(ctx, author, id, &body) == MediaState::Visible {
                    open(ctx, theme);
                }
            });
        }
        if view.state == MediaState::Covered {
            let (id, author, body, mut open) =
                (view.id, view.author.name, view.body.clone(), view.on_click);
            view.on_click = Box::new(move |ctx: &mut Context, theme: &Theme| {
                if ReceivedMedia::state(ctx, author, id, &body) == MediaState::Visible {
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
                Flow::action_target(
                    ("Media warning", concat!(
                        "This media may contain sensitive content.\n",
                        "Only continue if you want to view it.",
                    )),
                    Display::icon(Icons::Info), ("View anyway", proceed),
                    ("Cancel", Action::None), None,
                ).show(ctx, theme);
            });
        }
        view
    }

    pub fn get(ctx: &Context) -> MediaChecks {
        match ctx.resource::<ReceivedMediaFactory>() {
            Some(initialize) => initialize(ctx),
            None => ctx.resource_or_default::<MediaChecks>().subscribe(),
        }
    }

    pub fn state(ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
        if ctx.air.me() == author || matches!(body, MessageContent::Text(_) | MessageContent::System(_)) {
            return MediaState::Visible;
        }
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(), _ => true,
        };
        ReceivedMedia::get(ctx).state(ctx.air.me(), id, complete, |filter| {
            let prepared: Pin<Box<dyn Future<Output = ScanMedia>>> = match body {
                MessageContent::Photo(photo) => Box::pin(std::future::ready(ScanMedia::Photo(Arc::from(photo.jpeg())))),
                MessageContent::Sticker(sticker) => Box::pin(std::future::ready(ScanMedia::Sticker {
                    bytes: Arc::from(sticker.bytes()), image: sticker.image(),
                })),
                MessageContent::Gif(gif) => {
                    let (gifs, gif) = (ptsd::media::Gifs::get(ctx), gif.clone());
                    Box::pin(async move {ScanMedia::Gif(gifs.bytes(&gif).await.unwrap())})
                }
                MessageContent::Video(video) => Box::pin(std::future::ready(ScanMedia::Video {
                    poster: Arc::from(video.poster.jpeg()), bytes: VideoClip::find(ctx, video.clip),
                })),
                MessageContent::Text(_) | MessageContent::System(_) => return Box::pin(
                    std::future::ready(::moderation::filtering::PreparedMediaCheck::Ready(false)),
                ),
            };
            filter.prepare(prepared, ctx.hardware.clone())
        })
    }

    pub fn progress(ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(), _ => true,
        };
        ReceivedMedia::get(ctx).progress(ctx.air.me(), id, complete)
    }

    pub fn build(
        ctx: &mut Context, theme: &Theme, mut messages: Vec<MessageView>, group: bool, room: bool,
    ) -> Box<dyn Drawable> {
        if !messages.iter().any(|message| {
            message.author.name != ctx.air.me() && matches!(message.body,
                MessageContent::Photo(_) | MessageContent::Sticker(_)
                    | MessageContent::Gif(_) | MessageContent::Video(_))
        }) {return theme.message_group(ctx, messages, group, room);}
        let media = ReceivedMedia::get(ctx);
        for message in &mut messages {
            message.state = ReceivedMedia::state(ctx, message.author.name, message.id, &message.body);
            message.progress = ReceivedMedia::progress(ctx, message.id, &message.body);
        }
        let clips = messages.iter().any(|message| matches!(message.body, MessageContent::Video(_)))
            .then(|| ListWatch::new(ctx.air.instances::<VideoClip>()));
        let views = messages.iter().cloned().map(|view| ReceivedMedia::protect_view(view, ctx)).collect();
        theme.controller(Box::new(ReceivedMedia {
            inner: theme.message_group(ctx, views, group, room),
            messages, group, room, owner: ctx.air.me(), theme: theme.clone(),
            updates: (media, clips),
        }))
    }

    pub fn refresh(&mut self, ctx: &mut Context) {
        let mut changed = false;
        let _ = self.updates.get(ctx);
        for message in &mut self.messages {
            let state = ReceivedMedia::state(ctx, message.author.name, message.id, &message.body);
            let progress = ReceivedMedia::progress(ctx, message.id, &message.body);
            // A completed progressive player already owns its verified source
            // and playhead. Keep it until this group leaves the page; ReceivedMedia
            // retains only a weak reference once a view binds the source.
            let retain_player = state == MediaState::Visible && message.state != MediaState::Covered
                && message.progress.as_ref().is_some_and(|previous| {
                    progress.as_ref().is_none_or(|next| previous.same(next))
                });
            let same_progress = match (&message.progress, &progress) {
                (Some(previous), Some(next)) => previous.same(next),
                (None, None) => true,
                _ => retain_player,
            };
            changed |= (!retain_player && message.state != state) || !same_progress;
            message.state = state;
            if !retain_player {message.progress = progress;}
        }
        if !changed {return;}
        let messages = self.messages.iter().cloned()
            .map(|view| ReceivedMedia::protect_view(view, ctx)).collect();
        self.inner = self.theme.message_group(ctx, messages, self.group, self.room);
    }
}

impl crate::Controller for ReceivedMedia {
    fn view(&self) -> &dyn Drawable {self.inner.as_ref()}
    fn view_mut(&mut self) -> &mut dyn Drawable {self.inner.as_mut()}
    fn visible(&mut self, visible: bool) {
        if visible {self.updates.0.request(self.owner, self.messages.iter().map(|message| message.id));}
    }
    fn changed(&mut self) -> ListenFuture<'_, dyn crate::Controller> {
        let inner: ListenFuture<'_, Self> = Box::pin(async {
            // Listen on the concrete drawable that receives the callback below.
            let callback = self.inner.as_mut().changed().await;
            Box::new(move |target: &mut Self, ctx: &mut Context| {
                callback(target.inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback<Self>
        });
        let updates: ListenFuture<'_, Self> = Box::pin(async {
            if self.updates.next().await.is_none() {std::future::pending::<()>().await;}
            Box::new(|target: &mut Self, ctx: &mut Context| target.refresh(ctx)) as ListenCallback<Self>
        });
        Box::pin(async move {
            let callback = ChangeHandler::select(vec![inner, updates]).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.downcast_mut::<Self>().unwrap(), ctx);
            }) as ListenCallback<dyn crate::Controller>
        })
    }
}

