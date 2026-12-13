use prism::air::{Air, Instance};
use prism::hardware::Hardware;
use ptsd::navigation::AppPage;

use crate::design_system::{AvatarValue, HeaderIcon};
use crate::messages::{ChatRoom, MessageRequest, RoomReadState};
use crate::profiles::{self, Profile};
use crate::{
    Accounts, Action, ActionItem, ContactInvitations, Context, ContractWatch, Display, Flow,
    Form, Icons, Invitations, ListWatch, Page, PageType, ProfileFeature, ProfileVisibility, SearchSource,
    Theme, Value,
};

pub enum RootIcon {Icon(Icons), Avatar(AvatarValue)}

#[derive(Clone, Copy, Debug)]
pub enum ProfileMode {
    Single,
    Multiple {badge: fn(&Air, &Hardware) -> Value<bool>},
}

pub struct RootInfo {
    pub icon: RootIcon,
    pub label: String,
    pub page: Box<dyn AppPage>,
    pub badge: Value<bool>,
}

impl RootInfo {
    pub fn messages(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, features: Vec<ProfileFeature>) -> Self {
        let page = Root::messages(ctx, &ContactInvitations::new(invitations.clone()), features);
        let badge = RoomReadState::badge(&ctx.air, &ctx.hardware);
        RootInfo {
            icon: RootIcon::Icon(Icons::Messages), label: "Messages".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn contacts(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, features: Vec<ProfileFeature>) -> Self {
        let page = Root::contacts(&ContactInvitations::new(invitations.clone()), features);
        RootInfo {
            icon: RootIcon::Icon(Icons::Group), label: "Contacts".into(),
            page: page.0.build_root(ctx, theme), badge: false.into(),
        }
    }

    pub fn profile(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, mode: ProfileMode) -> Self {
        let accounts = Accounts::get(ctx);
        let avatar = if accounts.as_ref().is_some_and(|a| a.visibility() == ProfileVisibility::Public) {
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
        let badge = match (accounts, mode) {
            (Some(accounts), ProfileMode::Multiple {badge}) => accounts.badge(ctx, badge),
            _ => false.into(),
        };
        let page = Root::profile(ctx, &ContactInvitations::new(invitations.clone()), mode);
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
        title: &str, items: Vec<Display>, header: Option<HeaderIcon>,
        bumper_a: Option<(String, Action)>, bumper_b: Option<(String, Action)>,
    ) -> Self {
        Root(Page::Static(Box::new(PageType::root(
            title, vec![], items, header, bumper_a, bumper_b,
        ))))
    }

    pub fn custom(page: Page) -> Self { Root(page) }

    pub fn contacts(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Root {
        let invitations = invitations.clone();
        Root(Page::watching((ListWatch::<Profile>::default(), ListWatch::<profiles::PublicProfile>::default()),
            move |ctx: &mut Context, _theme: &Theme, (profiles, _): (Vec<Instance<Profile>>, _)| {
                let items = SearchSource::contact_items(&invitations, ctx, profiles, features.clone());
                let search = Action::flow(Flow::from(
                    SearchSource::Contacts(ListWatch::<Profile>::default())
                        .page(&invitations, features.clone()),
                ));
                let invitations = invitations.clone();
                let features = features.clone();
                let new_contact = Action::deferred_flow(move |_ctx: &mut Context, _: &Theme| {
                    Flow::from_form(Form::new_contact(&invitations, features.clone()))
                });
                PageType::root("Contacts", vec![], vec![Display::list(
                    None, items, Some("No contacts yet.\nGet started by adding a friend."),
                )], Some(HeaderIcon {icon: Icons::Search, action: search, badge: false.into()}),
                Some(("New Contact".into(), new_contact)), None)
            }))
    }

    pub fn profile(ctx: &mut Context, invitations: &ContactInvitations, mode: ProfileMode) -> Root {
        let accounts = Accounts::get(ctx);
        let public = accounts.as_ref().is_some_and(|a| a.visibility() == ProfileVisibility::Public);
        let accounts = match mode {
            ProfileMode::Single => None,
            ProfileMode::Multiple {badge} => accounts.map(|accounts| (accounts, badge)),
        };
        let name = ctx.air.me();
        let mut actions = vec![
            ActionItem::new(Action::share_contact(invitations, name), "Share", Icons::Send),
        ];
        if let Some((accounts, _)) = &accounts {
            actions.push(ActionItem::new(accounts.link_action(), "Link to device", Icons::Link));
        }
        let display = vec![Display::airname(
            name, Page::from(PageType::qr_page(invitations, name)), actions,
        )];
        let account_icon = accounts.as_ref().map(|(accounts, badge)| HeaderIcon {
            icon: Icons::Accounts, action: accounts.picker_action(*badge),
            badge: accounts.badge(ctx, *badge),
        });
        let page = if public {
            Page::watching(ContractWatch::new(profiles::PublicProfile::me(ctx)),
                move |_: &mut Context, _: &Theme, profile| {
                    profiles::PublicProfile::editing(
                        profile, display.clone(), None, None, account_icon.clone(),
                    )
                })
        } else {
            Page::watching(ContractWatch::new(Profile::me(ctx)),
                move |ctx: &mut Context, _: &Theme, profile| {
                    Profile::editing(
                        true, profile, ctx.window.is_mobile, Some(display.clone()),
                        account_icon.clone(),
                    )
                })
        };
        Root(page)
    }

    pub fn messages(ctx: &mut Context, invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Root {
        crate::messages::MessageNotifications::start(ctx);
        let invitations = invitations.clone();
        Root(Page::watching((crate::Moderation::get(ctx)
            .map(|_| ListWatch::<crate::moderation::contracts::BanRegistry>::default()), (
            ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
            ListWatch::<RoomReadState>::default(),
            (ListWatch::<MessageRequest>::default(), ListWatch::<profiles::PublicProfile>::default()),
        )),
            move |ctx: &mut Context, _: &Theme, (_, (rooms, profiles, reads, _)): (_, (Vec<Instance<ChatRoom>>, _, _, _))| {
                let items = SearchSource::message_items(
                    &invitations, ctx, rooms, profiles, reads, features.clone(),
                );
                let search = Action::flow(Flow::new(vec![SearchSource::Messages((
                    ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
                    ListWatch::<RoomReadState>::default(), ListWatch::<MessageRequest>::default(),
                )).page(&invitations, features.clone())]));
                let invitations = invitations.clone();
                let features = features.clone();
                let new_message = Action::deferred_flow(move |ctx: &mut Context, theme: &Theme| {
                    if crate::Moderation::restriction(ctx).is_some() {
                        Flow::new(vec![Page::messaging_restriction(ctx)])
                    } else {
                        Flow::from_form(Form::new_message(&invitations, ctx, theme, features.clone()))
                    }
                });
                let mut display = Vec::new();
                if let Some(restriction) = crate::Moderation::restriction(ctx) {
                    display.push(Display::alert_with_action(
                        &restriction, "View details", Action::messaging_restriction(),
                    ));
                }
                display.push(Display::list(
                    None, items, Some("No messages yet.\nGet started by messaging a friend."),
                ));
                PageType::root("Messages", vec![], display,
                    Some(HeaderIcon {icon: Icons::Search, action: search, badge: false.into()}),
                    Some(("New Message".into(), new_message)), None)
            }))
    }
}
