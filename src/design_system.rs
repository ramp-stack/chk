pub use prism::Context;
pub use ptsd::{colors, Color, image};
pub use ptsd::utils::{Assets, Timestamp, ValidationFn};
pub use ptsd::icons::Icons;
pub use ptsd::avatar::{AvatarContent, AvatarIconStyle, AvatarValue};
pub use ptsd::number::{Number, Watch};
pub use ptsd::media::{
    Photo, Video, VideoClip, Sticker, StickerPack, Gif, MessageContent, SystemMessage,
    SendEvent, AttachmentEvent, MediaProgress, MediaProgressWeak,
    ScrubPhase, PlaybackAction, PlaybackBadge,
};
pub use ptsd::content::{Content, ContentChildren, FormEvent};
pub use ptsd::input::{TextInputEvent, MessageBarEvent};
use prism::air::{Id, Name};
use prism::drawable::Drawable;
use prism::events::ListenCallback;
use ptsd::layout::Offset;
use ptsd::Validate;
use uuid::Uuid;

use std::{any::Any, fmt::Debug, ops::Range, rc::Rc};

pub use crate::design::{PageView, AvatarView, CameraView, VideoView};
use crate::design::{Control, Controller, PageSurface};
use crate::moderation::media::MediaState;

pub type PageCallbacks = (
    Option<Box<dyn PageEvent>>, Option<Box<dyn ptsd::utils::Callback>>,
    Option<ListenCallback<PageView>>,
);

pub type ListItemView = Box<dyn Drawable>;
pub type MessageGroups = Box<dyn Drawable>;

#[derive(Clone, Copy, Debug)]
pub enum TextPurpose {Body, Instructions, Label, FieldLabel, Confirmation, Caption, Error}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileView {
    pub name: Name,
    pub username: String,
    pub pfp: AvatarContent,
}

#[derive(Debug, Clone)]
pub struct MessageView {
    pub id: Id,
    pub body: MessageContent,
    pub state: MediaState,
    pub progress: Option<MediaProgress>,
    pub timestamp: Timestamp,
    pub author: ProfileView,
    pub status: Option<String>,
    pub show_info: bool,
    pub on_click: Box<dyn Callback>,
}

macro_rules! callback {
    ($name:ident, $($signature:tt)+) => {
        pub trait $name: $($signature)+ + dyn_clone::DynClone + 'static {}
        impl<F: $($signature)+ + Clone + 'static> $name for F {}
        dyn_clone::clone_trait_object!($name);
        impl Debug for dyn $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(stringify!($name))
            }
        }
    };
}

callback!(Callback, FnMut(&mut Context, &Theme));
callback!(DisplayContent, Fn(&mut Context, &Theme, Range<usize>) -> Vec<crate::Display>);
callback!(PageLifecycle, Fn(&mut Context, &Theme, Option<crate::NavFn>, usize) -> PageCallbacks);
callback!(PageEvent, FnMut(&mut Context, &mut PageView, &dyn prism::events::DynEvent) -> bool);
callback!(QrCodeFound, FnMut(&mut Context, String));
callback!(PlaybackCallback, FnMut(&mut Context, PlaybackAction));
callback!(SendFn, FnMut(&mut Context, &mut String));

pub trait ValidFn: for<'a> Validate<&'a mut String, bool> {}
impl<V: for<'a> Validate<&'a mut String, bool>> ValidFn for V {}
dyn_clone::clone_trait_object!(ValidFn);
impl Debug for dyn ValidFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {f.write_str("ValidFn")}
}

