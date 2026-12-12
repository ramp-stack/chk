use prism::air::{Instance, Instances};
use prism::drawable::Component;
use prism::events::{ChildEvent, DynEvent, Event, OnChange, OnEvent, on_change, on_event};
use prism::hardware::{Frame, Media, Player};
use ptsd::layout::Stack;
use uuid::Uuid;

use std::time::{Duration, Instant};

use crate::design_system::{
    Context, PlaybackAction as Action, PlaybackBadge as BadgeKind, ScrubPhase as Phase,
    Theme, Video, VideoClip, VideoView,
};

#[derive(Debug, Component, Clone)]
pub struct VideoPlayback {
    layout: Stack,
    view: VideoView,
    #[skip]
    video: Option<Video>,
    #[skip]
    clips: Option<Instances<VideoClip>>,
    #[skip]
    theme: Theme,
    #[skip]
    token: Uuid,
    #[skip]
    state: State,
    #[skip]
    shown: Shown,
}

impl VideoPlayback {
    pub fn new(ctx: &mut Context, theme: &Theme, video: Video) -> Self {
        let token = Uuid::new_v4();
        let action = Box::new(move |ctx: &mut Context, action: Action| {
            ctx.emit(VideoEvent(token, action));
        });
        let loaded = VideoClip::find(ctx, video.clip).map(|bytes| {
            Media::read(std::io::Cursor::new(bytes)).and_then(|media| {
                let size = media.video.dimensions().ok_or("Media has no video track")?;
                ctx.hardware.player(media.player()).map(|player| (player, size))
            })
        });
        let (view, state, shown, clips) = match loaded {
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
                let progress = if duration.is_zero() {0.0} else {
                    (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
                };
                let view = theme.video_player(player.clone(), size, badge, playing,
                    shown.second, shown.duration, progress, action);
                (view, State::Ready {player, scrubbing: None}, shown, None)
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
                let view = theme.video_poster(&video.poster, badge, false, 0, shown.duration, 0.0, action);
                (view, state, shown, clips)
            }
        };
        VideoPlayback {
            layout: Stack::fill(), view,
            video: Some(video), theme: theme.clone(), token,
            state, shown, clips,
        }
    }

    /// Reuse the standard controls without encoding or uploading a derived video.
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
        let progress = if duration.is_zero() {0.0} else {
            (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
        };
        VideoPlayback {
            layout: Stack::fill(),
            view: theme.video_player(player.clone(), size, badge, playing,
                shown.second, shown.duration, progress,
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
                let badge = if error.is_some() {
                    BadgeKind::Unplayable
                } else if playing {
                    BadgeKind::None
                } else { BadgeKind::Play };
                if scrubbing.is_none() {
                    self.view.progress(if duration.is_zero() {0.0} else {
                        (position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0) as f32
                    });
                }
                (badge, playing, position, duration)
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
                let duration = player.duration().unwrap();
                let to = duration.mul_f64(value.clamp(0.0, 1.0) as f64);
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
}

#[on_event]
impl OnEvent<VideoEvent> for VideoPlayback {
    fn on(&mut self, _ctx: &mut Context, event: VideoEvent) -> Vec<Box<dyn DynEvent>> {
        if event.0 != self.token {return vec![Box::new(event)]}
        self.act(event.1);
        vec![]
    }
}

#[on_change(async {
    match &mut self.clips {
        Some(clips) => clips.next().await,
        None => std::future::pending().await,
    }
})]
impl OnChange<Instance<VideoClip>> for VideoPlayback {
    fn on_change(&mut self, ctx: &mut Context, clip: Instance<VideoClip>) {
        if self.video.as_ref().is_some_and(|video| clip.pending().id == video.clip) {
            self.load(ctx);
            self.update(None);
        }
    }
}

#[on_change(async {
    match &mut self.state {
        State::Ready {player, ..} => player.next().await,
        _ => std::future::pending().await,
    }
})]
impl OnChange<Frame> for VideoPlayback {
    fn on_change(&mut self, _ctx: &mut Context, playback: Frame) { self.update(Some(playback)); }
}

#[derive(Debug, Clone)]
enum State {
    Waiting,
    Ready {player: Player, scrubbing: Option<Scrubbing>},
    Unplayable,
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
