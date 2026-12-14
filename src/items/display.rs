use prism::air::{Instance, Name};
use prism::drawable::Drawable;
use ptsd::layout::{Column, Offset};
use ptsd::content::ContentChildren;

use std::ops::Range;

use crate::blocking::Block;
use crate::design_system::{
    AvatarContent, Context, DisplayContent, Icons, MessageView, Number, Photo,
    Theme, Video,
};
use crate::items::{Action, ActionItem, AvatarPurpose, ListItem};
use crate::messages::ChatRoom;
use crate::profile::{Profile, PublicProfile};
use crate::moderation::media::ReceivedMedia;
use crate::{ContractWatch, Flow, ListWatch, Page, Watch, Watcher};

#[derive(Debug, Clone)]
pub enum Display {
    Deferred {count: usize, content: Box<dyn DisplayContent>},
    Text {text: String},
    Instructions {text: String},
    Label {text: String},
    Confirmation {text: String},
    Caption {text: String},
    Alert {text: String, action: Option<(String, Action)>},
    Icon {icon: Icons},
    Image {image: String, width: f32},
    Photo(Photo),
    Video(Video),
    Playback {player: prism::hardware::Player, size: (u32, u32)},
    Cta {label: String, data: Option<String>, instructions: String, actions: Vec<ActionItem>},
    Table {label: String, items: Vec<(String, String)>, actions: Option<Vec<ActionItem>>},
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
        Display::Text {text: text.into()}
    }

    pub fn instructions(text: &str) -> Self {
        Display::Instructions {text: text.into()}
    }

    pub fn label(text: &str) -> Self {
        Display::Label {text: text.into()}
    }

    pub fn caption(text: &str) -> Self {Display::Caption {text: text.into()}}

    pub fn confirmation_message(text: &str) -> Self {
        Display::Confirmation {text: text.into()}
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

    pub fn airname(name: Name, qr: Page, extra: Vec<ActionItem>) -> Display {
        let name = name.to_string();
        let mut actions = vec![
            ActionItem::new_with_active(Action::copy(&name), "Copy", "Copied", Icons::Copy),
            ActionItem::new(Action::flow(Flow::from(qr)), "Display QR Code", Icons::QrCode),
        ];
        actions.extend(extra);
        Display::Cta {label: "AirName".into(), data: None, instructions: name, actions}
    }

    pub fn table(label: &str, items: Vec<(String, String)>, actions: Option<Vec<ActionItem>>) -> Self {
        Display::Table { label: label.to_string(), items, actions }
    }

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
                vec![Box::new(ContentChildren::deferred(
                    ctx, Offset::Start, vec![(*count, vec![], Some(Box::new(
                        move |ctx: &mut Context, range: Range<usize>| {
                            display.build_range(ctx, &theme, range)
                        },
                    )))], Column::center(24.0),
                ))]
            }
            Display::Alert {text, action} => vec![theme.alert_view(
                text, action.as_ref().map(|(label, action)| (label.clone(), action.get())),
            )],
            Display::Icon { icon } => vec![theme.icon_view(*icon, 128.0)],
            Display::Image { image, width } => vec![theme.image_view(image, *width)],
            Display::Photo(photo) => vec![theme.photo_view(photo)],
            Display::Video(video) => vec![theme.video_view(ctx, video.clone())],
            Display::Playback {player, size} => vec![theme.video_player(player.clone(), *size)],
            Display::Text {text} if !text.is_empty() => vec![theme.text_view(text)],
            Display::Instructions {text} if !text.is_empty() => vec![theme.instructions_view(text)],
            Display::Label {text} if !text.is_empty() => vec![theme.label_view(text)],
            Display::Confirmation {text} if !text.is_empty() => vec![theme.confirmation_view(text)],
            Display::Caption {text} if !text.is_empty() => vec![theme.caption_view(text)],
            Display::Cta { label, data, instructions, actions } => vec![theme.data_text(
                label, data.as_deref(), instructions,
                Some(actions.clone()),
            )],
            Display::Table { label, items, actions } => vec![
                theme.data_table(
                    ctx, label, items.clone(),
                    actions.clone(),
                ),
            ],
            Display::DataList { label, instructions, items, actions } => vec![
                theme.data_list(
                    label, instructions.as_deref(), ListItem::collection(ctx, theme, items.clone()),
                    actions.clone(),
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
                theme.instructions_view(instructions),
            ],
            Display::Avatar { content, purpose } => {
                vec![theme.avatar_display(content.clone(), match purpose {
                    AvatarPurpose::None => None,
                    AvatarPurpose::Custom { icon, style } => Some((*icon, *style)),
                })]
            }
            Display::Actions { actions, as_icons } if *as_icons => {
                vec![theme.icon_actions(actions.iter().map(ActionItem::icon_action).collect())]
            }
            Display::Actions { actions, .. } => vec![
                theme.quick_actions(
                    Offset::Start,
                    actions.iter().map(|action| {
                            let mut item = action.clone();
                            item.2 = None;
                            item
                        }).collect(),
                ),
            ],
            Display::Messages {messages, group, room} => vec![
                ReceivedMedia::build(ctx, theme, messages.clone(), *group, *room),
            ],
            Display::Typing {room} => {
                let air = ctx.air.clone();
                let room = room.clone();
                vec![theme.typing_panel(Watch::new(
                    (ContractWatch::new(room.clone()), ListWatch::new(air.instances::<Block>()),
                     ListWatch::new(air.instances::<PublicProfile>()), ListWatch::new(air.instances::<Profile>())),
                    async |watchers| {watchers.next().await;},
                    move |(_, blocks, _, _)| {
                        let room = room.pending();
                        let me = air.me();
                        let blocks = blocks.snapshot();
                        room.typing.iter().filter(|name| **name != me && room.members.contains(name)
                            && !blocks.iter().any(|instance| {
                                let block = instance.pending();
                                block.is_blocked && ((block.blocker == me && block.blocked == **name)
                                    || (block.blocker == **name && block.blocked == me))
                            }))
                            .map(|name| room.group.is_some().then(|| {
                                PublicProfile::find(&air, *name)
                                    .map(|profile| profile.pending().username.clone())
                                    .unwrap_or_else(|| Profile::for_air(&air, *name).pending().username.clone())
                            })).collect()
                    },
                ))]
            }
            Display::Text {..} | Display::Instructions {..} | Display::Label {..}
                | Display::Confirmation {..} | Display::Caption {..} => vec![],
        }
    }
}