macro_rules! constructors {
    ($($(#[$attribute:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $result:ty;)+) => {
        pub trait DesignSystem: Debug + Any {
            fn new(config: crate::ChkTheme, assets: Assets) -> Self where Self: Sized;
            fn controller_ref<'a>(&self, view: &'a dyn Drawable) -> Option<&'a dyn Controller>;
            fn controller_mut<'a>(&self, view: &'a mut dyn Drawable) -> Option<&'a mut dyn Controller>;
            fn colors(&self) -> &ptsd::ColorResources;
            fn image(&self, name: &str) -> Option<prism::hardware::Image>;
            fn image_names(&self) -> Vec<String>;
            fn with_image(&self, name: &str, image: prism::hardware::Image) -> Box<dyn DesignSystem>;
            fn fonts(&self) -> &ptsd::FontResources;
            fn page(&self, theme: &Theme, header: Header, content: Content, footer: Option<Bumper>, disabled: bool, edge_to_edge: bool) -> Box<dyn PageSurface>;
            $($(#[$attribute])* fn $name(&self, theme: &Theme, $($arg: $ty),*) -> $result;)+
        }

        #[derive(Debug, Clone)]
        pub struct Theme(Rc<dyn DesignSystem>);

        impl Theme {
            pub fn new(backend: impl DesignSystem) -> Self {
                Theme(Rc::new(backend))
            }
            pub fn image(&self, name: &str) -> Option<prism::hardware::Image> {self.0.image(name)}
            pub fn with_image(&self, name: &str, image: prism::hardware::Image) -> Self {
                Theme(Rc::from(self.0.with_image(name, image)))
            }
            pub fn image_names(&self) -> Vec<String> {self.0.image_names()}
            pub fn downcast_ref<D: DesignSystem>(&self) -> Option<&D> {
                (self.0.as_ref() as &dyn Any).downcast_ref()
            }
            pub fn controller_ref<'a>(&self, view: &'a dyn Drawable) -> Option<&'a dyn Controller> {
                self.0.controller_ref(view)
            }
            pub fn controller_mut<'a>(&self, view: &'a mut dyn Drawable) -> Option<&'a mut dyn Controller> {
                self.0.controller_mut(view)
            }
            pub fn colors(&self) -> &ptsd::ColorResources {self.0.colors()}
            pub fn fonts(&self) -> &ptsd::FontResources {self.0.fonts()}
            #[allow(clippy::too_many_arguments, reason = "Page setup is supplied directly at construction.")]
            pub fn page(
                &self, ctx: &mut Context, header: Header, content: Content, footer: Option<Bumper>,
                disabled: bool, identity: Option<String>,
                on_event: Option<Box<dyn PageEvent>>, on_show: Option<Box<dyn ptsd::utils::Callback>>,
                on_create: Option<ListenCallback<PageView>>,
                edge_to_edge: bool,
            ) -> PageView {
                PageView::new(
                    ctx, self.0.page(self, header, content, footer, disabled, edge_to_edge),
                    identity, on_event, on_show, on_create,
                )
            }
            $($(#[$attribute])* pub fn $name(&self, $($arg: $ty),*) -> $result {
                self.0.$name(self, $($arg),*)
            })+
        }
    };
}

