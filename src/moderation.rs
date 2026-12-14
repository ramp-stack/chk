pub use ::moderation::{contracts, ModerationConfig};
use ::moderation::contracts::{BanRegistry, ReportKind, UserReport};
pub use ::moderation::filtering::{LocalFilter, MediaState};
use ::moderation::{filtering::MediaChecks, models::ScanMedia};
use prism::air::{Air, Id, Instance, Name};
use prism::drawable::Drawable;
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::{cell::{Cell, OnceCell}, future::Future, pin::Pin, rc::Rc, sync::Arc};

use crate::design_system::{MediaProgress, MessageView};
use crate::messages::{MessageContent, VideoClip};
use crate::{
    Action, ActionItem, App, Bumper, Context, ContractWatch, Display, Flow, FormComplete,
    FormItem, FormValidState, FormValues, Icons, Input, InputValidation, ListItem, ListWatch,
    Offset, Page, State, Theme, Watcher,
};

#[derive(Clone, Debug)]
pub struct Moderation {
    air: Air,
    config: ModerationConfig,
}

impl Moderation {
    pub fn configure<A: App>(ctx: &mut Context) {
        let moderation = OnceCell::new();
        ctx.set_resource::<Rc<dyn Fn(&Context) -> Option<Moderation>>>(Rc::new(move |ctx| {
            moderation.get_or_init(|| A::moderation()
                .filter(|config| config.authority.is_some())
                .map(|config| Moderation::new(ctx, config))).clone()
        }));
    }

    pub fn get(ctx: &Context) -> Option<Moderation> {
        ctx.resource::<Rc<dyn Fn(&Context) -> Option<Moderation>>>().and_then(|initialize| initialize(ctx))
    }

    pub fn new(ctx: &Context, config: ModerationConfig) -> Self {
        if let Some(authority) = config.authority {
            ctx.air.start::<::moderation::ModerationDiscovery>((config.id, authority));
        }
        Moderation {air: ctx.air.clone(), config}
    }

