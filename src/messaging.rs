use std::{fmt::Debug, future::Future, pin::Pin, rc::Rc};

use prism::{Context, air::{Instance, Name}};

use crate::{Action, ActionItem, Bumper, Display, Flow, Offset, Page, PageType, Theme, Watcher};
use crate::design_system::SendEvent;
use crate::messages::{ChatRoom, Message, MessageContent};

pub type MessagingCheck = Pin<Box<dyn Future<Output = Result<(), String>>>>;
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

/// Application-owned messaging rules. CHK supplies the UI and retains drafts;
/// the application chooses its checks, reporting destination, and ban authority.
pub trait MessagingPolicy: Debug + 'static {
    fn restriction(&self, _ctx: &Context) -> Option<String> {None}
    fn restriction_page(&self, _ctx: &mut Context) -> Option<Page> {None}
    fn check(&self, _ctx: &mut Context, _theme: &Theme, _text: String, _attachments: Vec<SendEvent>) -> MessagingCheck {
        Box::pin(async {Ok(())})
    }
    fn check_received(&self, _ctx: &mut Context, _theme: &Theme, _body: &MessageContent) -> Option<MediaCheck> {None}
    fn prepare_received(&self, ctx: &mut Context, theme: &Theme, body: &MessageContent) -> Option<MediaPreparation> {
        self.check_received(ctx, theme, body)
            .map(|check| Box::pin(async move {PreparedMediaCheck::Scan(check)}) as MediaPreparation)
    }
    fn report_action(&self, _ctx: &mut Context, _name: Name) -> Option<ActionItem> {None}
    fn report_message_action(&self, ctx: &mut Context, _room: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        self.report_action(ctx, message.author)
    }
    fn appeal_action(&self, _ctx: &mut Context) -> Option<ActionItem> {None}
    fn changed(&self) -> Pin<Box<dyn Future<Output = ()>>> {Box::pin(std::future::pending())}
}

#[derive(Clone, Debug, Default)]
pub struct Messaging(Option<Rc<dyn MessagingPolicy>>);

impl Messaging {
    pub fn new(policy: Option<Rc<dyn MessagingPolicy>>) -> Self {Self(policy)}
    pub fn enabled(&self) -> bool {self.0.is_some()}
    pub fn restriction(&self, ctx: &Context) -> Option<String> {
        self.0.as_ref().and_then(|policy| policy.restriction(ctx))
    }
    pub fn check(&self, ctx: &mut Context, theme: &Theme, text: String, attachments: Vec<SendEvent>) -> MessagingCheck {
        self.0.as_ref().map(|policy| policy.check(ctx, theme, text, attachments))
            .unwrap_or_else(|| Box::pin(async {Ok(())}))
    }
    pub fn check_received(&self, ctx: &mut Context, theme: &Theme, body: &MessageContent) -> Option<MediaCheck> {
        self.0.as_ref().and_then(|policy| policy.check_received(ctx, theme, body))
    }
    pub fn prepare_received(&self, ctx: &mut Context, theme: &Theme, body: &MessageContent) -> Option<MediaPreparation> {
        self.0.as_ref().and_then(|policy| policy.prepare_received(ctx, theme, body))
    }
    pub fn report_action(&self, ctx: &mut Context, name: Name) -> Option<ActionItem> {
        self.0.as_ref().and_then(|policy| policy.report_action(ctx, name))
    }
    pub fn report_message_action(&self, ctx: &mut Context, room: Instance<ChatRoom>, message: Message) -> Option<ActionItem> {
        self.0.as_ref().and_then(|policy| policy.report_message_action(ctx, room, message))
    }
    pub fn appeal_action(&self, ctx: &mut Context) -> Option<ActionItem> {
        self.0.as_ref().and_then(|policy| policy.appeal_action(ctx))
    }
    pub fn restriction_page(&self, ctx: &mut Context) -> Page {
        if let Some(page) = self.0.as_ref().and_then(|policy| policy.restriction_page(ctx)) {
            return page;
        }
        let mut items = vec![Display::instructions(&self.restriction(ctx)
            .unwrap_or_else(|| "Messaging is unavailable.".into()))];
        if let Some(appeal) = self.appeal_action(ctx) {
            items.push(Display::actions(vec![appeal], false));
        }
        Page::Static(Box::new(PageType::display(
            "Messaging", items, None, Bumper::Done, Offset::Center,
        )))
    }

    pub fn restriction_action(&self) -> Action {
        let policy = self.clone();
        Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
            Flow::new(vec![policy.restriction_page(ctx)])
        })
    }
}

impl Watcher for Messaging {
    type Output = ();
    async fn next(&mut self) -> Option<()> {
        self.0.as_ref()?.changed().await;
        Some(())
    }
    fn get(&mut self, _: &mut Context) {}
}