constructors! {
    fn controller(controller: Box<dyn Controller>) -> Box<dyn Drawable>;
    fn page_controller(controller: Box<dyn Controller>) -> Box<dyn ptsd::navigation::AppPage>;
    fn flow_controller(controller: Box<dyn Controller>) -> Box<dyn ptsd::navigation::FlowContainer>;
    fn input_controller(controller: Box<dyn Controller>) -> Control;
    fn interface(ctx: &mut Context, roots: Vec<crate::RootInfo>, keyboard: Option<Box<dyn Drawable>>) -> Box<dyn Drawable>;
    fn slider_input(start: f32, label: Option<&str>, description: Option<&str>) -> Control;
    fn text_input(id: Uuid, preset: Option<&str>, label: Option<&str>, placeholder: &str) -> Control;
    fn choice_input(index: usize, items: Vec<(&str, &str, Box<dyn Callback>)>) -> Control;
    fn number_input(kind: crate::NumberVariant, instructions: &str, preset: Option<&str>, focused: bool) -> Control;
    fn keypad() -> Box<dyn Drawable>;
    #[allow(clippy::too_many_arguments, reason = "Initial control configuration uses direct arguments.")]
    fn selection_input(
        id: Uuid, label: &str, items: Vec<(ptsd::selection::SelectorItem, String)>,
        selected: Vec<String>, limit: usize, actions: Vec<crate::ActionItem>,
        chip_subtitles: bool, sort_by_title: bool,
    ) -> Control;
    fn scanner_input(preset: Option<String>, on_find: Box<dyn QrCodeFound>) -> Control;
    fn text_view(text: &str, purpose: TextPurpose) -> Box<dyn Drawable>;
    fn alert_view(text: &str, action: Option<(String, Box<dyn Callback>)>) -> Box<dyn Drawable>;
    fn icon_view(icon: Icons, size: f32) -> Box<dyn Drawable>;
    fn image_view(name: &str, width: f32) -> Box<dyn Drawable>;
    fn data_text(label: &str, data: Option<&str>, instructions: &str, actions: Option<Vec<crate::ActionItem>>) -> Box<dyn Drawable>;
    fn data_table(ctx: &mut Context, label: &str, items: Vec<(String, String)>, actions: Option<Vec<crate::ActionItem>>) -> Box<dyn Drawable>;
    fn data_list(
        label: &str, instructions: Option<&str>, items: ContentChildren,
        actions: Option<Vec<crate::ActionItem>>,
    ) -> Box<dyn Drawable>;
    fn currency_view(amount: Number, instructions: &str) -> Box<dyn Drawable>;
    fn number_view(number: Number, instructions: &str) -> Box<dyn Drawable>;
    fn list_section(label: Option<String>, instructions: Option<String>, items: ContentChildren) -> Box<dyn Drawable>;
    fn qr_code(data: &str) -> Box<dyn Drawable>;
    fn avatar_display(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>) -> Box<dyn Drawable>;
    fn quick_actions(offset: Offset, actions: Vec<crate::ActionItem>) -> Box<dyn Drawable>;
    fn icon_actions(actions: Vec<(Icons, Box<dyn Callback>)>) -> Box<dyn Drawable>;
    fn list_item(item: &crate::ListItem) -> ListItemView;
    fn avatar_input(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>, action: Option<Box<dyn Callback>>) -> AvatarView;
    fn photo_view(photo: &Photo) -> Box<dyn Drawable>;
    #[allow(clippy::too_many_arguments, reason = "Initial playback configuration uses direct arguments.")]
    fn video_poster(
        photo: &Photo, badge: PlaybackBadge, playing: bool, position: u64,
        duration: u64, progress: f32, action: Box<dyn PlaybackCallback>,
    ) -> VideoView;
    #[allow(clippy::too_many_arguments, reason = "Initial playback configuration uses direct arguments.")]
    fn video_player(
        player: prism::hardware::Player, size: (u32, u32), badge: PlaybackBadge,
        playing: bool, position: u64, duration: u64, progress: f32,
        action: Box<dyn PlaybackCallback>,
    ) -> VideoView;
    fn camera_view(disabled: bool, capture: Box<dyn Callback>) -> CameraView;
    fn message_group(ctx: &mut Context, messages: Vec<MessageView>, group: bool, room: bool) -> MessageGroups;
    fn typing_panel(names: Watch<Vec<Option<String>>>) -> Box<dyn Drawable>;
}

#[derive(Debug, Clone)]
pub struct HeaderIcon {
    pub icon: Icons,
    pub action: crate::Action,
    pub badge: Watch<bool>,
}

#[derive(Debug, Clone)]
pub enum Header {
    Stack {title: String, icon: Option<HeaderIcon>},
    End {title: String},
    Home {title: String, icon: Option<HeaderIcon>},
    Leading {title: String, icon: Option<HeaderIcon>},
    Messaging {
        title: String, profiles: Vec<ProfileView>, avatar: Option<AvatarContent>,
        steps: usize, info: Option<Box<dyn Callback>>,
    },
}

impl Header {
    pub fn for_page(mut self, is_root: bool, end: bool, steps: usize) -> Header {
        if let Header::Messaging {steps: count, ..} = &mut self {*count = steps;}
        match self {
            Header::Stack {title, icon} if is_root => Header::Home {title, icon},
            Header::End {title} if is_root => Header::Home {title, icon: None},
            Header::Stack {title, ..} if end => Header::End {title},
            header => header,
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Header::Stack {title, ..} | Header::End {title} | Header::Home {title, ..}
            | Header::Leading {title, ..} | Header::Messaging {title, ..} => title,
        }
    }

