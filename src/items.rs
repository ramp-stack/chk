use prism::Context;
use prism::air::Name;
use prism::drawable::Drawable;
use ptsd::content::{ContentBuilder, ContentChildren};
use ptsd::layout::{Column, Offset, Padding, Size};
use ptsd::selection::{SelectionChange, SelectionEvent, SelectorItem};
use uuid::Uuid;

use std::ops::Range;

use crate::blocking::Block;
use crate::design_system::{Callback, Color, Icons, ListItemView, Theme};
use crate::{ContactInvitations, FormComplete, FormSubmit, FormValues};
use crate::profiles::Profile;
pub use crate::design_system::{AvatarContent, AvatarIconStyle, Number, Value};

mod action;
pub use action::*;
mod avatar;
pub use avatar::*;
mod display;
pub use display::*;
mod input;
pub use input::*;

/// A labeled value shared by tables and enumerated choices.
#[derive(Debug, Clone, PartialEq)]
pub struct ValueItem {
    pub title: String,
    pub data: String,
}
impl ValueItem {
    pub fn new(title: &str, data: &str) -> Self {
        ValueItem { title: title.to_string(), data: data.to_string() }
    }

    pub fn collection(ctx: &mut Context, theme: &Theme, items: Vec<ValueItem>) -> ContentChildren {
        let items = items.into_iter().map(|item| {
            let theme = theme.clone();
            let build: Box<dyn ContentBuilder> = Box::new(move |_: &mut Context, _: Range<usize>| {
                vec![theme.table_row(&item.title, &item.data)]
            });
            (1, vec![], Some(build))
        }).collect();
        ContentChildren::deferred(ctx, Offset::Start, items, Column::center(0.0))
    }
}

/// Page content keeps editable controls and presentation explicitly distinct.
#[derive(Debug, Clone)]
pub enum Item {
    Input(Input),
    Display(Display),
}

