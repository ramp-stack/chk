use ::moderation::contracts::{
    BanRegistry, ReportKind, ReportSubmission, UserReport,
};
use air::Contract;
use prism::air::{Air, Id, Instance, Name};
use prism::service::Service;
use uuid::Uuid;

use std::{cell::Cell, future::Future, pin::Pin, rc::Rc};

use crate::{
    Action, ActionItem, Bumper, Context, ContractWatch, Display, Flow, Form, FormComplete,
    FormItem, FormValidState, FormValues, Icons, MessagingPolicy,
    ListItem, Offset, Page, PageType, Review, Selector, Theme,
};
use crate::messages::{ChatRoom, Message, MessageContent};

pub use ::moderation::contracts;
pub use ::moderation::ModerationConfig;
#[cfg(feature = "media-filtering")]
pub mod filtering;

/// Opt-in reporting, appeals and signed messaging bans for an app's scope.
/// Reports contain the reporter's explanation, never message content or media.
#[derive(Clone, Debug)]
pub struct Moderation {
    air: Air,
    config: ModerationConfig,
    #[cfg(feature = "media-filtering")]
    filter: Option<filtering::LocalFilter>,
}

impl Moderation {
    pub fn new(
        ctx: &mut Context, config: ModerationConfig,
        #[cfg(feature = "media-filtering")] filter: Option<filtering::LocalFilter>,
    ) -> Self {
        if let Some(authority) = config.authority {ctx.air.start::<ModerationDiscovery>((config.id, authority));}
        Moderation {
            air: ctx.air.clone(), config,
            #[cfg(feature = "media-filtering")]
            filter,
        }
    }

    pub fn registry(&self) -> Option<Instance<BanRegistry>> {
        let authority = self.config.authority?;
        self.air.instances::<BanRegistry>().list().into_values().find(|instance| {
            instance.confirmed().is_some_and(|registry| {
                registry.moderation == self.config.id && registry.authority == authority
            })
        })
    }

