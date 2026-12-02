use air::Contract;
use crate::{
    Action, ActionItem, Bumper, Context, ContractWatch, Display, Flow, Form, FormComplete,
    FormItem, FormValidState, FormValues, Icons, Invitations, MessagingPolicy,
    ListItem, Offset, Page, PageType, Review, Selector, Theme, Timestamp, ValueItem,
};
use crate::messages::{ChatRoom, LeftGroup, Message, MessageContent, VideoClip};
use prism::air::{Air, Id, Instance, Name};
use prism::service::Service;
use std::{cell::Cell, future::Future, marker::PhantomData, pin::Pin, rc::Rc, sync::Arc};
use uuid::Uuid;

use self::contracts::{
    ModerationScope,
    BanRegistry, ReportKind, ReportSubmission, ReportedContent, ReportedMedia,
    ReportedMediaKind, ReportedMessage, UserReport,
};

pub use ::moderation::contracts;
#[cfg(feature = "media-filtering")]
pub mod filtering;

/// App-owned identity and branding; report and ban behavior is shared by CHK.
#[derive(Clone, Debug)]
pub struct ModerationConfig {
    pub app_name: String,
    pub authority: Option<Name>,
}

impl ModerationConfig {
    pub fn new(app_name: impl Into<String>, authority: Option<Name>) -> Self {
        Self {app_name: app_name.into(), authority}
    }
}

/// Opt-in reporting, appeals and signed messaging bans for an app's scope.
/// Ordinary conversations are never shared with the moderation authority.
#[derive(Clone, Debug)]
pub struct Moderation<S: ModerationScope> {
    air: Air,
    config: ModerationConfig,
    #[cfg(feature = "media-filtering")]
    filter: Option<filtering::LocalFilter>,
    scope: PhantomData<S>,
}

impl<S: ModerationScope> Moderation<S> {
    pub fn new(ctx: &mut Context, config: ModerationConfig) -> Self {
        if let Some(authority) = config.authority {ctx.air.start::<ModerationDiscovery<S>>(authority);}
        Self {
            air: ctx.air.clone(), config, scope: PhantomData,
            #[cfg(feature = "media-filtering")]
            filter: None,
        }
    }

    #[cfg(feature = "media-filtering")]
    pub fn with_filter(mut self, filter: filtering::LocalFilter) -> Self {
        self.filter = Some(filter);
        self
    }

    fn registry(&self) -> Option<Instance<BanRegistry<S>>> {
        let authority = self.config.authority?;
        self.air.instances::<BanRegistry<S>>().list().into_values().find(|instance| {
            instance.confirmed().is_some_and(|registry| registry.authority == authority)
        })
    }

