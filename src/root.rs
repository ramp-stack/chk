use prism::air::Instance;
use ptsd::navigation::AppPage;

use crate::design_system::AvatarValue;
use crate::messages::{ChatRoom, MessageRequest, RoomReadState};
use crate::profiles::{self, Profile};
use crate::{
    Accounts, Action, ActionItem, ContactInvitations, Context, ContractWatch, Display, Flow,
    Form, Icons, Invitations, ListWatch, Page, PageType, ProfileVisibility, SearchSource,
    Theme, Value,
};

pub enum RootIcon {Icon(Icons), Avatar(AvatarValue)}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileMode {Single, Multiple}

pub struct RootInfo {
    pub icon: RootIcon,
    pub label: String,
    pub page: Box<dyn AppPage>,
    pub badge: Value<bool>,
}

impl RootInfo {
    pub fn messages(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>) -> Self {
        let page = Root::messages(ctx, &ContactInvitations::new(invitations.clone()));
        let badge = RoomReadState::badge(&ctx.air, &ctx.hardware);
        RootInfo {
            icon: RootIcon::Icon(Icons::Messages), label: "Messages".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn contacts(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>) -> Self {
        let page = Root::contacts(&ContactInvitations::new(invitations.clone()));
        RootInfo {
            icon: RootIcon::Icon(Icons::Group), label: "Contacts".into(),
            page: page.0.build_root(ctx, theme), badge: false.into(),
        }
    }

    pub fn profile(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, mode: ProfileMode) -> Self {
        let avatar = if Accounts::get(ctx).is_some_and(|a| a.visibility() == ProfileVisibility::Public) {
            AvatarValue::watch(
                profiles::PublicProfile::me(ctx).coalesced(),
                async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        } else {
            AvatarValue::watch(
                Profile::me(ctx).coalesced(), async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        };
        let page = Root::profile(ctx, &ContactInvitations::new(invitations.clone()), mode);
        let badge = Accounts::get(ctx).filter(|_| mode == ProfileMode::Multiple)
            .map(|accounts| accounts.badge(ctx)).unwrap_or(false.into());
        RootInfo {
            icon: RootIcon::Avatar(avatar), label: "Profile".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn icon(ctx: &mut Context, theme: &Theme, icon: Icons, label: &str, page: Root, badge: impl Into<Value<bool>>) -> RootInfo {
        RootInfo {
            icon: RootIcon::Icon(icon), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }

    pub fn avatar(
        ctx: &mut Context, theme: &Theme, avatar: impl Into<AvatarValue>, label: &str,
        page: Root, badge: impl Into<Value<bool>>,
    ) -> RootInfo {
        RootInfo {
            icon: RootIcon::Avatar(avatar.into()), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }
}

pub struct Root(pub Page);
impl Root {
    pub fn new(
        title: &str, items: Vec<Display>, header: Option<(Icons, Action)>,
        bumper_a: Option<(String, Action)>, bumper_b: Option<(String, Action)>,
    ) -> Self {
        Root(Page::Static(Box::new(PageType::root(
            title, vec![], items, header, bumper_a, bumper_b,
        ))))
    }

    pub fn custom(page: Page) -> Self { Root(page) }

    pub fn contacts(invitations: &ContactInvitations) -> Root {
        let invitations = invitations.clone();
        Root(Page::watching((ListWatch::<Profile>::default(), ListWatch::<profiles::PublicProfile>::default()),
            move |ctx: &mut Context, _theme: &Theme, (profiles, _): (Vec<Instance<Profile>>, _)| {
                let items = SearchSource::contact_items(&invitations, ctx, profiles);
                let search = Action::flow(Flow::new(vec![SearchSource::Contacts(ListWatch::<Profile>::default()).page(&invitations)]));
                let invitations = invitations.clone();
                let new_contact = Action::deferred_flow(move |_ctx: &mut Context, _: &Theme| {
                    Flow::from_form(Form::new_contact(&invitations))
                });
                PageType::root("Contacts", vec![], vec![Display::list(
                    None, items, Some("No contacts yet.\nGet started by adding a friend."),
                )], Some((Icons::Search, search)), Some(("New Contact".into(), new_contact)), None)
            }))
    }

    pub fn profile(ctx: &mut Context, invitations: &ContactInvitations, mode: ProfileMode) -> Root {
        let public = Accounts::get(ctx).is_some_and(|a| a.visibility() == ProfileVisibility::Public);
        let accounts = Accounts::get(ctx).filter(|_| mode == ProfileMode::Multiple);
        let name = ctx.air.me();
        let mut actions = vec![
            ActionItem::new_with_active(Action::copy(&name.to_string()), "Copy", "Copied", Icons::Copy),
            ActionItem::new(Action::flow(Flow::new(vec![Page::Static(Box::new(
                PageType::qr_page(invitations, name),
            ))])), "Display QR Code", Icons::QrCode),
            ActionItem::new(Action::share_contact(invitations, name), "Share", Icons::Send),
        ];
        if let Some(accounts) = &accounts {
            actions.push(ActionItem::new(accounts.link_action(), "Link to device", Icons::Link));
        }
        let display = vec![Display::cta("AirName", None, &name.to_string(), actions)];
        let account_action = accounts.as_ref().map(|accounts| {
            let accounts = accounts.clone();
            (Icons::Accounts, Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                Flow::new(vec![accounts.picker(ctx)])
            }))
        });
        let header_badge = accounts.map(|accounts| accounts.badge(ctx)).unwrap_or(false.into());
        let page = if public {
            Page::watching(ContractWatch::new(profiles::PublicProfile::me(ctx)),
                move |_: &mut Context, _: &Theme, profile| {
                    profiles::PublicProfile::editing(
                        profile, display.clone(), None, None, account_action.clone(), header_badge.clone(),
                    )
                })
        } else {
            Page::watching(ContractWatch::new(Profile::me(ctx)),
                move |ctx: &mut Context, _: &Theme, profile| {
                    Profile::editing(
                        true, profile, ctx.window.is_mobile, Some(display.clone()),
                        account_action.clone(), header_badge.clone(),
                    )
                })
        };
        Root(page)
    }

    pub fn messages(ctx: &mut Context, invitations: &ContactInvitations) -> Root {
        ChatRoom::start_notifications(ctx);
        let invitations = invitations.clone();
        Root(Page::watching_with_messaging((
            ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
            ListWatch::<RoomReadState>::default(),
            (ListWatch::<MessageRequest>::default(), ListWatch::<profiles::PublicProfile>::default()),
        ),
            move |ctx: &mut Context, theme: &Theme, (rooms, profiles, reads, _): (Vec<Instance<ChatRoom>>, _, _, _)| {
                let items = SearchSource::message_items(&invitations, ctx, theme, rooms, profiles, reads);
                let search = Action::flow(Flow::new(vec![SearchSource::Messages((
                    ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
                    ListWatch::<RoomReadState>::default(), ListWatch::<MessageRequest>::default(),
                )).page(&invitations)]));
                let invitations = invitations.clone();
                let new_message = Action::deferred_flow(move |ctx: &mut Context, theme: &Theme| {
                    if crate::Messaging::get(ctx).restriction(ctx).is_some() {
                        Flow::new(vec![crate::Messaging::get(ctx).restriction_page(ctx)])
                    } else {Flow::from_form(Form::new_message(&invitations, ctx, theme))}
                });
                let mut display = Vec::new();
                if let Some(restriction) = crate::Messaging::get(ctx).restriction(ctx) {
                    display.push(Display::alert_with_action(
                        &restriction, "View details", crate::Messaging::get(ctx).restriction_action(),
                    ));
                }
                display.push(Display::list(
                    None, items, Some("No messages yet.\nGet started by messaging a friend."),
                ));
                PageType::root("Messages", vec![], display,
                    Some((Icons::Search, search)), Some(("New Message".into(), new_message)), None)
            }))
    }
}