    pub fn action(&self, subject: Name, kind: ReportKind, message: bool) -> ActionItem {
        let config = self.config.clone();
        let (label, icon) = if kind == ReportKind::Appeal {
            ("Appeal ban", Icons::Info)
        } else if message {
            ("Report", Icons::Report)
        } else {("Report user", Icons::Report)};
        ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            let Some(authority) = config.authority else {
                return Flow::new(vec![Page::Static(Box::new(PageType::display(
                    "Moderation unavailable",
                    vec![Display::instructions(&format!("{}’s moderation service is not configured in this build. Contact the {} moderation team for help.", config.app_name, config.app_name))],
                    None, Bumper::Done, Offset::Center,
                )))]);
            };
            Flow::from_form(Moderation::form(ctx, &config, authority, subject, kind))
        }), label, icon)
    }

    pub fn form(ctx: &mut Context, config: &ModerationConfig, authority: Name, subject: Name, kind: ReportKind) -> Form {
        let owner = ctx.air.me();
        let moderation = config.id;
        let reasons = ["Spam or scam", "Bullying or harassment", "Hate or threats",
            "Sexual content", "Graphic violence or gore", "Child safety", "Something else"];
        let title = if kind == ReportKind::Appeal {"Submit appeal"} else {"Submit report"};
        let (reason, details) = if kind == ReportKind::Appeal {
            (
                FormItem::text("Reason", "Briefly describe your appeal (up to 160 characters).", None,
                    |_: &mut Context, value: String| Moderation::validate_text(&value, 160)),
                FormItem::text("Details", "Explain your appeal (up to 8,000 characters).", None,
                    |_: &mut Context, value: String| Moderation::validate_text(&value, 8000)),
            )
        } else {
            let rows = reasons.into_iter().map(|reason| {
                (ListItem::plain(reason, "", None, None, false, None), reason.to_string())
            }).collect();
            (
                FormItem::selection("Why are you reporting this?", Selector::new(
                    Uuid::new_v4(), "a reason", rows, 1, vec![], false, false,
                )),
                FormItem::text("Details (optional)", "Add anything else you’d like us to know.", None,
                    |_: &mut Context, value: String| {
                        if value.trim().is_empty() {FormValidState::Valid}
                        else {Moderation::validate_text(&value, 8000)}
                    }),
            )
        };
        let inputs = vec![reason.clone(), details.clone()];
        let (review_reason, review_details) = (reason.clone(), details.clone());
        let app_name = config.app_name.clone();
        let review = Review::new(title, move |values: &FormValues| {
            let reason = if kind == ReportKind::Appeal {
                values.text(&review_reason).unwrap_or_default()
            } else {
                values.selection(&review_reason).and_then(|selected| selected.first())
                    .map(String::as_str).unwrap_or_default()
            };
            let mut display = vec![
                Display::text(&if kind == ReportKind::Appeal {
                    format!("Your AirName and appeal details will be sent to the {app_name} moderation team.")
                } else {
                    format!("Your AirName, the reported AirName, and your report details will be sent to the {app_name} moderation team.")
                }),
                Display::cta("Reason", None, reason, vec![]),
            ];
            let details = values.text(&review_details).unwrap_or_default().trim();
            if !details.is_empty() {display.push(Display::cta("Details", None, details, vec![]));}
            display
        });
        let app_name = config.app_name.clone();
        let submitted = Rc::new(Cell::new(false));
        let submit = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if submitted.get() {return FormComplete::Continue;}
            if ctx.air.me() != owner {
                return FormComplete::Error("Your AirName changed. Open a new report before submitting.".into());
            }
            let reason = if kind == ReportKind::Appeal {
                values.text(&reason).unwrap_or_default().trim().to_string()
            } else {
                let Some([reason]) = values.selection(&reason) else {return FormComplete::Stay;};
                if !reasons.contains(&reason.as_str()) {return FormComplete::Stay;}
                reason.clone()
            };
            let mut details = values.text(&details).unwrap_or_default().trim().to_string();
            if reason.is_empty() || (kind == ReportKind::Appeal && details.is_empty()) {return FormComplete::Stay;}
            if reason.chars().count() > 160 || details.chars().count() > 8000 {
                return FormComplete::Error("Please provide a reason and details within the displayed limits.".into());
            }
            if kind == ReportKind::Appeal && subject != ctx.air.me() {
                return FormComplete::Error("You can only appeal a restriction on your own AirName.".into());
            }
            if details.is_empty() {details = "No additional details provided.".into();}
            let submission = ReportSubmission {
                moderation, nonce: Id::random(), moderator: authority, subject, kind,
                reason, details, evidence: Vec::new(),
            };
            let report = ctx.air.instances::<UserReport>().create(submission);
            submitted.set(true);
            if authority != owner {report.share(authority);}
            if kind == ReportKind::Appeal {
                FormComplete::Reset(Box::new(|_: &mut Context, _: &Theme| {}))
            } else {
                FormComplete::Replace(Moderation::status(report, moderation, kind, authority, app_name.clone()))
            }
        });
        Form::flow(inputs, Some(review), None, submit)
    }

    pub fn validate_text(value: &str, maximum: usize) -> FormValidState {
        if value.trim().is_empty() {
            FormValidState::Invalid
        } else if value.chars().count() > maximum {
            FormValidState::InvalidWithData(format!("Use no more than {maximum} characters."))
        } else {FormValidState::Valid}
    }

    pub fn status(report: Instance<UserReport>, moderation: Id, kind: ReportKind, authority: Name, app_name: String) -> Page {
        Page::watching(ContractWatch::new(report), move |_: &mut Context, _: &Theme, report: Instance<UserReport>| {
            let received = report.confirmed()
                .is_some_and(|report| report.valid(moderation, authority) && report.received);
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

impl MessagingPolicy for Moderation {
    fn restriction(&self, ctx: &Context) -> Option<String> {
        self.config.authority?;
        let registry = self.registry()?;
        let registry = registry.confirmed()?;
        registry.bans.contains_key(&ctx.air.me()).then(|| "You have been banned".into())
    }

    fn restriction_page(&self, _: &mut Context) -> Option<Page> {
        let registry = self.registry()?;
        let policy = self.clone();
        Some(Page::watching(ContractWatch::new(registry), move |ctx: &mut Context, _: &Theme, registry: Instance<BanRegistry>| {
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
                        vec![policy.action(ctx.air.me(), ReportKind::Appeal, false)],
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
    fn check_received(&self, ctx: &mut Context, body: &MessageContent) -> Option<crate::messaging::MediaCheck> {
        self.filter.as_ref()?.check_received(ctx, body)
    }

    #[cfg(feature = "media-filtering")]
    fn prepare_received(&self, ctx: &mut Context, body: &MessageContent) -> Option<crate::messaging::MediaPreparation> {
        self.filter.as_ref()?.prepare_received(ctx, body)
    }

    fn report_action(&self, ctx: &mut Context, name: Name) -> Option<ActionItem> {
        (name != ctx.air.me()).then(|| self.action(name, ReportKind::User, false))
    }

    fn report_message_action(&self, ctx: &mut Context, _: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        (message.author != ctx.air.me() && !matches!(message.body, MessageContent::System(_)))
            .then(|| self.action(message.author, ReportKind::User, true))
    }

    fn appeal_action(&self, ctx: &mut Context) -> Option<ActionItem> {
        self.registry().and_then(|registry| {
            registry.confirmed()?.bans.contains_key(&ctx.air.me())
                .then(|| self.action(ctx.air.me(), ReportKind::Appeal, false))
        })
    }

    fn changed(&self) -> Pin<Box<dyn Future<Output = ()>>> {
        let mut instances = self.air.instances::<BanRegistry>();
        let registry = self.registry();
        let configured = self.config.authority.is_some();
        Box::pin(async move {
            if !configured {std::future::pending::<()>().await;}
            if let Some(mut registry) = registry {registry.next().await;}
            else {instances.next().await;}
        })
    }
}

struct ModerationDiscovery;
impl Service for ModerationDiscovery {
    type Init = (Id, Name);
    type Predicate = ();

    async fn init(air: Air, (moderation, authority): (Id, Name)) -> Self {
        if !air.instances::<BanRegistry>().list().into_values().any(|registry| {
            registry.confirmed().is_some_and(|registry| {
                registry.moderation == moderation && registry.authority == authority
            })
        }) {
            let client = crate::ContractDelivery::connect().await;
            crate::ContractDelivery::receive_from::<BanRegistry>(air, client, authority,
                BanRegistry::mailbox(moderation), move |location| {
                    location.contract == BanRegistry::id()
                        && location.instance == Id::hash(&(moderation, authority))
                }).await;
        }
        ModerationDiscovery
    }
    async fn predicate(&mut self) {std::future::pending::<()>().await;}
    async fn handle(&mut self, _: ()) {}
}