    fn action(&self, subject: Name, kind: ReportKind, scope: Option<(Instance<ChatRoom>, Message)>) -> ActionItem {
        let config = self.config.clone();
        let (label, icon) = if kind == ReportKind::Appeal {
            ("Appeal ban", Icons::Info)
        } else if scope.is_some() {
            ("Report", Icons::Report)
        } else {("Report user", Icons::Report)};
        ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, theme: &Theme| {
            let Some(authority) = config.authority else {
                return Flow::new(vec![Page::Static(Box::new(PageType::display(
                    "Moderation unavailable",
                    vec![Display::instructions(&format!("{}’s moderation service is not configured in this build. Contact the {} moderation team for help.", config.app_name, config.app_name))],
                    None, Bumper::Done, Offset::Center,
                )))]);
            };
            Flow::from_form(Self::form(ctx, theme, &config, authority, subject, kind, scope.clone()))
        }), label, icon)
    }

    fn form(ctx: &mut Context, theme: &Theme, config: &ModerationConfig, authority: Name, subject: Name, kind: ReportKind,
        scope: Option<(Instance<ChatRoom>, Message)>) -> Form {
        let owner = ctx.air.me();
        let candidate = if kind == ReportKind::User {
            scope.map(|(room, message)| ReportCandidate {room, message})
        } else {None};
        let reviewed = candidate.clone();
        let reasons = ["Spam or scam", "Bullying or harassment", "Hate or threats",
            "Sexual content", "Graphic violence or gore", "Child safety", "Something else"];
        let title = if kind == ReportKind::Appeal {"Submit appeal"} else {"Submit report"};
        let app_name = config.app_name.clone();
        let review = Review::new(title, move |values: &FormValues| {
            let reason = if kind == ReportKind::Appeal {
                values.text("reason").unwrap_or_default()
            } else {
                values.selection("reason").and_then(|selected| selected.first())
                    .map(String::as_str).unwrap_or_default()
            };
            let mut display = vec![
                Display::text(&if kind == ReportKind::Appeal {
                    format!("Your AirName and appeal details will be sent to the {app_name} moderation team.")
                } else if reviewed.is_none() {
                    format!("Your AirName, the reported AirName, and your report details will be sent to the {app_name} moderation team.")
                } else {
                    format!("Your AirName, this message, and your report details will be sent to the {app_name} moderation team.")
                }),
                Display::cta("Reason", None, reason, vec![]),
            ];
            let details = values.text("details").unwrap_or_default().trim();
            if !details.is_empty() {display.push(Display::cta("Details", None, details, vec![]));}
            if let Some(candidate) = &reviewed {
                display.extend(candidate.preview());
            }
            display
        });
        let app_name = config.app_name.clone();
        let submit_theme = theme.clone();
        let submitted = Rc::new(Cell::new(false));
        let submit = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if submitted.get() {return FormComplete::None;}
            if ctx.air.me() != owner {
                return FormComplete::Error("Your AirName changed. Open a new report before submitting.".into());
            }
            let reason = if kind == ReportKind::Appeal {
                values.text("reason").unwrap_or_default().trim().to_string()
            } else {
                let Some([reason]) = values.selection("reason") else {return FormComplete::None;};
                if !reasons.contains(&reason.as_str()) {return FormComplete::None;}
                reason.clone()
            };
            let mut details = values.text("details").unwrap_or_default().trim().to_string();
            if reason.is_empty() || (kind == ReportKind::Appeal && details.is_empty()) {return FormComplete::None;}
            if reason.chars().count() > 160 || details.chars().count() > 8000 {
                return FormComplete::Error("Please provide a reason and details within the displayed limits.".into());
            }
            if kind == ReportKind::Appeal && subject != ctx.air.me() {
                return FormComplete::Error("You can only appeal a restriction on your own AirName.".into());
            }
            if details.is_empty() {details = "No additional details provided.".into();}
            if candidate.as_ref().is_some_and(|candidate| !candidate.available(ctx, &submit_theme, owner, subject)) {
                return FormComplete::Error("The reported message changed or is no longer available. Open a new report to try again.".into());
            }
            let bytes = if let Some(candidate) = &candidate {
                match candidate.stage(ctx) {
                    Ok(bytes) => bytes,
                    Err(error) => return FormComplete::Error(error),
                }
            } else {None};
            let mut submission = ReportSubmission {
                nonce: Id::random(), moderator: authority, subject, kind, reason, details, evidence: Vec::new(),
            };
            let app_name = app_name.clone();
            let theme = submit_theme.clone();
            let submitted = submitted.clone();
            let candidate = candidate.clone();
            FormComplete::pending(async move {
                if let Some(candidate) = &candidate {
                    let evidence = match candidate.prepare(&theme, bytes).await {
                        Ok(evidence) => evidence,
                        Err(error) => return FormComplete::Error(error),
                    };
                    submission.evidence.push(evidence);
                    if let Err(error) = submission.validate_evidence() {
                        return FormComplete::Error(error);
                    }
                }
                FormComplete::Action(Action::custom(move |ctx: &mut Context, theme: &Theme| {
                    if submitted.get() {return;}
                    if ctx.air.me() != owner || candidate.as_ref().is_some_and(|candidate| !candidate.available(ctx, theme, owner, subject)) {
                        FormComplete::Error("The reported message is no longer available, or your AirName changed. Open a new report to try again.".into()).run(ctx, theme);
                        return;
                    }
                    if let Err(error) = submission.validate_evidence() {
                        FormComplete::Error(error).run(ctx, theme);
                        return;
                    }
                    let report = ctx.air.instances::<UserReport<S>>().create(submission.clone());
                    submitted.set(true);
                    if authority != owner {report.share(authority);}
                    if kind == ReportKind::Appeal {
                        FormComplete::Return(Box::new(|_: &mut Context, _: &Theme| {})).run(ctx, theme);
                    } else {
                        FormComplete::Next(Self::status(report, kind, authority, app_name.clone())).run(ctx, theme);
                    }
                }))
            })
        });
        let inputs = if kind == ReportKind::Appeal {
            vec![
                FormItem::text("reason", Uuid::new_v4(), "Reason", "Briefly describe your appeal (up to 160 characters).", None,
                    |_: &mut Context, value: String| Self::validate_text(&value, 160)),
                FormItem::text("details", Uuid::new_v4(), "Details", "Explain your appeal (up to 8,000 characters).", None,
                    |_: &mut Context, value: String| Self::validate_text(&value, 8000)),
            ]
        } else {
            let rows = reasons.into_iter().map(|reason| {
                (ListItem::plain(reason, "", None, None, false, None), reason.to_string())
            }).collect();
            vec![
                FormItem::selection("reason", "Why are you reporting this?", Selector::new(
                    Uuid::new_v4(), "a reason", rows, 1, vec![], false, false,
                )),
                FormItem::text("details", Uuid::new_v4(), "Details (optional)", "Add anything else you’d like us to know.", None,
                    |_: &mut Context, value: String| {
                        if value.trim().is_empty() {FormValidState::Valid}
                        else {Self::validate_text(&value, 8000)}
                    }),
            ]
        };
        Form::flow(inputs, Some(review), None, submit)
    }

    fn validate_text(value: &str, maximum: usize) -> FormValidState {
        if value.trim().is_empty() {
            FormValidState::Invalid
        } else if value.chars().count() > maximum {
            FormValidState::InvalidWithData(format!("Use no more than {maximum} characters."))
        } else {FormValidState::Valid}
    }

    fn status(report: Instance<UserReport<S>>, kind: ReportKind, authority: Name, app_name: String) -> Page {
        Page::watching(ContractWatch::new(report), move |_: &mut Context, _: &Theme, report: Instance<UserReport<S>>| {
            let received = report.confirmed().is_some_and(|report| report.valid(authority) && report.received);
            let noun = if kind == ReportKind::Appeal {"Appeal"} else {"Report"};
            let title = format!("{noun} {}", if received {"received"} else {"queued"});
            let (icon, message) = if received {
                (Icons::Checkmark, format!("The {app_name} moderation team will review your submission."))
            } else {
                (Icons::Send, format!("Your submission is queued for the {app_name} moderation team."))
            };
            let mut display = vec![Display::icon(icon), Display::confirmation_message(&message)];
            if !received {
                display.push(Display::instructions("Delivery requires a connection. This page will update when your submission is received."));
            }
            display.push(Display::cta("Reference", None, &report.id().to_string(), vec![]));
            PageType::display(&title, display, None, Bumper::Done, Offset::Center)
        })
    }
}

