pub use ::moderation::{contracts, ModerationConfig};
use ::moderation::contracts::{BanRegistry, ReportKind, ReportSubmission, UserReport};
use air::Contract;
use prism::air::{Air, Id, Instance, Name};
use prism::service::Service;
use uuid::Uuid;

use std::{cell::{Cell, OnceCell}, rc::Rc};

use crate::{
    Action, ActionItem, App, Bumper, Context, ContractWatch, Display, Flow, Form, FormComplete,
    FormItem, FormValidState, FormValues, Icons, ListItem, Offset, Page, PageType,
    Review, Selector, State, Theme,
};

pub mod filtering;

type ModerationFactory = Rc<dyn Fn(&Context) -> Option<Moderation>>;

#[derive(Clone, Debug)]
pub struct Moderation {
    air: Air,
    config: ModerationConfig,
}

impl Moderation {
    pub fn configure<A: App>(ctx: &mut Context) {
        let moderation = OnceCell::new();
        ctx.set_resource::<ModerationFactory>(Rc::new(move |ctx| {
            moderation.get_or_init(|| A::moderation().map(|config| Moderation::new(ctx, config))).clone()
        }));
    }

    pub fn get(ctx: &Context) -> Option<Moderation> {
        ctx.resource::<ModerationFactory>().and_then(|initialize| initialize(ctx))
    }

    pub fn new(ctx: &Context, config: ModerationConfig) -> Self {
        if let Some(authority) = config.authority {
            ctx.air.start::<ModerationDiscovery>((config.id, authority));
        }
        Moderation {air: ctx.air.clone(), config}
    }

    pub fn registry(&self) -> Option<Instance<BanRegistry>> {
        let authority = self.config.authority?;
        self.air.instances::<BanRegistry>().list().into_values().find(|instance| {
            instance.confirmed().is_some_and(|registry| {
                registry.moderation == self.config.id && registry.authority == authority
            })
        })
    }

    pub fn action(&self, subject: Name, kind: ReportKind, label: &str) -> ActionItem {
        let moderation = self.clone();
        ActionItem::new(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            moderation.flow(ctx, subject, kind)
        }), label, match kind {ReportKind::Appeal => Icons::Info, ReportKind::User => Icons::Report})
    }

    pub fn flow(&self, ctx: &Context, subject: Name, kind: ReportKind) -> Flow {
        let config = &self.config;
        let Some(authority) = config.authority else {
            return Flow::from(Page::from(PageType::display(
                "Moderation unavailable", vec![Display::instructions(&format!(
                    "{}’s moderation service is not configured in this build. \
                     Contact the {} moderation team for help.", config.app_name, config.app_name,
                ))],
                None, Bumper::Done, Offset::Center,
            )));
        };
        let owner = ctx.air.me();
        let reasons = [
            "Spam or scam", "Bullying or harassment", "Hate or threats", "Sexual content",
            "Graphic violence or gore", "Child safety", "Something else",
        ];
        let inputs = if kind == ReportKind::Appeal {
            vec![
                FormItem::text("Reason", "Briefly describe your appeal (up to 160 characters).", None,
                    |_: &mut Context, value: String| Moderation::validate_text(&value, 160)),
                FormItem::text("Details", "Explain your appeal (up to 8,000 characters).", None,
                    |_: &mut Context, value: String| Moderation::validate_text(&value, 8000)),
            ]
        } else {
            vec![
                FormItem::selection("Why are you reporting this?", Selector::new(
                    Uuid::new_v4(), "a reason", reasons.into_iter().map(|reason| {
                        (ListItem::plain(reason, "", None, None, false, None), reason.to_string())
                    }).collect(), 1, vec![], false, false,
                )),
                FormItem::text("Details (optional)", "Add anything else you’d like us to know.", None,
                    |_: &mut Context, value: String| {
                        if value.trim().is_empty() {FormValidState::Valid}
                        else {Moderation::validate_text(&value, 8000)}
                    }),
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
        let review = Review::new(
            if kind == ReportKind::Appeal {"Submit appeal"} else {"Submit report"},
            move |values: &FormValues| {
                let mut display = vec![
                    Display::text(&disclosure),
                    Display::cta(
                        "Reason", None, Moderation::reason(values, kind).unwrap_or_default(), vec![],
                    ),
                ];
                if let Some(State::Text(details)) = values.get(1) && !details.trim().is_empty() {
                    display.push(Display::cta("Details", None, details.trim(), vec![]));
                }
                display
            },
        );
        let moderation = self.clone();
        let submitted = Rc::new(Cell::new(false));
        let submit = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if submitted.get() {return FormComplete::Continue;}
            if ctx.air.me() != owner {
                return FormComplete::Error(
                    "Your AirName changed. Open a new report before submitting.".into(),
                );
            }
            let Some(reason) = Moderation::reason(values, kind) else {return FormComplete::Stay;};
            if kind == ReportKind::User && !reasons.contains(&reason) {return FormComplete::Stay;}
            let Some(State::Text(details)) = values.get(1) else {return FormComplete::Stay;};
            let mut details = details.trim().to_string();
            if reason.is_empty() || (kind == ReportKind::Appeal && details.is_empty()) {
                return FormComplete::Stay;
            }
            if reason.chars().count() > 160 || details.chars().count() > 8000 {
                return FormComplete::Error(
                    "Please provide a reason and details within the displayed limits.".into(),
                );
            }
            if kind == ReportKind::Appeal && subject != ctx.air.me() {
                return FormComplete::Error(
                    "You can only appeal a restriction on your own AirName.".into(),
                );
            }
            if details.is_empty() {details = "No additional details provided.".into();}
            let report = ctx.air.instances::<UserReport>().create(ReportSubmission {
                moderation: moderation.config.id, nonce: Id::random(), moderator: authority, subject, kind,
                reason: reason.to_string(), details, evidence: Vec::new(),
            });
            submitted.set(true);
            if authority != owner {report.share(authority);}
            if kind == ReportKind::Appeal {
                FormComplete::Reset(Box::new(|_: &mut Context, _: &Theme| {}))
            } else {
                FormComplete::Replace(moderation.status(report))
            }
        });
        Flow::from_form(Form::Flow {
            inputs, review: Some(review), success: None, on_submit: submit,
        })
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
            PageType::display(&title, display, None, Bumper::Done, Offset::Center)
        })
    }

    pub fn restriction(ctx: &Context) -> Option<String> {
        Moderation::get(ctx)?.registry()?.confirmed()?.bans.contains_key(&ctx.air.me())
            .then(|| "You have been banned".into())
    }

    pub fn restriction_page(&self) -> Option<Page> {
        let moderation = self.clone();
        Some(Page::watching(ContractWatch::new(self.registry()?), move |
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
            PageType::display(title, items, None, Bumper::Done, Offset::Start)
        }))
    }

    pub fn report_action(ctx: &Context, name: Name) -> Option<ActionItem> {
        let moderation = Moderation::get(ctx)?;
        (name != ctx.air.me()).then(|| moderation.action(name, ReportKind::User, "Report user"))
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
            crate::ContractDelivery::receive_from::<BanRegistry>(
                air, crate::ContractDelivery::connect().await, authority,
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
