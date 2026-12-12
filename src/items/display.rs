use prism::air::{Instance, Name};
use prism::drawable::{Drawable, Instruction, LayoutTree, Rect, text::Align};
use prism::events::{ChangeHandler, DynEvent, ListenCallback, ListenFuture};
use ptsd::layout::{Column, Offset};
use ptsd::content::{ContentBuilder, ContentChildren};

use std::ops::Range;

use crate::blocking::Block;
use crate::design_system::{
    AvatarContent, Context, DisplayContent, Icons, MediaState, MessageView, Number, Photo,
    TextSize, TextStyle, Theme, Video,
};
use crate::items::{Action, ActionItem, AvatarPurpose, ListItem, ValueItem};
use crate::messages::{ChatRoom, LeftGroup, Message, MessageContent, VideoClip};
use crate::profiles::Profile;
use crate::typing_ui::TypingPanel;
use crate::messaging::MediaConsent;
use crate::{ContactInvitations, Flow, Form, ListWatch, Page, PageType, Watcher};

#[derive(Debug, Clone)]
pub enum Display {
    Deferred {count: usize, content: Box<dyn DisplayContent>},
    Text {text: String, size: TextSize, style: TextStyle, align: Align},
    Alert {text: String, action: Option<(String, Action)>},
    Icon {icon: Icons},
    Image {image: String, width: f32},
    Photo(Photo),
    Video(Video),
    Playback {player: prism::hardware::Player, size: (u32, u32)},
    Cta {label: String, data: Option<String>, instructions: String, actions: Vec<ActionItem>},
    Table {label: String, items: Vec<ValueItem>, actions: Option<Vec<ActionItem>>},
    DataList {
        label: String,
        instructions: Option<String>,
        items: Vec<ListItem>,
        actions: Option<Vec<ActionItem>>,
    },
    Currency {amount: Number, instructions: String},
    Number {number: Number, instructions: String},
    List {label: Option<String>, items: Vec<ListItem>, instructions: Option<String>},
    QRCode {data: String, instructions: String},
    Avatar {content: AvatarContent, purpose: AvatarPurpose},
    Actions {actions: Vec<ActionItem>, as_icons: bool},
    Messages {messages: Vec<MessageView>, group: bool, room: bool},
    Typing {room: Instance<ChatRoom>},
}

impl Display {
    pub fn alert(text: &str) -> Self {Display::Alert {text: text.into(), action: None}}

    pub fn alert_with_action(text: &str, label: &str, action: Action) -> Self {
        Display::Alert {text: text.into(), action: Some((label.into(), action))}
    }

    pub fn text(text: &str) -> Self {
        Display::Text {
            text: text.to_string(), size: TextSize::Md, style: TextStyle::Primary,
            align: Align::Left,
        }
    }

    pub fn instructions(text: &str) -> Self {
        Display::Text {
            text: text.to_string(), size: TextSize::Md, style: TextStyle::Secondary,
            align: Align::Center,
        }
    }

    pub fn label(text: &str) -> Self {
        Display::Text {
            text: text.to_string(), size: TextSize::H5, style: TextStyle::Heading,
            align: Align::Center,
        }
    }

    pub fn confirmation_message(text: &str) -> Self {
        Display::Text {
            text: text.to_string(), size: TextSize::H4, style: TextStyle::Heading,
            align: Align::Center,
        }
    }

    pub fn icon(icon: Icons) -> Self {Display::Icon { icon }}

    pub fn image(image: &str, width: f32) -> Self {
        Display::Image { image: image.to_string(), width }
    }

    pub fn photo(photo: Photo) -> Self {Display::Photo(photo)}
    pub fn video(video: Video) -> Self {Display::Video(video)}
    pub fn playback(player: prism::hardware::Player, size: (u32, u32)) -> Self {
        Display::Playback {player, size}
    }

    pub fn cta(label: &str, data: Option<&str>, instructions: &str, actions: Vec<ActionItem>) -> Self {
        Display::Cta {
            label: label.to_string(), data: data.map(|s| s.to_string()),
            instructions: instructions.to_string(), actions,
        }
    }

