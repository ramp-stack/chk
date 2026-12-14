use prism::{Context, air::{Instance, Name}};
use ptsd::layout::Offset;
use uuid::Uuid;

use crate::blocking::Block;
use std::collections::HashSet;

use crate::closure::{FormSubmit, ValidityFn};
use crate::design_system::{AvatarIconStyle, Header, HeaderIcon, Icons, ProfileView, Theme};
use crate::form::{FormItem, FormValues, State};
use crate::items::{Action, ActionItem, Display, Input, InputValidation, Item, ListItem};
use crate::messages::{ChatRoom, ChatRoomAction, RoomView};
use crate::air::profile::{Profile, ProfileAction, PublicProfile};
use crate::{Bumper, ContactInvitations, Flow, FormComplete, FormValidState,
    ListWatch, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFeature {Message, Mute, Block, Report}

impl Profile {
    pub fn submit_selection(
        selector_id: Uuid, invitations: &ContactInvitations, theme: &Theme,
        excluded: Vec<Name>, input_id: Uuid,
    ) -> Box<dyn FormSubmit> {
        let invitations = invitations.clone();
        let theme = theme.clone();
        Box::new(move |ctx: &mut Context, values: &FormValues| {
            let Some(State::Text(value)) = values.get(0) else {return FormComplete::Stay;};
            let name = match invitations.validate_contact(ctx, value, &excluded, true) {
                Ok(name) => name,
                Err(_) => {
                    ctx.emit(crate::design_system::TextInputEvent::Changed {
                        id: input_id, value: value.to_string(),
                    });
                    return FormComplete::Action(Action::None);
                }
            };
            let profile = Profile::from_name(ctx, name);
            let Some(row) = ListItem::recipient(ctx, &theme, &profile.pending()) else {
                return FormComplete::Continue;
            };
            FormComplete::Reset(crate::Action::select(selector_id, row, name.to_string()))
        })
    }

    pub fn submit_contact(invitations: ContactInvitations, id: Uuid, features: Vec<ProfileFeature>) -> Box<dyn FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &FormValues| {
            let Some(State::Text(value)) = values.get(0) else {return FormComplete::Stay;};
            let name = match invitations.validate_contact(ctx, value, &[], false) {
                Ok(name) => name,
                Err(_) => {
                    ctx.emit(crate::design_system::TextInputEvent::Changed {
                        id, value: value.to_owned(),
                    });
                    return FormComplete::Stay;
                }
            };
            let mut profile = Profile::from_name(ctx, name);
            FormComplete::Replace(Box::new(Page::profile(&invitations, ctx, &mut profile, features.clone())))
        })
    }

    pub fn to_view(&self) -> ProfileView {
        ProfileView {
            name: self.name.unwrap(), username: self.username.clone(), pfp: self.avatar.clone(),
        }
    }

    pub fn name(&self) -> String {
        let c: Vec<_> = self.name.unwrap().to_string().chars().collect();
        format!(
            "{}...{}", c[..17].iter().collect::<String>(),
            c[c.len() - 4..].iter().collect::<String>()
        )
    }

    pub fn profile_view(
        invitations: &ContactInvitations, ctx: &mut Context, profile: Instance<Profile>,
        actions: Option<Vec<Display>>, contact: Option<Vec<Display>>, extra: Vec<Display>,
        features: Vec<ProfileFeature>,
    ) -> Page {
        let visible = profile.pending().visible(ctx);
        let name = visible.name.unwrap();
        let is_me = name == ctx.air.me();

        let mut display =
            vec![Display::Avatar { content: visible.avatar.clone(), flair: None }];

        let report = actions.is_none() && features.contains(&ProfileFeature::Report);
        display.extend(actions.unwrap_or_else(|| {
            let mut actions = Vec::new();
            if features.contains(&ProfileFeature::Message) {
                actions.push(ActionItem::new(
                    Action::message(invitations, name, features.clone()), "Message", Icons::Messages,
                ));
            }
            if features.contains(&ProfileFeature::Block) {
                actions.push(ActionItem::block_profile(ctx, &profile));
            }
            if features.contains(&ProfileFeature::Mute)
                && let Some(room) = ChatRoom::find_direct(ctx, name) {
                actions.push(ActionItem::mute(ctx, room));
            }
            if actions.is_empty() {vec![]} else {vec![Display::Actions {actions, as_icons: true}]}
        }));
        display.push(Display::Cta {
                label: "About me".into(), data: None,
                instructions: match visible.about.is_empty() {
                    true => "No bio yet.".to_string(),
                    false => visible.about.to_string(),
                },
                actions: vec![],
            });
        display.extend(contact.unwrap_or_else(|| vec![Display::airname(
            name, Page::display_qr_code(
                "Share AirName", &name.to_string(), "Scan to share AirName.", ctx.window.is_mobile,
            ), vec![],
        )]));
        if report && name != ctx.air.me() && let Some(report) = crate::Moderation::report_action(ctx, name) {
            display.push(Display::actions(vec![report], false));
        }
        display.extend(extra);
        let items = display.into_iter().map(Item::Display).collect();
        let header = (is_me || PublicProfile::find(&ctx.air, name).is_none()).then(|| {
            let invitations = invitations.clone();
            HeaderIcon {
                icon: Icons::Edit, badge: false.into(),
                action: Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                    let mut profile = profile.clone();
                    let page = if PublicProfile::find(&ctx.air, name).is_some() {
                        Page::profile(&invitations, ctx, &mut profile, features.clone())
                    } else {
                        Profile::editing(is_me, profile, ctx.window.is_mobile, None, None)
                    };
                    Flow::new(vec![page])
                }),
            }
        });
        Page::Content {
            header: Header::stack(&visible.username, header),
            items, bumper: Bumper::None, offset: Offset::Start,
            lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
        }
    }

    pub fn editing(
        is_me: bool, profile: Instance<Profile>, is_mobile: bool, display: Option<Vec<Display>>,
        header: Option<HeaderIcon>,
    ) -> Page {
        let p = (*profile.pending()).clone();
        let mut profile = profile;
        let avatar = FormItem::new("Avatar", Input::avatar_picker(
            p.avatar.clone(), Some((Icons::Edit, AvatarIconStyle::Secondary)),
        ), InputValidation::optional());
        let username = FormItem::new("Username", Input::text(
            Uuid::new_v4(), "Username", None, true, Some(p.username.clone()), None,
        ), InputValidation::required());
        let closure = Box::new(move |ctx: &mut Context, objects: &FormValues| {
            let name = profile.pending().name.unwrap();
            if name != ctx.air.me() && PublicProfile::find(&ctx.air, name).is_some() {
                return FormComplete::Error(
                    "Only the profile owner can edit this public profile.".into(),
                );
            }
            if let Some(State::Text(result)) = objects.get(1) && *result != profile.pending().username {
                profile.send(ProfileAction::ChangeUsername(result.to_string()));
            }
            if let Some(State::Text(result)) = objects.get(2) && *result != profile.pending().about {
                profile.send(ProfileAction::ChangeAbout(result.to_string()));
            }
            if let Some(State::Avatar(result)) = objects.get(0) && *result != profile.pending().avatar {
                profile.send(ProfileAction::ChangeAvatar(result.clone()));
            }
            FormComplete::Continue
        }) as Box<dyn FormSubmit>;

        let my_name = p.name.unwrap();
        let display = display.unwrap_or_else(|| if is_me {
            vec![Display::airname(my_name, Page::display_qr_code(
                "Share AirName", &my_name.to_string(), "Scan to share AirName.", is_mobile,
            ), vec![])]
        } else {
            vec![]
        });

        Page::Edit {
            title: if is_me {"My profile"} else {"Edit profile"}.into(),
            header,
            items: vec![avatar, username, FormItem::new("About me", Input::text(
                Uuid::new_v4(), "About me", None, true, Some(p.about), None,
            ), InputValidation::optional())],
            display, on_save: closure,
        }
    }
}

