use prism::air::{Instance, Instances};
use prism::events::{ChildEvent, DynEvent, Event, MediaEvent};
use prism::hardware::{Frame, Media, Player};
use uuid::Uuid;

use std::time::{Duration, Instant};

use crate::design_system::{
    Context, PlaybackAction as Action, PlaybackBadge as BadgeKind, ScrubPhase as Phase,
    Theme, Video, VideoClip, VideoView,
};

#[derive(Debug, Clone)]
pub struct VideoPlayback {
    view: VideoView,
    video: Option<Video>,
    clips: Option<Instances<VideoClip>>,
    theme: Theme,
    token: Uuid,
    state: State,
    shown: Shown,

}

impl VideoPlayback {
    pub fn new(ctx: &mut Context, theme: &Theme, video: Video) -> Self {
        let token = Uuid::new_v4();
        let action = Box::new(move |ctx: &mut Context, action: Action| {
            ctx.emit(VideoEvent(token, action));
        });
        let (view, state, shown, clips) = match VideoClip::find(ctx, video.clip).map(|bytes| {
            Media::read(std::io::Cursor::new(bytes)).and_then(|media| {
                let size = media.video.dimensions().ok_or("Media has no video track")?;
                ctx.hardware.player(media.player()).map(|player| (player, size))
            })
        }) {
            Some(Ok((player, size))) => {
                player.start();
                let position = player.position();
                let duration = player.duration().unwrap();
                let playing = player.error().is_none() && player.is_playing();
                let badge = if player.error().is_some() {BadgeKind::Unplayable}
                    else if playing {BadgeKind::None} else {BadgeKind::Play};
                let shown = Shown {
                    badge, playing, second: position.as_secs(),
                    duration: duration.as_secs_f64().round() as u64,
                };
                (theme.video_player(player.clone(), size, badge, playing,
                    shown.second, shown.duration, if duration.is_zero() {0.0} else {
                        (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
                    }, action), State::Ready {player, scrubbing: None}, shown, None)
            }
            unavailable => {
                let (state, badge, clips) = if unavailable.is_some() {
                    (State::Unplayable, BadgeKind::Unplayable, None)
                } else {
                    (State::Waiting, BadgeKind::Loading, Some(ctx.air.instances::<VideoClip>()))
                };
                let shown = Shown {
                    badge, playing: false, second: 0,
                    duration: (video.duration_ms as f64 / 1000.0).round() as u64,
                };
                (theme.video_poster(&video.poster, badge, false, 0, shown.duration, 0.0, action), state, shown, clips)
            }
        };
        VideoPlayback {
            view,
            video: Some(video), theme: theme.clone(), token,
            state, shown, clips,
        }
    }

    pub fn from_player(theme: &Theme, player: Player, size: (u32, u32)) -> Self {
        let token = Uuid::new_v4();
        player.start();
        let position = player.position();
        let duration = player.duration().unwrap();
        let playing = player.error().is_none() && player.is_playing();
        let badge = if player.error().is_some() {BadgeKind::Unplayable}
            else if playing {BadgeKind::None} else {BadgeKind::Play};
        let shown = Shown {
            badge, playing, second: position.as_secs(),
            duration: duration.as_secs_f64().round() as u64,
        };
        VideoPlayback {
            view: theme.video_player(player.clone(), size, badge, playing,
                shown.second, shown.duration, if duration.is_zero() {0.0} else {
                    (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
                },
                Box::new(move |ctx: &mut Context, action: Action| {
                    ctx.emit(VideoEvent(token, action));
                })),
            video: None, clips: None,
            theme: theme.clone(), token,
            state: State::Ready {player, scrubbing: None}, shown,
        }
    }

    pub fn load(&mut self, ctx: &mut Context) {
        if let State::Waiting = self.state
            && let Some(video) = &self.video
            && let Some(bytes) = VideoClip::find(ctx, video.clip)
        {
            let player = Media::read(std::io::Cursor::new(bytes)).and_then(|media| {
                let size = media.video.dimensions().ok_or("Media has no video track")?;
                ctx.hardware.player(media.player()).map(|player| (player, size))
            });
            self.clips = None;
            self.state = match player {
                Ok((player, size)) => {
                    player.start();
                    self.view.set_player(player.clone(), size);
                    State::Ready { player, scrubbing: None }
                }
                Err(_) => State::Unplayable,
            };
        }
    }

    pub fn update(&mut self, playback: Option<Frame>) {
        let duration = Duration::from_millis(self.video.as_ref().map_or(0, |video| video.duration_ms));
        let (badge, playing, position, duration) = match &self.state {
            State::Waiting => (BadgeKind::Loading, false, Duration::ZERO, duration),
            State::Unplayable => (BadgeKind::Unplayable, false, Duration::ZERO, duration),
            State::Ready { player, scrubbing } => {
                let (position, duration, playing) = playback
                    .map(|event| (event.position, event.duration.unwrap(), event.playing))
                    .unwrap_or_else(|| {
                        (player.position(), player.duration().unwrap(), player.is_playing())
                    });
                let error = player.error();
                let playing =
                    error.is_none() && (playing || scrubbing.is_some_and(|s| s.was_playing));
                if scrubbing.is_none() {
                    self.view.progress(if duration.is_zero() {0.0} else {
                        (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
                    });
                }
                (if error.is_some() {
                    BadgeKind::Unplayable
                } else if playing {
                    BadgeKind::None
                } else { BadgeKind::Play }, playing, position, duration)
            }
        };

        let shown = Shown {
            badge, playing, second: position.as_secs(),
            duration: duration.as_secs_f64().round() as u64,
        };
        if self.shown.badge != shown.badge {
            self.view.badge(&self.theme, badge);
        }
        if self.shown.playing != shown.playing {
            self.view.playing(&self.theme, playing);
        }
        if self.shown.second != shown.second {
            self.view.position(&self.theme, shown.second);
        }
        if self.shown.duration != shown.duration {
            self.view.duration(&self.theme, shown.duration);
        }
        self.shown = shown;
    }

    pub fn act(&mut self, action: Action) {
        let State::Ready { player, scrubbing } = &mut self.state else { return };
        match action {
            Action::Toggle if player.is_playing() => player.stop(),
            Action::Toggle => player.start(),
            Action::Scrub(value, phase) => {
                let to = player.duration().unwrap().mul_f64(value.clamp(0.0, 1.0) as f64);
                match phase {
                    Phase::Start => {
                        *scrubbing = Some(Scrubbing {
                            was_playing: player.is_playing(), last_seek: Instant::now(),
                        });
                        player.stop();
                        player.seek(to);
                    }
                    Phase::Move => {
                        if let Some(scrub) = scrubbing
                            && scrub.last_seek.elapsed() >= Duration::from_millis(100)
                        {
                            scrub.last_seek = Instant::now();
                            player.seek(to);
                        }
                    }
                    Phase::End => {
                        player.seek(to);
                        if scrubbing.take().is_some_and(|s| s.was_playing) { player.start(); }
                    }
                }
            }
        }
    }

    pub fn on_media_event(&mut self, _ctx: &mut Context, event: MediaEvent) -> Vec<Box<dyn DynEvent>> {
        if matches!(event, MediaEvent::Pause) {
            if let State::Ready {player, scrubbing} = &mut self.state {
                player.stop();
                *scrubbing = None;
            }
            self.update(None);
            return vec![];
        }
        prism::events![event]
    }
}

impl VideoPlayback {
    pub fn on_clips_changed(&mut self, ctx: &mut Context, clip: Instance<VideoClip>) {
        if self.video.as_ref().is_some_and(|video| clip.pending().id == video.clip) {
            self.load(ctx);
            self.update(None);
        }
    }

    pub fn on_state_changed(&mut self, _ctx: &mut Context, playback: Frame) { self.update(Some(playback)); }
}

#[derive(Debug, Clone)]
enum State {
    Waiting,
    Ready {player: Player, scrubbing: Option<Scrubbing>},
    Unplayable,
}
impl crate::Controller for VideoPlayback {
    fn view(&self) -> &dyn prism::drawable::Drawable {self.view.view()}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {self.view.view_mut()}
    fn expands(&self) -> bool {true}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(value) = event.downcast_ref::<MediaEvent>() {return self.on_media_event(ctx, *value);}
        if let Some(value) = event.downcast_ref::<VideoEvent>() {
            let event = *value;
            if event.0 != self.token {return vec![Box::new(event)]}
            self.act(event.1);
            return vec![];
        }
        vec![event]
    }
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.clips;
        waits.push(Box::pin(async move {
            let update = (async {
                match source {
                    Some(clips) => clips.next().await,
                    None => std::future::pending().await,
                }
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<VideoPlayback>().unwrap().on_clips_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let source = &mut self.state;
        waits.push(Box::pin(async move {
            let update = (async {
                match source {
                    State::Ready {player, ..} => player.next().await,
                    _ => std::future::pending().await,
                }
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<VideoPlayback>().unwrap().on_state_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = self.view.view_mut();
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}

#[derive(Debug, Clone, Copy)]
struct Scrubbing {
    was_playing: bool,
    last_seek: Instant,
}

#[derive(Debug, Clone, PartialEq)]
struct Shown {
    badge: BadgeKind,
    playing: bool,
    second: u64,
    duration: u64,
}

#[derive(Debug, Clone, Copy)]
struct VideoEvent(Uuid, Action);
impl Event for VideoEvent {
    fn pass(&self, _ctx: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children { *child.event = Some(*self); }
    }
}
