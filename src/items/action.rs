use prism::air::{Contract, Instance, Name};
use prism::hardware::Data;
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;
use ptsd::selection::{SelectionChange, SelectionEvent, SelectorItem};

use crate::blocking::{Block, BlockAction};
use crate::design_system::{
    AvatarIconStyle, Callback, Context, Icons, TextInputEvent, Theme,
};
use crate::flow::Flow;
use crate::items::AvatarPurpose;
use crate::messages::{
    ChatRoom, ChatRoomAction, ArchivedChat, MessageContent,
};
use crate::profile::Profile;
use crate::{ContactInvitations, Display, Page, ProfileFeature};

#[derive(Debug, Clone)]
pub enum Action {
    Share { data: String },
    Custom { action: Box<dyn Callback> },
    None,
    Flow { flow: Flow },
    Paste { id: Uuid },
    SetText { id: Uuid, value: String },
    Copy { data: String },
}

impl Action {
    pub fn select(id: Uuid, item: impl Into<SelectorItem>, key: impl Into<String>) -> Box<dyn Callback> {
        let event = SelectionEvent(id, SelectionChange::Select(item.into(), key.into()));
        Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(event.clone()))
    }

    pub fn messaging_restriction() -> Action {
        Action::Custom {action: Box::new(|ctx: &mut Context, theme: &Theme| {
            (Flow::new(vec![Page::messaging_restriction(ctx)]).build(ctx, theme))(ctx, theme);
        })}
    }

    pub fn pick_photo(id: Uuid) -> Self {
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, theme: &Theme| {
                Flow::avatar_picker(theme, id).build(ctx, theme)(ctx, theme);
            }),
        }
    }

    pub fn set_text(id: Uuid, value: impl Into<String>) -> Self {
        Action::SetText { id, value: value.into() }
    }

    pub fn share(data: &str) -> Self {Action::Share { data: data.to_string() }}

    pub fn copy(data: &str) -> Self {Action::Copy { data: data.to_string() }}

    pub fn scan_qr(instructions: &str, id: Uuid) -> Self {
        let on_find = Box::new(move |ctx: &mut Context, value: String| {
            ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                ctx.emit(TextInputEvent::Set {id, value: value.clone()});
            }));
        });
        Action::Flow {
            flow: Flow::new(vec![crate::Page::scan_qr(
                instructions, None, on_find,
            )]),
        }
    }

    pub fn custom(action: impl Callback + 'static) -> Self {
        Action::Custom { action: Box::new(action) }
    }

    pub fn flow(flow: Flow) -> Self {Action::Flow { flow }}

    pub fn deferred_flow(mut build: impl FnMut(&mut Context, &Theme) -> Flow + Clone + 'static) -> Self {
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, theme: &Theme| {
                (build(ctx, theme).build(ctx, theme))(ctx, theme);
            }),
        }
    }

    pub fn block(profile: Instance<Profile>) -> Action {
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, theme: &Theme| {
                let profile = profile.pending().visible(ctx);
                let name = profile.name.unwrap();
                Flow::action_target(
                    ("Block user", &format!("Are you sure you want to block {}?", profile.username)),
                    Display::avatar(profile.avatar.clone(),
                        AvatarPurpose::new(Icons::Block, AvatarIconStyle::Danger)),
                    ("Block", Action::Custom {
                        action: Box::new(move |ctx: &mut Context, _: &Theme| {
                            Block::create(ctx, name).send(BlockAction::Block);
                        }),
                    }),
                    ("Cancel", Action::None),
                    Some(("User blocked", &format!("{} has been blocked.", profile.username))),
                ).show(ctx, theme);
            }),
        }
    }

    pub fn unblock(profile: Instance<Profile>) -> Action {
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, theme: &Theme| {
                let profile = profile.pending().visible(ctx);
                let name = profile.name.unwrap();
                Flow::action_target(
                    ("Unblock user", &format!("Are you sure you want to unblock {}?", profile.username)),
                    Display::avatar(profile.avatar.clone(),
                        AvatarPurpose::new(Icons::Unblock, AvatarIconStyle::Success)),
                    ("Unblock", Action::Custom {
                        action: Box::new(move |ctx: &mut Context, _: &Theme| {
                            Block::create(ctx, name).send(BlockAction::Unblock);
                        }),
                    }),
                    ("Cancel", Action::None),
                    Some(("User unblocked", &format!("{} has been unblocked.", profile.username))),
                ).show(ctx, theme);
            }),
        }
    }

    pub fn mute<C: Contract>(instance: Instance<C>, muted: bool) -> Action {
        Action::Custom {
            action: Box::new(move |_: &mut Context, _: &Theme| instance.notify(!muted)),
        }
    }

    pub fn get(&self) -> Box<dyn Callback> {
        match self {
            Action::Share { data } => {
                let data = data.clone();
                Box::new(move |ctx: &mut Context, _: &Theme| {
                    ctx.hardware.share(&Data::Text(data.clone()))
                })
            }

            Action::Custom { action } => {
                let mut action = action.clone();
                Box::new(move |ctx: &mut Context, theme: &Theme| (action)(ctx, theme))
            }

            Action::Flow { flow } => {
                let mut flow = flow.clone();
                Box::new(move |ctx: &mut Context, theme: &Theme| {
                    flow.build(ctx, theme)(ctx, theme);
                })
            }

            Action::SetText { id, value } => {
                let (id, value) = (*id, value.clone());
                Box::new(move |ctx: &mut Context, _: &Theme| {
                    ctx.emit(TextInputEvent::Set { id, value: value.clone() });
                })
            }

            Action::Paste { id } => {
                let id = *id;
                Box::new(move |ctx: &mut Context, _: &Theme| {
                    ctx.emit(TextInputEvent::Set { id, value: match ctx.hardware.get_clipboard() {
                        Some(Data::Text(text)) => text,
                        _ => String::new(),
                    } });
                })
            }

            Action::Copy { data } => {
                let data = data.to_string();
                Box::new(move |ctx: &mut Context, _: &Theme| {
                    ctx.hardware.set_clipboard(&Data::Text(data.clone()))
                })
            }

            Action::None => Box::new(move |_ctx: &mut Context, _: &Theme| {}),
        }
    }

    pub fn message(invitations: &ContactInvitations, name: Name, features: Vec<ProfileFeature>) -> Action {
        let invitations = invitations.clone();
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, theme: &Theme| {
                let room = match ChatRoom::find_direct(ctx, name) {
                    Some(room) => room,
                    None if crate::Moderation::restriction(ctx).is_some() => {
                        (Flow::new(vec![Page::messaging_restriction(ctx)]).build(ctx, theme))(ctx, theme);
                        return;
                    }
                    None => ChatRoom::create(ctx, vec![name]),
                };
                let mut flow = Flow::new(vec![Page::messaging(
                    ctx, &invitations, room, None, features.clone(),
                )]);
                (flow.build(ctx, theme))(ctx, theme);
            }),
        }
    }

    pub fn share_contact(invitations: &ContactInvitations, name: Name) -> Action {
        Action::Share { data: invitations.contact_url(name) }
    }

    pub fn leave_group(mut room: Instance<ChatRoom>) -> Action {
        Action::Custom {
            action: Box::new(move |ctx: &mut Context, _: &Theme| {
                ArchivedChat::capture(ctx, &room).save(ctx);
                room.send(ChatRoomAction::LeaveGroup);
                room.notify(false);
                ctx.emit(NavigationEvent::Root(None));
            }),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ActionItem(pub Action, pub String, pub Option<String>, pub Icons);
impl ActionItem {
    pub fn format_label(label: &str) -> String {
        let mut output = String::with_capacity(label.len());
        let mut first_word = true;
        for part in label.split_inclusive(char::is_whitespace) {
            let capitalize = first_word || part.chars().filter(|character| character.is_alphabetic()).count() > 3;
            let mut first_letter = true;
            for character in part.chars() {
                if first_letter && character.is_alphabetic() {
                    first_letter = false;
                    first_word = false;
                    if capitalize {output.extend(character.to_uppercase()); continue;}
                }
                output.push(character);
            }
        }
        output
    }

    pub fn new(action: Action, label: &str, icon: Icons) -> Self {
        ActionItem(action, label.to_string(), None, icon)
    }

    pub fn new_with_active(action: Action, label: &str, active: &str, icon: Icons) -> Self {
        ActionItem(action, label.to_string(), Some(active.to_string()), icon)
    }

    pub fn leave_group(room: Instance<ChatRoom>) -> ActionItem {
        ActionItem(Action::deferred_flow(move |_: &mut Context, _: &Theme| {
            let details = room.pending().group.clone().unwrap();
            Flow::action_target(
                ("Leave group", &format!("Are you sure you want to leave {}?", details.name)),
                Display::avatar(details.photo, AvatarPurpose::Custom {
                    icon: Icons::Leave, style: AvatarIconStyle::Danger,
                }),
                ("Leave group", Action::leave_group(room.clone())),
                ("Cancel", Action::None),
                None,
            )
        }), "Leave Group".into(), None, Icons::Leave)
    }

    pub fn mute(ctx: &mut Context, room: Instance<ChatRoom>) -> Self {
        let mute = room.notifications_enabled();
        let data = room.pending();
        let (kind, target, avatar) = if data.group.is_some() {
            let details = data.group.clone().unwrap();
            ("group", details.name, details.photo)
        } else {
            let me = ctx.air.me();
            let name = data.members.iter().copied().find(|name| *name != me).unwrap_or(me);
            let profile = Profile::from_name(ctx, name);
            let profile = profile.pending().visible(ctx);
            (if name == me { "chat" } else { "user" }, if name == me {
                format!("{} (You)", profile.username)
            } else {profile.username.clone()}, profile.avatar.clone())
        };
        drop(data);
        let (label, past_action, icon, style) = if mute {
            ("Mute", "muted", Icons::Mute, AvatarIconStyle::Danger)
        } else {("Unmute", "unmuted", Icons::Unmute, AvatarIconStyle::Success)};
        ActionItem(Action::Flow {flow: Flow::action_target(
            (&format!("{label} {kind}"),
                &format!("Are you sure you want to {} {target}?", label.to_lowercase())),
            Display::avatar(avatar, AvatarPurpose::Custom {icon, style}),
            (label, Action::mute(room, mute)),
            ("Cancel", Action::None),
            Some((if mute {"Notifications muted"} else {"Notifications unmuted"},
                &format!("{target} has been {past_action}."))),
        )}, if kind == "group" {format!("{label} group")} else {label.to_owned()}, None, icon)
    }

    pub fn copy_message(ctx: &mut Context, content: &MessageContent) -> Option<Self> {
        let action = match content {
            MessageContent::Text(text) => Action::copy(text),
            MessageContent::Gif(gif) => Action::copy(&gif.url),
            MessageContent::Video(_) => return None,
            MessageContent::Photo(photo) => {
                let photo = photo.clone();
                Action::custom(move |ctx: &mut Context, _: &Theme| {
                    ctx.hardware.set_clipboard(&Data::Image(photo.image()));
                })
            }
            MessageContent::Sticker(sticker) => {
                let sticker = sticker.clone();
                Action::custom(move |ctx: &mut Context, _: &Theme| sticker.copy(ctx))
            }
            MessageContent::System(notice) => {
                let profile = Profile::from_name(ctx, notice.member());
                Action::copy(&notice.text_for(ctx.air.me(), &profile.pending().visible(ctx).username))
            }
        };
        Some(ActionItem(action, "Copy".into(), Some("copied".into()), Icons::Copy))
    }

    pub fn icon_action(&self) -> (Icons, Box<dyn Callback>) {(self.3, self.0.get())}

    pub fn block_profile(ctx: &mut Context, profile: &Instance<Profile>) -> Self {
        let name = profile.pending().name.unwrap();
        let (action, label, icon) = if name != ctx.air.me() && Block::did_i_block(ctx, name) {
            (Action::unblock(profile.clone()), "Unblock", Icons::Unblock)
        } else {(Action::block(profile.clone()), "Block", Icons::Block)};
        ActionItem(action, label.into(), None, icon)
    }
}
