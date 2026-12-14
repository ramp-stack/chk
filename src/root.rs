use prism::air::{Air, Instance};
use prism::hardware::Hardware;
use ptsd::navigation::AppPage;

use std::collections::BTreeMap;

use crate::design_system::{AvatarValue, HeaderIcon};
use crate::messages::{ChatRoom, RoomReadState};
use crate::profile::{self, Profile};
use crate::{
    Accounts, Action, ActionItem, ContactInvitations, Context, ContractWatch, Display, Flow,
    Form, Icons, Invitations, ListWatch, Page, ProfileFeature, ProfileVisibility,
    Theme, Watch, Watcher,
};

pub enum RootIcon {Icon(Icons), Avatar(AvatarValue)}

#[derive(Clone, Copy, Debug)]
pub enum ProfileMode {
    Single,
    Multiple,
}

pub struct RootInfo {
    pub icon: RootIcon,
    pub label: String,
    pub page: Box<dyn AppPage>,
    pub badge: Watch<bool>,
}

impl RootInfo {
    pub fn messages(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, features: Vec<ProfileFeature>) -> Self {
        let page = Root::messages(ctx, &ContactInvitations::new(invitations.clone()), features);
        let badge = Root::message_badge(&ctx.air, &ctx.hardware);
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

    pub fn profile(ctx: &mut Context, theme: &Theme, invitations: &Invitations<prism::air::Name>, mode: ProfileMode, badge: fn(&Air, &Hardware) -> Watch<bool>) -> Self {
        let accounts = Accounts::get(ctx);
        let avatar = if accounts.as_ref().is_some_and(|a| a.visibility() == ProfileVisibility::Public) {
            AvatarValue::watch(
                profile::PublicProfile::me(&ctx.air).coalesced(),
                async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        } else {
            AvatarValue::watch(
                Profile::me(ctx).coalesced(), async |profile| {profile.next_snapshot().await;},
                |profile| profile.pending().avatar.clone(),
            )
        };
        let page = Root::profile(ctx, &ContactInvitations::new(invitations.clone()), mode, badge);
        let badge = match (accounts, mode) {
            (Some(accounts), ProfileMode::Multiple) => accounts.badge(ctx, badge),
            _ => false.into(),
        };
        RootInfo {
            icon: RootIcon::Avatar(avatar), label: "Profile".into(),
            page: page.0.build_root(ctx, theme), badge,
        }
    }

    pub fn icon(ctx: &mut Context, theme: &Theme, icon: Icons, label: &str, page: Root, badge: impl Into<Watch<bool>>) -> RootInfo {
        RootInfo {
            icon: RootIcon::Icon(icon), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }

    pub fn avatar(
        ctx: &mut Context, theme: &Theme, avatar: impl Into<AvatarValue>, label: &str,
        page: Root, badge: impl Into<Watch<bool>>,
    ) -> RootInfo {
        RootInfo {
            icon: RootIcon::Avatar(avatar.into()), label: label.into(),
            page: page.0.build_root(ctx, theme), badge: badge.into(),
        }
    }
}

pub struct Root(pub Page);
impl Root {
    pub fn message_badge(air: &Air, _: &Hardware) -> Watch<bool> {
        let me = air.me();
        let air = air.clone();
        Watch::new(
            (ListWatch::new(air.instances::<ChatRoom>()),
             ListWatch::new(air.instances::<RoomReadState>())),
            async |watchers| {watchers.next().await;},
            move |(rooms, reads)| {
                let reads = reads.snapshot().into_iter().filter_map(|instance| {
                    let read = instance.pending();
                    (read.owner == me).then(|| (read.room, read.clone()))
                }).collect::<BTreeMap<_, _>>();
                rooms.snapshot().iter().any(|instance| {
                    let room = instance.pending();
                    if !room.members.contains(&me) {return false;}
                    match room.acceptance(me) {
                        Some(false) => false,
                        None => true,
                        Some(true) => {
                            RoomReadState::unread(&room, me, reads.get(&instance.id())).next().is_some()
                        }
                    }
                })
            },
        )
    }

    pub fn new(
        title: &str, items: Vec<Display>, header: Option<HeaderIcon>,
        bumper_a: Option<(String, Action)>, bumper_b: Option<(String, Action)>,
    ) -> Self {
        Root(Page::root(
            title, vec![], items, header, bumper_a, bumper_b,
        ))
    }

    pub fn custom(page: Page) -> Self { Root(page) }

    pub fn contacts(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Root {
        let invitations = invitations.clone();
        Root(Page::watching((ListWatch::<Profile>::default(), ListWatch::<profile::PublicProfile>::default()),
            move |ctx: &mut Context, _theme: &Theme, (profiles, _): (Vec<Instance<Profile>>, _)| {
                let items = Profile::list_items(&invitations, ctx, profiles, features.clone(), "");
                let search = Action::flow(Flow::from(
                    Profile::search(&invitations, features.clone()),
                ));
                let invitations = invitations.clone();
                let features = features.clone();
                let new_contact = Action::deferred_flow(move |_ctx: &mut Context, _: &Theme| {
                    Flow::from_form(Form::new_contact(&invitations, features.clone()))
                });
                Page::root("Contacts", vec![], vec![Display::list(
                    None, items, Some("No contacts yet.\nGet started by adding a friend."),
                )], Some(HeaderIcon {icon: Icons::Search, action: search, badge: false.into()}),
                Some(("New Contact".into(), new_contact)), None)
            }))
    }

    pub fn profile(ctx: &mut Context, invitations: &ContactInvitations, mode: ProfileMode, badge: fn(&Air, &Hardware) -> Watch<bool>) -> Root {
        let accounts = Accounts::get(ctx);
        let public = accounts.as_ref().is_some_and(|a| a.visibility() == ProfileVisibility::Public);
        let accounts = match mode {
            ProfileMode::Single => None,
            ProfileMode::Multiple => accounts,
        };
        let name = ctx.air.me();
        let mut actions = vec![
            ActionItem::new(Action::share_contact(invitations, name), "Share", Icons::Send),
        ];
        if let Some(accounts) = &accounts {
            actions.push(ActionItem::new(accounts.link_action(), "Link to device", Icons::Link));
        }
        let display = vec![Display::airname(
            name, Page::qr_page(invitations, name), actions,
        )];
        let account_icon = accounts.as_ref().map(|accounts| HeaderIcon {
            icon: Icons::Accounts, action: accounts.picker_action(badge),
            badge: accounts.badge(ctx, badge),
        });
        let page = if public {
            Page::watching(ContractWatch::new(profile::PublicProfile::me(&ctx.air)),
                move |_: &mut Context, _: &Theme, profile| {
                    profile::PublicProfile::editing(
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
        ctx.air.instances::<ChatRoom>().notify_new(true);
        let invitations = invitations.clone();
        Root(Page::watching((crate::Moderation::get(ctx)
            .map(|_| ListWatch::<crate::moderation::contracts::BanRegistry>::default()), (
            ListWatch::<ChatRoom>::default(), ListWatch::<Profile>::default(),
            ListWatch::<RoomReadState>::default(),
            ListWatch::<profile::PublicProfile>::default(),
        )),
            move |ctx: &mut Context, _: &Theme, (_, (rooms, profiles, reads, _)): (_, (Vec<Instance<ChatRoom>>, _, _, _))| {
                let items = ChatRoom::list_items(
                    &invitations, ctx, rooms, profiles, reads, features.clone(), "",
                );
                let search = Action::flow(Flow::from(ChatRoom::search(&invitations, features.clone())));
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
                Page::root("Messages", vec![], display,
                    Some(HeaderIcon {icon: Icons::Search, action: search, badge: false.into()}),
                    Some(("New Message".into(), new_message)), None)
            }))
    }
}