impl PublicProfile {
    pub fn to_view(&self) -> ProfileView {
        ProfileView {name: self.name, username: self.username.clone(), pfp: self.avatar.clone()}
    }

    pub fn editing(
        mut profile: Instance<PublicProfile>, mut display: Vec<Display>,
        username_validation: Option<Box<dyn ValidityFn>>, avatar: Option<(Uuid, Action)>,
        header: Option<HeaderIcon>,
    ) -> Page {
        let initial = profile.pending().clone();
        let (avatar_id, avatar_action) = avatar.unwrap_or_else(|| {
            let id = Uuid::new_v4();
            (id, Action::pick_photo(id))
        });
        let username_validation = username_validation.unwrap_or_else(|| Box::new(
            |_: &mut Context, state: State| {
                let State::Text(username) = state else {return FormValidState::Invalid;};
                if username.trim().is_empty() {
                    FormValidState::Invalid
                } else {FormValidState::Valid}
            },
        ));
        let avatar = FormItem::new("Avatar", Input::avatar_with_id(
            avatar_id, initial.avatar, Some((Icons::Edit, AvatarIconStyle::Secondary)),
            Some(avatar_action),
        ), InputValidation::optional());
        let username = FormItem::new("Username", Input::text(
            Uuid::new_v4(), "Username", None, true, Some(initial.username), None,
        ), Box::new(InputValidation::new(username_validation)));
        let about = FormItem::new("About me", Input::text(
            Uuid::new_v4(), "About me", None, true, Some(initial.about), None,
        ), InputValidation::optional());
        let save = Box::new(move |ctx: &mut Context, values: &FormValues| {
            if profile.pending().name != ctx.air.me() {
                return FormComplete::Error("Only the profile owner can edit this profile.".into());
            }
            if let Some(State::Text(value)) = values.get(1) && value.trim().is_empty() {
                return FormComplete::Stay;
            }
            if let Some(State::Text(username)) = values.get(1) && username.trim() != profile.pending().username {
                profile.send(ProfileAction::ChangeUsername(username.into()));
            }
            if let Some(State::Text(about)) = values.get(2) && *about != profile.pending().about {
                profile.send(ProfileAction::ChangeAbout(about.into()));
            }
            if let Some(State::Avatar(avatar)) = values.get(0) && *avatar != profile.pending().avatar {
                profile.send(ProfileAction::ChangeAvatar(avatar.clone()));
            }
            FormComplete::Continue
        }) as Box<dyn FormSubmit>;
        display.push(Display::instructions(
            "This profile can be viewed by people it is shared with.",
        ));
        Page::Edit {
            title: "My profile".into(), header,
            items: vec![avatar, username, about],
            display, on_save: save,
        }
    }
}