    pub fn table(label: &str, items: Vec<ValueItem>, actions: Option<Vec<ActionItem>>) -> Self {
        Display::Table { label: label.to_string(), items, actions }
    }

    /// List rows inside a data item, with optional instructions and quick actions.
    pub fn data_list(label: &str, instructions: Option<&str>, items: Vec<ListItem>, actions: Option<Vec<ActionItem>>) -> Self {
        Display::DataList {
            label: label.to_string(), instructions: instructions.map(str::to_string), items,
            actions,
        }
    }

    pub fn qr_code(data: &str, instructions: &str) -> Self {
        Display::QRCode { data: data.to_string(), instructions: instructions.to_string() }
    }

    pub fn list(label: Option<&str>, items: Vec<ListItem>, instructions: Option<&str>) -> Self {
        Display::List {
            label: label.map(|i| i.to_string()), items,
            instructions: instructions.map(|i| i.to_string()),
        }
    }

    pub fn currency(amount: impl Into<Number>, instructions: &str) -> Self {
        Display::Currency { amount: amount.into(), instructions: instructions.to_string() }
    }

    pub fn number(number: impl Into<Number>, instructions: &str) -> Self {
        Display::Number { number: number.into(), instructions: instructions.to_string() }
    }

    pub fn avatar(content: AvatarContent, purpose: AvatarPurpose) -> Self {
        Display::Avatar { content, purpose }
    }

    pub fn actions(actions: Vec<ActionItem>, as_icons: bool) -> Self {
        Display::Actions { actions, as_icons }
    }

    pub fn messages(messages: Vec<MessageView>, group: bool) -> Self {
        Display::Messages {messages, group, room: false}
    }

    pub fn room_messages(messages: Vec<MessageView>) -> Self {
        Display::Messages {messages, group: false, room: true}
    }

    pub fn group_info(invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, room: Instance<ChatRoom>) -> Vec<Self> {
        let data = LeftGroup::view(ctx, &room);
        let me = ctx.air.me();
        if !data.visible(me) {
            return vec![Display::Text {
                text: "This group is no longer available.".into(), size: TextSize::Md,
                style: TextStyle::Secondary, align: Align::Center,
            }];
        }
        let details = data.group_details();
        let active = !data.is_left() && data.is_group() && room.pending().members.contains(&me);
        let items = data.members.iter().map(|name| {
                let mut profile = Profile::from_name(ctx, *name);
                let data = profile.pending().visible(ctx);
                let title = if *name == me {
                    format!("{} (You)", data.username)
                } else {data.username.clone()};
                let flow = Flow::new(vec![Page::profile(invitations, ctx, &mut profile)]);
                ListItem::avatar(
                    data.avatar.clone(), &title, &data.name(), None,
                    Some(Action::flow(flow)), false, None,
                )
            }).collect();
        let mut display =
            vec![Display::Avatar { content: details.photo.clone(), purpose: AvatarPurpose::None }];
        if active {
            let invitations = invitations.clone();
            let add_room = room.clone();
            let leave_room = room.clone();

            display.push(Display::DataList {
                label: "Group members".into(),
                instructions: Some(format!("This group has {} members.", data.members.len())),
                items,
                actions: Some(vec![
                    ActionItem::new(
                        Action::custom(move |ctx: &mut Context, theme: &Theme| {
                            let form = Form::add_members(&invitations, ctx, theme, add_room.clone());
                            (Flow::from_form(form).build(ctx, theme))(ctx, theme);
                        }),
                        "Add Members", Icons::Add,
                    ),
                    ActionItem::mute(ctx, room.clone()),
                    ActionItem::new(
                        Action::deferred_flow(move |_: &mut Context, _: &Theme| {
                            Flow::new(vec![Page::Static(Box::new(PageType::leave(
                                leave_room.clone(),
                            )))])
                        }),
                        "Leave Group", Icons::Leave,
                    ),
                ]),
            });
        } else {
            display.push(Display::Text {
                text: "You are no longer a member of this group.".into(), size: TextSize::Md,
                style: TextStyle::Secondary, align: Align::Center,
            });
            display.push(Display::DataList {
                label: "Members".into(), instructions: None, items, actions: None,
            });
        }
        display
    }