    pub fn stack(title: &str, icon: Option<HeaderIcon>) -> Self {
        Header::Stack {title: title.into(), icon}
    }
    pub fn stack_end(title: &str) -> Self {Header::End {title: title.into()}}
    pub fn home(title: &str, icon: Option<HeaderIcon>) -> Self {
        Header::Home {title: title.into(), icon}
    }
    pub fn home_leading(title: &str, icon: Option<HeaderIcon>) -> Self {
        Header::Leading {title: title.into(), icon}
    }
    pub fn messaging(title: String, profiles: Vec<ProfileView>, avatar: Option<AvatarContent>, steps: usize, info: Option<Box<dyn Callback>>) -> Self {
        Header::Messaging {title, profiles, avatar, steps, info}
    }
}

#[derive(Debug, Clone)]
pub enum Bumper {
    Default,
    Custom {label: String, action: crate::Action, secondary: Option<(String, crate::Action)>},
    Done,
    None,
    Stack {
        label: Option<String>, action: Box<dyn Callback>,
        secondary: Option<(String, Box<dyn Callback>)>,
    },
    End {steps: Option<usize>},
    Home {first: Option<(String, Box<dyn Callback>)>, second: Option<(String, Box<dyn Callback>)>},
    Alert {notice: String, action: Option<(String, Box<dyn Callback>)>},
    Input {
        placeholder: String, on_send: Box<dyn SendFn>, valid: Box<dyn ValidFn>, attachments: bool,
    },
}

impl Bumper {
    pub fn resolve(&self, is_root: bool, next: Option<crate::NavFn>, flow_len: usize) -> Option<Bumper> {
        match self.clone() {
            Bumper::Custom { label, action, secondary } => {
                let on_click = match next {
                    Some(next) => Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (action.clone().get())(ctx, theme);
                        (next.borrow_mut())(ctx, theme);
                    }) as Box<dyn Callback>,
                    None => Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (action.clone().get())(ctx, theme)
                    }) as Box<dyn Callback>,
                };
                let secondary = secondary.map(|(label, action)| {
                    (
                        crate::ActionItem::format_label(&label),
                        Box::new(move |ctx: &mut Context, theme: &Theme| {
                            (action.clone().get())(ctx, theme);
                            if !is_root {ctx.emit(ptsd::navigation::NavigationEvent::Pop);}
                        }) as Box<dyn Callback>,
                    )
                });
                Some(Bumper::stack(Some(&crate::ActionItem::format_label(&label)), on_click, secondary))
            }
            Bumper::Default => match next {
                Some(next) => Some(Bumper::stack(None,
                    Box::new(move |ctx: &mut Context, theme: &Theme| {
                        (next.borrow_mut())(ctx, theme);
                    }), None)),
                None => {
                    Some(Bumper::stack_end(Some(flow_len)))
                }
            },
            Bumper::Done => {
                Some(Bumper::stack_end(Some(flow_len)))
            }
            Bumper::None => None,
            footer => Some(footer),
        }
    }

    pub fn custom(label: &str, action: crate::Action) -> Self {
        Bumper::Custom { label: label.to_string(), action, secondary: None }
    }

    pub fn double(l1: &str, a1: crate::Action, l2: &str, a2: crate::Action) -> Self {
        Bumper::Custom { label: l1.to_string(), action: a1, secondary: Some((l2.to_string(), a2)) }
    }

    pub fn stack(label: Option<&str>, action: Box<dyn Callback>, secondary: Option<(String, Box<dyn Callback>)>) -> Self {
        Bumper::Stack {label: label.map(str::to_owned), action, secondary}
    }
    pub fn stack_end(steps: Option<usize>) -> Self {Bumper::End {steps}}
    pub fn home(first: Option<(String, Box<dyn Callback>)>, second: Option<(String, Box<dyn Callback>)>) -> Self {
        Bumper::Home {first, second}
    }
    pub fn alert(notice: &str) -> Self {Bumper::Alert {notice: notice.into(), action: None}}
    pub fn input(placeholder: &str, on_send: impl SendFn, valid: impl ValidFn) -> Self {
        Bumper::Input {
            placeholder: placeholder.into(), on_send: Box::new(on_send), valid: Box::new(valid),
            attachments: true,
        }
    }
    pub fn text_input(placeholder: &str, on_send: impl SendFn, valid: impl ValidFn) -> Self {
        Bumper::Input {
            placeholder: placeholder.into(), on_send: Box::new(on_send), valid: Box::new(valid),
            attachments: false,
        }
    }
}