impl<S: ModerationScope> MessagingPolicy for Moderation<S> {
    fn restriction(&self, ctx: &Context) -> Option<String> {
        self.config.authority?;
        let registry = self.registry()?;
        let registry = registry.confirmed()?;
        registry.bans.contains_key(&ctx.air.me()).then(|| "You have been banned".into())
    }

    fn restriction_page(&self, _: &mut Context) -> Option<Page> {
        let registry = self.registry()?;
        let policy = self.clone();
        Some(Page::watching(ContractWatch::new(registry), move |ctx: &mut Context, _: &Theme, registry: Instance<BanRegistry<S>>| {
            let reason = registry.confirmed().and_then(|registry| {
                registry.bans.get(&ctx.air.me()).map(|ban| ban.reason.clone())
            });
            let (title, items) = match reason {
                Some(reason) => ("Messaging ban", vec![
                    Display::icon(Icons::Block),
                    Display::confirmation_message("You have been banned"),
                    Display::cta("Reason", None, &reason, vec![]),
                    Display::text(&format!("You can still use {}, but you can’t send messages.", policy.config.app_name)),
                    Display::cta(
                        "Appeal", None,
                        &format!("If you think this decision is a mistake, submit an appeal for the {} moderation team to review.", policy.config.app_name),
                        vec![policy.action(ctx.air.me(), ReportKind::Appeal, None)],
                    ),
                ]),
                None => ("Messaging", vec![
                    Display::icon(Icons::Checkmark),
                    Display::confirmation_message("You can send messages"),
                    Display::instructions("No messaging ban is active for your AirName."),
                ]),
            };
            PageType::display(title, items, None, Bumper::Done, Offset::Start)
        }))
    }