    pub fn profile(
        invitations: &ContactInvitations, ctx: &mut Context, theme: &Theme, profile: Instance<Profile>,
        actions: Option<Vec<Display>>, contact: Option<Vec<Display>>, extra: Vec<Display>,
    ) -> Vec<Self> {
        let instance = profile.clone();
        let profile = profile.pending().visible(ctx);
        let name = profile.name.unwrap();

        let mut display =
            vec![Display::Avatar { content: profile.avatar.clone(), purpose: AvatarPurpose::None }];

        let messaging_actions = actions.is_none() && invitations.message;
        display.extend(actions.unwrap_or_else(|| {
            let mut actions = Vec::new();
            if invitations.message {
                actions.push(ActionItem::new(Action::message(invitations, name), "Message", Icons::Messages));
            }
            if invitations.block {actions.push(ActionItem::block_profile(ctx, &instance));}
            if invitations.mute {actions.push(ActionItem::mute_profile(ctx, &instance));}
            if actions.is_empty() {vec![]} else {vec![Display::Actions {actions, as_icons: true}]}
        }));
        display.push(Display::Cta {
                label: "About me".into(), data: None,
                instructions: match profile.notes.is_empty() {
                    true => "No bio yet.".to_string(),
                    false => profile.notes.to_string(),
                },
                actions: vec![],
            });
        display.extend(contact.unwrap_or_else(|| vec![
            Display::Cta {
                label: "AirName".into(), data: None, instructions: name.to_string(),
                actions: vec![
                    ActionItem::new_with_active(
                        Action::copy(&name.to_string()), "Copy", "Copied", Icons::Copy,
                    ),
                    ActionItem::new(
                        Action::flow(Flow::new(vec![Page::Static(Box::new(
                            PageType::display_qr_code(
                                "Share AirName", &name.to_string(), "Scan to share AirName.",
                                ctx.window.is_mobile,
                            ),
                        ))])),
                        "Display QR Code", Icons::QrCode,
                    ),
                ],
            },
        ]));
        if messaging_actions && name != ctx.air.me() && let Some(report) = crate::Messaging::get(ctx).report_action(ctx, name) {
            display.push(Display::actions(vec![report], false));
        }
        display.extend(extra);
        display
    }

    pub fn alert_blocked(ctx: &mut Context, profile: &Instance<Profile>) -> Option<Self> {
        let name = profile.pending().name.unwrap();
        match (name == ctx.air.me(), Block::did_i_block(ctx, name), Block::am_i_blocked(ctx, name))
        {
            (false, true, _) => Some(Display::alert("You blocked this user.")),
            (false, _, true) => Some(Display::alert("This user blocked you.")),
            _ => None,
        }
    }

    pub fn weight(&self) -> usize {
        match self {
            Display::Deferred {count, ..} => *count,
            Display::Messages {messages, ..} => messages.len(),
            Display::Typing {..} => 0,
            _ => 1,
        }
    }