    pub fn action(&self, subject: Name, kind: ReportKind, label: &str) -> ActionItem {
        let moderation = self.clone();
        ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            moderation.flow(ctx, subject, kind)
        }), label, match kind {ReportKind::Appeal => Icons::Info, ReportKind::User => Icons::Report})
    }

    pub fn flow(&self, ctx: &Context, subject: Name, kind: ReportKind) -> Flow {
        let config = &self.config;
        let owner = ctx.air.me();
        let inputs = if kind == ReportKind::Appeal {
            vec![
                FormItem::new("Reason", Input::text(
                    Uuid::new_v4(), "Briefly describe your appeal (up to 160 characters).",
                    None, false, None, None,
                ), Box::new(InputValidation::new(|_: &mut Context, state: State| {
                let State::Text(value) = state else {return FormValidState::Invalid;};
                    Moderation::validate_text(&value, 160)
                }))),
                FormItem::new("Details", Input::text(
                    Uuid::new_v4(), "Explain your appeal (up to 8,000 characters).",
                    None, false, None, None,
                ), Box::new(InputValidation::new(|_: &mut Context, state: State| {
                let State::Text(value) = state else {return FormValidState::Invalid;};
                    Moderation::validate_text(&value, 8000)
                }))),
            ]
        } else {
            vec![
                FormItem::new("Why are you reporting this?", Input::selection(
                    Uuid::new_v4(), "a reason", ModerationConfig::reasons().into_iter().map(|reason| {
                        (ListItem::plain(reason, "", None, None, false, None), reason.to_string())
                    }).collect(), vec![], 1, vec![], false, false), InputValidation::required()),
                FormItem::new("Details (optional)", Input::text(
                    Uuid::new_v4(), "Add anything else you’d like us to know.", None, false, None, None,
                ), Box::new(InputValidation::new(|_: &mut Context, state: State| {
                let State::Text(value) = state else {return FormValidState::Invalid;};
                        if value.trim().is_empty() {FormValidState::Valid}
                        else {Moderation::validate_text(&value, 8000)}
                    }))),
            ]
        };
        let disclosure = match kind {
            ReportKind::Appeal => format!(
                "Your AirName and appeal details will be sent to the {} moderation team.",
                config.app_name,
            ),
            ReportKind::User => format!(
                "Your AirName, the reported AirName, and your report details will be sent \
                 to the {} moderation team.", config.app_name,
            ),
        };
        let moderation = self.clone();
        let submitted = Rc::new(Cell::new(false));
        let submit = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if submitted.get() {return FormComplete::Continue;}
            let Some(reason) = Moderation::reason(values, kind) else {return FormComplete::Stay;};
            let Some(State::Text(details)) = values.get(1) else {return FormComplete::Stay;};
            let report = match moderation.config.submit(&ctx.air, owner, subject, kind, reason, details) {
                Ok(report) => report, Err(error) => return FormComplete::Error(error),
            };
            submitted.set(true);
            if kind == ReportKind::Appeal {
                FormComplete::Reset(Box::new(|_: &mut Context, _: &Theme| {}))
            } else {
                FormComplete::Replace(Box::new(moderation.status(report)))
            }
        });
        Flow::form(inputs, vec![Page::review(
                if kind == ReportKind::Appeal {"Submit appeal"} else {"Submit report"}, None,
                Box::new(move |values: &FormValues| {
                    let mut display = vec![
                        Display::text(&disclosure),
                        Display::cta(
                            "Reason", None, Moderation::reason(values, kind).unwrap(), vec![],
                        ),
                    ];
                    if let Some(State::Text(details)) = values.get(1) && !details.trim().is_empty() {
                        display.push(Display::cta("Details", None, details.trim(), vec![]));
                    }
                    display
                }), submit,
            )], None)
    }

    pub fn reason(values: &FormValues, kind: ReportKind) -> Option<&str> {
        if kind == ReportKind::Appeal && let Some(State::Text(reason)) = values.get(0) {
            return Some(reason.trim());
        }
        if kind == ReportKind::User && let Some(State::Selection(reasons)) = values.get(0)
            && let [reason] = reasons.as_slice() {return Some(reason);}
        None
    }

    pub fn validate_text(value: &str, maximum: usize) -> FormValidState {
        if value.trim().is_empty() {
            FormValidState::Invalid
        } else if value.chars().count() > maximum {
            FormValidState::InvalidWithData(format!("Use no more than {maximum} characters."))
        } else {FormValidState::Valid}
    }

    pub fn status(&self, report: Instance<UserReport>) -> Page {
        let config = self.config.clone();
        let noun = match report.pending().submission.kind {
            ReportKind::Appeal => "Appeal", ReportKind::User => "Report",
        };
        Page::watching(ContractWatch::new(report), move |
            _: &mut Context, _: &Theme, report: Instance<UserReport>,
        | {
            let received = report.confirmed().is_some_and(|report| {
                config.authority.is_some_and(|authority| report.valid(config.id, authority))
                    && report.received
            });
            let title = format!("{noun} {}", if received {"received"} else {"queued"});
            let (icon, message) = if received {
                (Icons::Checkmark, format!(
                    "The {} moderation team will review your submission.", config.app_name,
                ))
            } else {
                (Icons::Send, format!(
                    "Your submission is queued for the {} moderation team.", config.app_name,
                ))
            };
            let mut display = vec![Display::icon(icon), Display::confirmation_message(&message)];
            if !received {
                display.push(Display::instructions(
                    "Delivery requires a connection. \
                     This page will update when your submission is received.",
                ));
            }
            display.push(Display::cta("Reference", None, &report.id().to_string(), vec![]));
            Page::display(&title, display, None, Bumper::Done, Offset::Center)
        })
    }

    pub fn restriction(ctx: &Context) -> Option<String> {
        Moderation::get(ctx)?.config.restricted(&ctx.air).then(|| "You have been banned".into())
    }

    pub fn restriction_page(&self) -> Option<Page> {
        let moderation = self.clone();
        Some(Page::watching(ContractWatch::new(self.config.registry(&self.air)?), move |
            ctx: &mut Context, _: &Theme, registry: Instance<BanRegistry>,
        | {
            let reason = registry.confirmed().and_then(|registry| {
                registry.bans.get(&ctx.air.me()).map(|ban| ban.reason.clone())
            });
            let (title, items) = match reason {
                Some(reason) => ("Messaging ban", vec![
                    Display::icon(Icons::Block),
                    Display::confirmation_message("You have been banned"),
                    Display::cta("Reason", None, &reason, vec![]),
                    Display::text(&format!(
                        "You can still use {}, but you can’t send messages.",
                        moderation.config.app_name,
                    )),
                    Display::cta(
                        "Appeal", None,
                        &format!(
                            "If you think this decision is a mistake, submit an appeal for \
                             the {} moderation team to review.", moderation.config.app_name,
                        ),
                        vec![moderation.action(ctx.air.me(), ReportKind::Appeal, "Appeal ban")],
                    ),
                ]),
                None => ("Messaging", vec![
                    Display::icon(Icons::Checkmark),
                    Display::confirmation_message("You can send messages"),
                    Display::instructions("No messaging ban is active for your AirName."),
                ]),
            };
            Page::display(title, items, None, Bumper::Done, Offset::Start)
        }))
    }

    pub fn report_action(ctx: &Context, name: Name) -> Option<ActionItem> {
        let moderation = Moderation::get(ctx)?;
        (name != ctx.air.me()).then(|| moderation.action(name, ReportKind::User, "Report user"))
    }
}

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