impl Profile {
    pub fn search(invitations: &ContactInvitations, features: Vec<ProfileFeature>) -> Page {
        let invitations = invitations.clone();
        Page::search("Contacts", (ListWatch::<Profile>::default(), ListWatch::<PublicProfile>::default()),
            move |ctx, _, (profiles, _), query| vec![Display::list(None,
                Profile::list_items(&invitations, ctx, profiles, features.clone(), query),
                Some(if query.trim().is_empty() {"No contacts yet."} else {"No matching contacts."}),
            )])
    }

    pub fn list_items(
        invitations: &ContactInvitations, ctx: &mut Context,
        profiles: Vec<Instance<Profile>>, features: Vec<ProfileFeature>, query: &str,
    ) -> Vec<ListItem> {
        let me = ctx.air.me();
        let query = query.to_lowercase();
        let mut entries = profiles.into_iter().filter_map(|instance| {
            let name = instance.pending().name?;
            if name == me {return None;}
            let profile = instance.pending().visible(ctx);
            let text = format!("{} {}", profile.username, name).to_lowercase();
            let invitations = invitations.clone();
            let features = features.clone();
            query.split_whitespace().all(|term| text.contains(term)).then(|| (
                name, ListItem::avatar(profile.avatar.clone(), &profile.username,
                    &profile.name(), None, Some(Action::deferred_flow(move |ctx: &mut Context, _: &Theme| {
                        Flow::from(Page::profile(&invitations, ctx, &mut instance.clone(), features.clone()))
                    })), false, None),
            ))
        }).collect::<Vec<_>>();
        entries.sort_by_cached_key(|(name, entry)| (entry.title.to_lowercase(), *name));
        entries.into_iter().map(|(_, entry)| entry).collect()
    }
}