    pub fn build_range(&self, ctx: &mut Context, theme: &Theme, range: Range<usize>) -> Vec<Box<dyn Drawable>> {
        match self {
            Display::Deferred {content, ..} => content(ctx, theme, range).into_iter()
                .flat_map(|display| display.build(ctx, theme)).collect(),
            Display::Messages {messages, group, room} => {
                Display::Messages {messages: messages[range].to_vec(), group: *group, room: *room}
                    .build(ctx, theme)
            }
            _ => self.build(ctx, theme),
        }
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme) -> Vec<Box<dyn Drawable>> {
        match self {
            Display::Deferred {count, ..} => {
                let display = self.clone();
                let theme = theme.clone();
                let build: Box<dyn ContentBuilder> = Box::new(move |ctx: &mut Context, range: Range<usize>| {
                    display.build_range(ctx, &theme, range)
                });
                vec![Box::new(ContentChildren::deferred(
                    ctx, Offset::Start, vec![(*count, vec![], Some(build))], Column::center(24.0),
                ))]
            }
            Display::Alert {text, action} => vec![theme.alert_view(
                text, action.as_ref().map(|(label, action)| (label.clone(), action.get())),
            )],
            Display::Icon { icon } => vec![theme.icon_view(*icon, 128.0)],
            Display::Image { image, width } => vec![theme.image_view(image, *width)],
            Display::Photo(photo) => vec![theme.photo_view(photo)],
            Display::Video(video) => vec![Box::new(crate::VideoPlayback::new(ctx, theme, video.clone()))],
            Display::Playback {player, size} => vec![Box::new(
                crate::VideoPlayback::from_player(theme, player.clone(), *size),
            )],
            Display::Text { text, size, style, align } if !text.is_empty() => {
                vec![theme.text_view(text, *size, *style, *align)]
            }
            Display::Cta { label, data, instructions, actions } => vec![theme.data_text(
                label, data.as_deref(), instructions,
                Some(actions.iter().map(ActionItem::presentation).collect()),
            )],
            Display::Table { label, items, actions } => vec![
                theme.data_table(
                    label,
                    ValueItem::collection(ctx, theme, items.clone()),
                    actions.as_ref()
                        .map(|actions| actions.iter().map(ActionItem::presentation).collect()),
                ),
            ],
            Display::DataList { label, instructions, items, actions } => vec![
                theme.data_list(
                    label, instructions.as_deref(), ListItem::collection(ctx, theme, items.clone()),
                    actions.as_ref()
                        .map(|actions| actions.iter().map(ActionItem::presentation).collect()),
                ),
            ],
            Display::Currency { amount, instructions } => {
                vec![theme.currency_view(amount.clone(), instructions)]
            }
            Display::Number { number, instructions } => {
                vec![theme.number_view(number.clone(), instructions)]
            }
            Display::List { label, items, instructions } => {
                vec![theme.list_section(
                    label.clone(), instructions.clone(), ListItem::collection(ctx, theme, items.clone()),
                )]
            }
            Display::QRCode { data, instructions } => vec![
                theme.qr_code(data),
                theme.text_view(instructions, TextSize::Md, TextStyle::Secondary, Align::Center),
            ],
            Display::Avatar { content, purpose } => {
                let flair = match purpose {
                    AvatarPurpose::None => None,
                    AvatarPurpose::Custom { icon, style } => Some((*icon, *style)),
                };
                vec![theme.avatar_display(content.clone(), flair)]
            }
            Display::Actions { actions, as_icons } if *as_icons => {
                vec![theme.icon_actions(actions.iter().map(ActionItem::icon_action).collect())]
            }
            Display::Actions { actions, .. } => vec![
                theme.quick_actions(
                    Offset::Start,
                    actions.iter().map(|action| {
                            let mut item = action.presentation();
                            item.active = None;
                            item
                        }).collect(),
                ),
            ],
            Display::Messages {messages, group, room} => {
                if messages.iter().any(|message| {
                    message.author.name != ctx.air.me() && matches!(message.body,
                        MessageContent::Photo(_) | MessageContent::Sticker(_) | MessageContent::Gif(_) | MessageContent::Video(_))
                }) {
                    vec![Box::new(CoveredMessages::new(ctx, theme, messages.clone(), *group, *room))]
                } else {
                    vec![theme.message_group(ctx, messages.clone(), *group, *room)]
                }
            }
            Display::Typing { room } => vec![Box::new(TypingPanel::new(ctx, theme, room.clone()))],
            Display::Text { .. } => vec![],
        }
    }
}

/// Rebuild only this group when local consent changes; keep the conversation,
/// composer, and scroll position intact.
#[derive(Clone, Debug)]
struct CoveredMessages {
    inner: Box<dyn Drawable>,
    messages: Vec<MessageView>,
    group: bool,
    room: bool,
    owner: Name,
    messaging: crate::Messaging,
    theme: Theme,
    updates: MessageMediaUpdates,
}

