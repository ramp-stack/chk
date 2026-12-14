use ::moderation::{filtering::MediaChecks, models::ScanMedia};
pub use ::moderation::filtering::{LocalFilter, MediaState};
use prism::air::{Id, Name};
use prism::drawable::Drawable;
use ptsd::navigation::NavigationEvent;

use std::{cell::{Cell, OnceCell}, future::Future, pin::Pin, rc::Rc, sync::Arc};

use crate::design_system::{Context, MediaProgress, MessageView, Theme};
use crate::messages::{MessageContent, VideoClip};
use crate::{Action, App, Display, Flow, Icons, ListWatch, Watcher};

impl Watcher for MediaChecks {
    type Output = ();
    async fn next(&mut self) -> Option<()> {MediaChecks::next(self).await; Some(())}
    fn get(&mut self, _: &mut Context) {self.observe();}
}

pub struct ReceivedMedia;

impl ReceivedMedia {
    pub fn configure<A: App>(ctx: &mut Context) {
        let media = OnceCell::new();
        ctx.set_resource::<Rc<dyn Fn(&Context) -> MediaChecks>>(Rc::new(move |ctx| {
            media.get_or_init(|| MediaChecks::new(A::media_filter(ctx))).subscribe()
        }));
    }

    pub fn protect_view(mut view: MessageView, ctx: &mut Context) -> MessageView {
        view.media = ReceivedMedia::watch(ctx, view.author.name, view.id, view.body.clone());
        let (id, author, body, mut open) = (view.id, view.author.name, view.body.clone(), view.on_click);
        view.on_click = Box::new(move |ctx: &mut Context, theme: &Theme| {
            match ReceivedMedia::state(ctx, author, id, &body) {
                MediaState::Checking => return,
                MediaState::Visible => {open(ctx, theme); return;}
                MediaState::Covered => {}
            }
            let owner = ctx.air.me();
            let open = open.clone();
            let accepted = Rc::new(Cell::new(false));
            let proceed = Action::custom(move |ctx: &mut Context, theme: &Theme| {
                if ctx.air.me() != owner || accepted.replace(true) {return;}
                let theme = theme.clone();
                let mut open = open.clone();
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    if ctx.air.me() != owner {return;}
                    ReceivedMedia::get(ctx).reveal(owner, id);
                    open(ctx, &theme);
                }));
            });
            Flow::action_target(
                ("Media warning", "This media may contain sensitive content.\nOnly continue if you want to view it."),
                Display::icon(Icons::Info), ("View anyway", proceed), ("Cancel", Action::None), None,
            ).show(ctx, theme);
        });
        view
    }

    pub fn get(ctx: &Context) -> MediaChecks {
        match ctx.resource::<Rc<dyn Fn(&Context) -> MediaChecks>>() {
            Some(initialize) => initialize(ctx),
            None => ctx.resource_or_default::<MediaChecks>().subscribe(),
        }
    }

    pub fn state(ctx: &mut Context, author: Name, id: Id, body: &MessageContent) -> MediaState {
        ReceivedMedia::watch(ctx, author, id, body.clone()).value().0
    }

    pub fn progress(ctx: &mut Context, id: Id, body: &MessageContent) -> Option<MediaProgress> {
        let complete = match body {
            MessageContent::Video(video) => VideoClip::find(ctx, video.clip).is_some(), _ => true,
        };
        ReceivedMedia::get(ctx).progress(ctx.air.me(), id, complete)
    }

    pub fn watch(ctx: &Context, author: Name, id: Id, body: MessageContent) -> crate::Watch<(MediaState, Option<MediaProgress>)> {
        let owner = ctx.air.me();
        if owner == author || matches!(body, MessageContent::Text(_) | MessageContent::System(_)) {
            return (MediaState::Visible, None).into();
        }
        let hardware = ctx.hardware.clone();
        let gifs = matches!(body, MessageContent::Gif(_)).then(|| ptsd::media::Gifs::get(ctx));
        crate::Watch::new((ReceivedMedia::get(ctx), matches!(body, MessageContent::Video(_))
            .then(|| ListWatch::new(ctx.air.instances::<VideoClip>()))),
            async |updates| {updates.next().await;},
            move |(media, clips)| {
                let bytes = if let MessageContent::Video(video) = &body {
                    clips.as_ref().unwrap().snapshot().iter().find_map(|clip| {
                        let clip = clip.pending();
                        (clip.id == video.clip).then(|| clip.mp4.0.clone())
                    })
                } else {None};
                let complete = !matches!(body, MessageContent::Video(_)) || bytes.is_some();
                let state = media.state(owner, id, complete, |filter| {
                    let prepared: Pin<Box<dyn Future<Output = ScanMedia>>> = match &body {
                        MessageContent::Photo(photo) => Box::pin(std::future::ready(ScanMedia::Photo(Arc::from(photo.jpeg())))),
                        MessageContent::Sticker(sticker) => Box::pin(std::future::ready(ScanMedia::Sticker {
                            bytes: Arc::from(sticker.bytes()), image: sticker.image(),
                        })),
                        MessageContent::Gif(gif) => {
                            let (gifs, gif) = (gifs.clone().unwrap(), gif.clone());
                            Box::pin(async move {ScanMedia::Gif(gifs.bytes(&gif).await.unwrap())})
                        }
                        MessageContent::Video(video) => Box::pin(std::future::ready(ScanMedia::Video {
                            poster: Arc::from(video.poster.jpeg()), bytes,
                        })),
                        MessageContent::Text(_) | MessageContent::System(_) => return Box::pin(
                            std::future::ready(::moderation::filtering::PreparedMediaCheck::Ready(false)),
                        ),
                    };
                    filter.prepare(prepared, hardware.clone())
                });
                media.request(owner, std::iter::once(id));
                (state, media.progress(owner, id, complete))
            },
        )
    }

    pub fn build(
        ctx: &mut Context, theme: &Theme, messages: Vec<MessageView>, group: bool, room: bool,
    ) -> Box<dyn Drawable> {
        let messages = messages.into_iter().map(|view| ReceivedMedia::protect_view(view, ctx)).collect();
        theme.message_group(ctx, messages, group, room)
    }
}