impl ChatRoom {
    pub fn recipients(values: &FormValues, index: usize) -> Vec<Name> {
        let Some(State::Selection(keys)) = values.get(index) else {return vec![];};
        let mut recipients = Vec::new();
        let mut seen = HashSet::new();
        for key in keys {
            let name = key.parse::<Name>().unwrap();
            if seen.insert(name) {recipients.push(name);}
        }
        recipients
    }

    pub fn submit_message(invitations: ContactInvitations, features: Vec<ProfileFeature>) -> Box<dyn crate::FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Moderation::restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            let recipients = ChatRoom::recipients(values, 0);
            if recipients.is_empty() {return crate::FormComplete::Stay;}
            if recipients.iter().any(|name| Block::am_i_blocked(ctx, *name)) {
                return crate::FormComplete::Error("A selected user has blocked you.".into());
            }
            let room = ChatRoom::create(ctx, recipients);
            crate::FormComplete::Replace(Box::new(Page::messaging(
                ctx, &invitations, room, None, features.clone(),
            )))
        })
    }

    pub fn submit_members(mut room: Instance<ChatRoom>) -> Box<dyn crate::FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Moderation::restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            if !room.pending().members.contains(&ctx.air.me()) {
                return crate::FormComplete::Error("You are no longer a member of this group.".into());
            }
            let names = ChatRoom::recipients(values, 0);
            if names.is_empty() {return crate::FormComplete::Stay;}
            if names.iter().any(|name| Block::am_i_blocked(ctx, *name)) {
                return crate::FormComplete::Error("A selected user has blocked you.".into());
            }
            ChatRoom::add_members(ctx, &mut room, names);
            crate::FormComplete::Action(Action::custom(|ctx: &mut Context, _: &Theme| {
                ctx.emit(ptsd::navigation::NavigationEvent::Pop);
            }))
        })
    }

    pub fn save_group(mut room: Instance<ChatRoom>) -> Box<dyn crate::FormSubmit> {
        Box::new(move |ctx: &mut Context, values: &crate::FormValues| {
            if let Some(reason) = crate::Moderation::restriction(ctx) {
                return crate::FormComplete::Error(reason);
            }
            if !room.pending().members.contains(&ctx.air.me()) {
                return crate::FormComplete::Error("You are no longer a member of this group.".into());
            }
            if let Some(crate::State::Avatar(photo)) = values.get(0)
                && *photo != room.pending().group.as_ref().unwrap().photo {
                room.send(ChatRoomAction::SetGroupPhoto(photo.clone()));
            }
            if let Some(crate::State::Text(name)) = values.get(1)
                && name.trim() != room.pending().group.as_ref().unwrap().name {
                room.send(ChatRoomAction::RenameGroup(name.trim().to_owned()));
            }
            crate::FormComplete::Continue
        })
    }


    pub fn info_page(
        invitations: &ContactInvitations, ctx: &mut Context,
        room: Instance<ChatRoom>, features: Vec<ProfileFeature>,
    ) -> Page {
        if let Some(request) = ChatRoom::request_page(ctx, &room) {return request;}
        let view = crate::messages::RoomView::new(ctx, &room);
        if !view.visible(ctx.air.me()) {
            return Page::Content {
                header: Header::stack("Group info", None),
                items: vec![Item::Display(Display::instructions("You left this group."))],
                bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        let is_group = view.group.is_some();
        drop(view);
        if is_group {
            let data = RoomView::new(ctx, &room);
            let me = ctx.air.me();
            let active = !matches!(&data, RoomView::Left(_))
                && data.group.is_some() && room.pending().members.contains(&me);
            let items = data.members.iter().map(|name| {
                    let mut profile = Profile::from_name(ctx, *name);
                    let data = profile.pending().visible(ctx);
                    let flow = Flow::new(vec![Page::profile(invitations, ctx, &mut profile, features.clone())]);
                    ListItem::avatar(
                        data.avatar.clone(), &if *name == me {
                            format!("{} (You)", data.username)
                        } else {data.username.clone()}, &data.name(), None,
                        Some(Action::flow(flow)), false, None,
                    )
                }).collect();
            let mut display =
                vec![Display::Avatar { content: data.group.as_ref().unwrap().photo.clone(), flair: None }];
            if active {
                let invitations = invitations.clone();
                let add_room = room.clone();

                display.push(Display::DataList {
                    label: "Group members".into(),
                    instructions: Some(format!("This group has {} members.", data.members.len())),
                    items,
                    actions: Some(vec![
                        ActionItem::new(
                            Action::custom(move |ctx: &mut Context, theme: &Theme| {
                                Flow::add_members(
                                    &invitations, ctx, theme, add_room.clone(),
                                ).show(ctx, theme);
                            }),
                            "Add Members", Icons::Add,
                        ),
                        ActionItem::mute(ctx, room.clone()),
                        ActionItem::leave_group(room.clone()),
                    ]),
                });
            } else {
                display.push(Display::instructions("You are no longer a member of this group."));
                display.push(Display::DataList {
                    label: "Members".into(), instructions: None, items, actions: None,
                });
            }
            drop(data);
            let items = display.into_iter().map(Item::Display).collect();
            let header = active.then(|| HeaderIcon {
                icon: Icons::Edit, badge: false.into(),
                action: Action::deferred_flow(move |_: &mut Context, _: &Theme| {
                    Flow::new(vec![ChatRoom::edit_page(room.clone())])
                }),
            });
            return Page::Content {
                header: Header::stack("Group info", header),
                items, bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        let me = ctx.air.me();
        let name = room.pending().members.iter().copied().find(|name| *name != me).unwrap_or(me);
        let profile = Profile::from_name(ctx, name);
        if name == me {
            let profile = profile.pending().visible(ctx);
            return Page::Content {
                header: Header::stack("Chat info", None),
                items: vec![
                    Item::Display(Display::avatar(profile.avatar.clone(), None)),
                    Item::Display(Display::label(&format!("{} (You)", profile.username))),
                    Item::Display(Display::actions(vec![ActionItem::mute(ctx, room)], true)),
                ],
                bumper: Bumper::None, offset: Offset::Start,
                lifecycle: None, identity: None, reveal_child: None, edge_to_edge: false,
            };
        }
        Profile::profile_view(invitations, ctx, profile, None, None, vec![], features)
    }

    pub fn edit_page(room: Instance<ChatRoom>) -> Page {
        let saved = room.pending().group.clone().unwrap();
        Page::Edit {
            title: "Edit group".into(), header: None,
            items: vec![FormItem::new("Group photo", Input::avatar_picker(
                saved.photo, Some((Icons::Edit, AvatarIconStyle::Secondary)),
            ), InputValidation::optional()), FormItem::new("Group name", Input::text(
                Uuid::new_v4(), "Group name", None, true, Some(saved.name), None,
            ), Box::new(InputValidation::new(|_: &mut Context, state: State| {
                let State::Text(name) = state else {return FormValidState::Invalid;};
                    if name.trim().is_empty() {FormValidState::Invalid}
                    else if name.trim().chars().count() > 80 {
                        FormValidState::InvalidWithData("Use 80 characters or fewer.".into())
                    } else {FormValidState::Valid}
                })))], display: vec![], on_save: ChatRoom::save_group(room),
        }
    }

}