    #[cfg(feature = "media-filtering")]
    fn check_received(&self, ctx: &mut Context, theme: &Theme, body: &MessageContent) -> Option<crate::messaging::MediaCheck> {
        self.filter.as_ref()?.check_received(ctx, theme, body)
    }

    #[cfg(feature = "media-filtering")]
    fn prepare_received(&self, ctx: &mut Context, theme: &Theme, body: &MessageContent) -> Option<crate::messaging::MediaPreparation> {
        self.filter.as_ref()?.prepare_received(ctx, theme, body)
    }

    fn report_action(&self, ctx: &mut Context, name: Name) -> Option<ActionItem> {
        (name != ctx.air.me()).then(|| self.action(name, ReportKind::User, None))
    }

    fn report_message_action(&self, ctx: &mut Context, room: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        (message.author != ctx.air.me() && !matches!(message.body, MessageContent::System(_)))
            .then(|| self.action(message.author, ReportKind::User, Some((room, message))))
    }

    fn appeal_action(&self, ctx: &mut Context) -> Option<ActionItem> {
        self.registry().and_then(|registry| {
            registry.confirmed()?.bans.contains_key(&ctx.air.me())
                .then(|| self.action(ctx.air.me(), ReportKind::Appeal, None))
        })
    }

    fn changed(&self) -> Pin<Box<dyn Future<Output = ()>>> {
        let mut instances = self.air.instances::<BanRegistry<S>>();
        let registry = self.registry();
        let configured = self.config.authority.is_some();
        Box::pin(async move {
            if !configured {std::future::pending::<()>().await;}
            if let Some(mut registry) = registry {registry.next().await;}
            else {instances.next().await;}
        })
    }
}

/// A local selection keeps its source only for validation. A report copies the
/// selected content; no room, member list, media location, or key is transmitted.
#[derive(Clone, Debug)]
struct ReportCandidate {
    room: Instance<ChatRoom>,
    message: Message,
}

impl ReportCandidate {
    fn available(&self, ctx: &Context, theme: &Theme, owner: Name, subject: Name) -> bool {
        if ctx.air.me() != owner || self.message.author != subject
            || matches!(self.message.body, MessageContent::System(_)) {
            return false;
        }
        let data = LeftGroup::view(ctx, theme, &self.room);
        if !data.visible(owner) {return false;}
        if data.is_left() {
            return data.messages(owner).any(|message| message.id == self.message.id
                && message.author == subject && message.body == self.message.body
                && message.timestamp == self.message.timestamp);
        }
        drop(data);
        // Check pending deletions/leaving as well as confirmed content so a
        // deleted item cannot be disclosed while its removal is awaiting AIR.
        let pending = self.room.pending();
        if !pending.members.contains(&owner) || !pending.messages(owner).any(|message| {
            message.id == self.message.id && message.author == subject
                && message.body == self.message.body && message.timestamp == self.message.timestamp
        }) {return false;}
        drop(pending);
        self.room.confirmed().is_some_and(|room| room.members.contains(&owner)
            && room.messages(owner).any(|message| message.id == self.message.id
                && message.author == subject && message.body == self.message.body
                && message.timestamp == self.message.timestamp))
    }