impl CoveredMessages {
    pub fn new(ctx: &mut Context, theme: &Theme, mut messages: Vec<MessageView>, group: bool, room: bool) -> Self {
        for message in &mut messages {
            let state = crate::Messaging::get(ctx).media_state(ctx, message.author.name, message.id, &message.body);
            message.obscured = state == MediaState::Covered;
            message.checking = state == MediaState::Checking;
            message.progress = crate::Messaging::get(ctx).media_progress(ctx, message.id, &message.body);
        }
        let clips = messages.iter().any(|message| matches!(message.body, MessageContent::Video(_)))
            .then(|| ListWatch::new(ctx.air.instances::<VideoClip>()));
        let views = messages.iter().cloned().map(|view| Message::protect_view(view, ctx)).collect();
        Self {
            inner: theme.message_group(ctx, views, group, room),
            messages, group, room, owner: ctx.air.me(), messaging: crate::Messaging::get(ctx), theme: theme.clone(),
            updates: MessageMediaUpdates {consent: crate::Messaging::get(ctx).media_consent(), clips},
        }
    }

    pub fn refresh(&mut self, ctx: &mut Context) {
        let mut changed = false;
        self.updates.get(ctx);
        for message in &mut self.messages {
            let state = crate::Messaging::get(ctx).media_state(ctx, message.author.name, message.id, &message.body);
            let (obscured, checking) = (state == MediaState::Covered, state == MediaState::Checking);
            let progress = crate::Messaging::get(ctx).media_progress(ctx, message.id, &message.body);
            // A completed progressive player already owns its verified source
            // and playhead. Keep it until this group leaves the page; the theme
            // retains only a weak reference once a view binds the source.
            let retain_player = state == MediaState::Visible && !message.obscured
                && message.progress.as_ref().is_some_and(|previous| {
                    progress.as_ref().is_none_or(|next| previous.same(next))
                });
            let same_progress = match (&message.progress, &progress) {
                (Some(previous), Some(next)) => previous.same(next),
                (None, None) => true,
                _ => retain_player,
            };
            changed |= message.obscured != obscured
                || (!retain_player && message.checking != checking) || !same_progress;
            message.obscured = obscured;
            message.checking = checking;
            if !retain_player {message.progress = progress;}
        }
        if !changed {return;}
        let messages = self.messages.iter().cloned()
            .map(|view| Message::protect_view(view, ctx)).collect();
        self.inner = self.theme.message_group(ctx, messages, self.group, self.room);
    }
}

impl Drawable for CoveredMessages {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        if bound.2 > 0.0 && bound.3 > 0.0 {
            self.messaging.request_media(self.owner, self.messages.iter().map(|message| message.id));
        }
        self.inner.viewport(layout, offset, bound);
    }
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        let inner: ListenFuture<'_, Self> = Box::pin(async {
            // Listen on the concrete drawable that receives the callback below.
            let callback = self.inner.as_mut().changed().await;
            Box::new(move |target: &mut Self, ctx: &mut Context| {
                callback(target.inner.as_mut().as_any_mut(), ctx);
            }) as ListenCallback<Self>
        });
        let updates: ListenFuture<'_, Self> = Box::pin(async {
            if self.updates.next().await.is_none() {std::future::pending::<()>().await;}
            Box::new(|target: &mut Self, ctx: &mut Context| target.refresh(ctx)) as ListenCallback<Self>
        });
        Box::pin(async move {
            let callback = ChangeHandler::select(vec![inner, updates]).await;
            Box::new(move |target: &mut dyn std::any::Any, ctx: &mut Context| {
                callback(target.downcast_mut::<Self>().unwrap(), ctx);
            }) as ListenCallback
        })
    }
}

#[derive(Clone, Debug)]
struct MessageMediaUpdates {
    consent: MediaConsent,
    clips: Option<ListWatch<VideoClip>>,
}

impl Watcher for MessageMediaUpdates {
    type Output = ();
    async fn next(&mut self) -> Option<()> {
        if let Some(clips) = &mut self.clips {
            tokio::select! {
                _ = self.consent.next() => {}
                _ = clips.next() => {}
            }
            Some(())
        } else {self.consent.next().await}
    }
    fn get(&mut self, ctx: &mut Context) {
        if let Some(clips) = &mut self.clips {clips.get(ctx);}
        self.consent.get(ctx);
    }
}