impl Item {
    pub fn collection(ctx: &mut Context, theme: &Theme, items: Vec<Item>, offset: Offset) -> ContentChildren {
        let focused = items.iter().position(|item| matches!(item, Item::Input(Input::Number {..})));
        let items = items.into_iter().enumerate().map(|(index, item)| {
            let display = match item {
                Item::Input(input) => return (
                    1, input.build(theme, ctx.window.is_mobile, focused == Some(index), None), None,
                ),
                Item::Display(display) => display,
            };
            let weight = display.weight();
            let theme = theme.clone();
            let build: Box<dyn ContentBuilder> = Box::new(move |ctx: &mut Context, range: Range<usize>| {
                display.build_range(ctx, &theme, range)
            });
            (weight, vec![], Some(build))
        }).collect();
        let layout = Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None);
        ContentChildren::deferred(ctx, offset, items, layout)
    }

    pub fn build(&self, ctx: &mut Context, theme: &Theme) -> Vec<Box<dyn Drawable>> {
        match self {
            Item::Input(input) => input.build(theme, ctx.window.is_mobile, true, None),
            Item::Display(display) => display.build(ctx, theme),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ListItem {
    pub avatar: Option<AvatarContent>,
    pub title: String,
    pub subtitle: String,
    pub secondary: Option<String>,
    pub action: Option<Action>,
    pub badge: bool,
    pub flair: Option<(Icons, Color)>,
}

impl PartialEq for ListItem {
    fn eq(&self, other: &Self) -> bool {
        self.avatar == other.avatar
            && self.title == other.title
            && self.subtitle == other.subtitle
            && self.secondary == other.secondary
            && self.badge == other.badge
            && self.flair == other.flair
    }
}

impl ListItem {
    pub fn plain(title: &str, subtitle: &str, secondary: Option<&str>, action: Option<Action>, badge: bool, flair: Option<(Icons, Color)>) -> Self {
        ListItem {
            avatar: None, title: title.to_string(), subtitle: subtitle.to_string(),
            secondary: secondary.map(|s| s.to_string()), action, badge, flair,
        }
    }

    pub fn avatar(
        avatar: AvatarContent, title: &str, subtitle: &str, secondary: Option<&str>,
        action: Option<Action>, badge: bool, flair: Option<(Icons, Color)>,
    ) -> Self {
        ListItem {
            avatar: Some(avatar), title: title.to_string(), subtitle: subtitle.to_string(),
            secondary: secondary.map(|s| s.to_string()), action, badge, flair,
        }
    }

    pub fn build(&self, theme: &Theme) -> ListItemView {theme.list_item(self)}

    pub fn collection(ctx: &mut Context, theme: &Theme, items: Vec<ListItem>) -> ContentChildren {
        let items = items.into_iter().map(|item| {
            let theme = theme.clone();
            let build: Box<dyn ContentBuilder> = Box::new(move |_: &mut Context, _: Range<usize>| {
                vec![item.build(&theme)]
            });
            (1, vec![], Some(build))
        }).collect();
        ContentChildren::deferred(ctx, Offset::Start, items, Column::start(0.0))
    }

    pub fn recipient(ctx: &mut Context, theme: &Theme, profile: &Profile) -> Option<Self> {
        let profile = profile.visible(ctx);
        let name = profile.name?;
        if Block::am_i_blocked(ctx, name) {return None;}
        let blocked = Block::did_i_block(ctx, name);
        let subtitle = if blocked { "You blocked this user".to_string() } else { profile.name() };
        let title = if name == ctx.air.me() {
            format!("{} (You)", profile.username)
        } else {profile.username.clone()};
        Some(ListItem {
            avatar: Some(profile.avatar.clone()), title, subtitle, secondary: None, action: None,
            badge: false,
            flair: blocked.then(|| (Icons::Block, theme.colors().get(ptsd::Status::Danger))),
        })
    }

    pub fn profile_row(profile: &Profile, me: Name) -> Option<(ListItem, String)> {
        let name = profile.name?;
        let username = if name == me {
            format!("{} (You)", profile.username)
        } else {profile.username.clone()};
        Some((
            ListItem {
                avatar: Some(profile.avatar.clone()), title: username, subtitle: profile.name(),
                secondary: None, action: None, badge: false, flair: None,
            },
            name.to_string(),
        ))
    }
}

impl From<ListItem> for SelectorItem {
    fn from(item: ListItem) -> SelectorItem {
        SelectorItem {
            title: item.title, subtitle: item.subtitle, avatar: item.avatar,
            secondary: item.secondary, badge: item.badge, flair: item.flair,
        }
    }
}

/// Data for a selectable list. Clones refer to the same input.
#[derive(Clone, Debug)]
pub struct Selector {
    pub id: Uuid,
    pub label: String,
    pub items: Vec<(SelectorItem, String)>,
    pub selected: Vec<String>,
    pub limit: usize,
    pub actions: Vec<FormAction>,
    pub chip_subtitles: bool,
    pub sort_by_title: bool,
}

impl PartialEq for Selector {
    fn eq(&self, other: &Self) -> bool {self.id == other.id}
}

impl Selector {
    pub fn new<I: Into<SelectorItem>>(
        id: Uuid, label: &str, items: Vec<(I, String)>, limit: usize,
        actions: Vec<FormAction>, chip_subtitles: bool, sort_by_title: bool,
    ) -> Selector {
        Selector {
            id, label: label.into(),
            items: items.into_iter().map(|(item, key)| (item.into(), key)).collect(),
            selected: vec![], limit, actions, chip_subtitles, sort_by_title,
        }
    }

    #[allow(clippy::too_many_arguments, reason = "Selector settings are supplied directly at construction.")]
    pub fn with_preset<I: Into<SelectorItem>>(
        id: Uuid, label: &str, items: Vec<(I, String)>, selected: Vec<String>, limit: usize,
        actions: Vec<FormAction>, chip_subtitles: bool, sort_by_title: bool,
    ) -> Selector {
        Selector {
            id, label: label.into(),
            items: items.into_iter().map(|(item, key)| (item.into(), key)).collect(),
            selected, limit, actions, chip_subtitles, sort_by_title,
        }
    }

    pub fn contact_submit(
        selector_id: Uuid, invitations: &ContactInvitations, theme: &Theme,
        excluded: Vec<Name>, field: &FormItem,
    ) -> Box<dyn FormSubmit> {
        let Input::Text {id: input_id, ..} = &field.input else {panic!("Contact input must be text");};
        let input_id = *input_id;
        let field = field.clone();
        let invitations = invitations.clone();
        let theme = theme.clone();
        Box::new(move |ctx: &mut Context, values: &FormValues| {
            let value = values.text(&field).unwrap_or_default();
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
            let profile = profile.pending();
            let Some(row) = ListItem::recipient(ctx, &theme, &profile) else {
                return FormComplete::Continue;
            };
            FormComplete::Reset(Selector::select(selector_id, row, name.to_string()))
        })
    }

    /// Add or update a row and select it without deselecting an existing choice.
    pub fn select(id: Uuid, item: impl Into<SelectorItem>, key: impl Into<String>) -> Box<dyn Callback> {
        let event = SelectionEvent(id, SelectionChange::Select(item.into(), key.into()));
        Box::new(move |ctx: &mut Context, _: &Theme| ctx.emit(event.clone()))
    }
}