    fn kind(&self) -> &'static str {
        match &self.message.body {
            MessageContent::Text(_) => "Text message",
            MessageContent::Photo(_) => "Photo",
            MessageContent::Sticker(_) => "Sticker",
            MessageContent::Gif(_) => "GIF",
            MessageContent::Video(_) => "Video",
            MessageContent::System(_) => "System message",
        }
    }

    fn preview(&self) -> Vec<Display> {
        let timestamp = Timestamp::from_u64(self.message.timestamp);
        let mut display = vec![Display::table(self.kind(), vec![
            ValueItem::new("Date sent", &timestamp.date()),
            ValueItem::new("Time sent", &timestamp.time()),
        ], None)];
        if let MessageContent::Text(text) = &self.message.body {display.push(Display::text(text));}
        display
    }

    fn stage(&self, ctx: &mut Context) -> Result<Option<Arc<[u8]>>, String> {
        let bytes: Option<Arc<[u8]>> = match &self.message.body {
            MessageContent::Text(_) | MessageContent::Gif(_) => None,
            MessageContent::Photo(photo) => Some(photo.jpeg().into()),
            MessageContent::Sticker(sticker) => Some(sticker.bytes().into()),
            MessageContent::Video(video) => Some(VideoClip::find(ctx, video.clip)
                .ok_or_else(|| "The selected video has not finished loading. Open it in the conversation, then try reporting it again.".to_string())?),
            MessageContent::System(_) => return Err("System messages cannot be attached to a report.".into()),
        };
        if bytes.as_ref().is_some_and(|bytes| bytes.is_empty() || bytes.len() > ReportSubmission::max_evidence_bytes()) {
            return Err("This media is empty or exceeds the 8 MiB report limit. You can report the person from their profile without attaching it.".into());
        }
        Ok(bytes)
    }

    async fn prepare(&self, theme: &Theme, bytes: Option<Arc<[u8]>>) -> Result<ReportedMessage, String> {
        let content = match &self.message.body {
            MessageContent::Text(text) => ReportedContent::Text(text.clone()),
            MessageContent::Gif(gif) => {
                let bytes = theme.gif_bytes(gif).await.map_err(|_| {
                    "The reported GIF could not be downloaded. Try submitting the report again.".to_string()
                })?;
                Self::media(ReportedMediaKind::Gif, bytes)?
            }
            content => {
                let kind = match content {
                    MessageContent::Photo(_) => ReportedMediaKind::Photo,
                    MessageContent::Sticker(_) => ReportedMediaKind::Sticker,
                    MessageContent::Video(_) => ReportedMediaKind::Video,
                    _ => return Err("This message cannot be included in a report.".into()),
                };
                Self::media(kind, bytes.ok_or_else(|| "The selected media is unavailable.".to_string())?)?
            }
        };
        Ok(ReportedMessage {id: self.message.id, author: self.message.author, timestamp: self.message.timestamp, content})
    }

    fn media(kind: ReportedMediaKind, bytes: Arc<[u8]>) -> Result<ReportedContent, String> {
        if bytes.is_empty() || bytes.len() > ReportSubmission::max_evidence_bytes() {
            return Err("This media is empty or exceeds the 8 MiB report limit. You can report the person from their profile without attaching it.".into());
        }
        Ok(ReportedContent::Media(ReportedMedia {kind, bytes: bytes.to_vec()}))
    }
}

struct ModerationDiscovery<S: ModerationScope>(PhantomData<S>);
impl<S: ModerationScope> Service for ModerationDiscovery<S> {
    type Init = Name;
    type Predicate = ();

    async fn init(air: Air, authority: Name) -> Self {
        if !air.instances::<BanRegistry<S>>().list().into_values().any(|registry| {
            registry.confirmed().is_some_and(|registry| registry.authority == authority)
        }) {
            let client = Invitations::<Name>::connect().await;
            Invitations::<Name>::receive_from::<BanRegistry<S>>(air, client, authority,
                BanRegistry::<S>::mailbox(), move |location| {
                    location.contract == BanRegistry::<S>::id()
                        && location.instance == Id::hash(&((), authority))
                }).await;
        }
        Self(PhantomData)
    }
    async fn predicate(&mut self) {std::future::pending::<()>().await;}
    async fn handle(&mut self, _: ()) {}
}
