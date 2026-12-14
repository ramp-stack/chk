use prism::Context;
use prism::drawable::Drawable;
use ptsd::content::{ContentBuilder, ContentChildren, ContentEntry};
use ptsd::layout::{Column, Offset, Padding, Size};
use ptsd::selection::SelectorItem;
pub use ptsd::avatar::AvatarEvent;

use std::ops::Range;

use crate::blocking::Block;
use crate::design_system::{Color, Icons, Theme};
use crate::profile::Profile;
pub use crate::design_system::{AvatarContent, AvatarIconStyle, Number, Watch};

mod action;
pub use action::*;
mod display;
pub use display::*;
mod input;
pub use input::*;

#[derive(Debug, Clone)]
pub enum Item {
    Input(Input),
    Display(Display),
}

impl Item {
    pub fn collection(ctx: &mut Context, theme: &Theme, items: Vec<Item>, offset: Offset) -> ContentChildren {
        let focused = items.iter().position(|item| matches!(item, Item::Input(Input::Number {..})));
        let items = items.into_iter().enumerate().map(|(index, item)| -> ContentEntry {
            match item {
                Item::Input(input) => (
                    1, input.build(theme, ctx.window.is_mobile, focused == Some(index), None), None,
                ),
                Item::Display(display) => {
                    let theme = theme.clone();
                    (display.weight(), vec![], Some(Box::new(
                        move |ctx: &mut Context, range: Range<usize>| {
                            display.build_range(ctx, &theme, range)
                        },
                    )))
                }
            }
        }).collect();
        ContentChildren::deferred(ctx, offset, items,
            Column::new(24.0, Offset::Center, Size::Fit, Padding::default(), None))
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
    pub content: SelectorItem,
    pub action: Option<Action>,
}

impl PartialEq for ListItem {
    fn eq(&self, other: &Self) -> bool {self.content == other.content}
}

impl ListItem {
    pub fn plain(title: &str, subtitle: &str, secondary: Option<&str>, action: Option<Action>, badge: bool, flair: Option<(Icons, Color)>) -> Self {
        ListItem {
            content: SelectorItem {
                avatar: None,
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                secondary: secondary.map(|s| s.to_string()),
                badge,
                flair,
            },
            action,
        }
    }

    pub fn avatar(
        avatar: AvatarContent, title: &str, subtitle: &str, secondary: Option<&str>,
        action: Option<Action>, badge: bool, flair: Option<(Icons, Color)>,
    ) -> Self {
        ListItem {
            content: SelectorItem {
                avatar: Some(avatar),
                title: title.to_string(),
                subtitle: subtitle.to_string(),
                secondary: secondary.map(|s| s.to_string()),
                badge,
                flair,
            },
            action,
        }
    }

    pub fn collection(ctx: &mut Context, theme: &Theme, items: Vec<ListItem>) -> ContentChildren {
        ContentChildren::deferred(ctx, Offset::Start, items.into_iter().map(|item| {
            let theme = theme.clone();
            let build: Box<dyn ContentBuilder> = Box::new(move |_: &mut Context, _: Range<usize>| {
                vec![theme.list_item(&item)]
            });
            (1, vec![], Some(build))
        }).collect(), Column::start(0.0))
    }

    pub fn recipient(ctx: &mut Context, theme: &Theme, profile: &Profile) -> Option<Self> {
        let profile = profile.visible(ctx);
        let name = profile.name;
        if Block::am_i_blocked(ctx, name) {return None;}
        let blocked = Block::did_i_block(ctx, name);
        Some(ListItem {
            content: SelectorItem {
                avatar: Some(profile.avatar.clone()),
                title: if name == ctx.air.me() {
                    format!("{} (You)", profile.username)
                } else {profile.username.clone()},
                subtitle: if blocked {"You blocked this user".into()} else {profile.name()},
                secondary: None,
                badge: false,
                flair: blocked.then(|| (Icons::Block, theme.colors().get(ptsd::Status::Danger))),
            },
            action: None,
        })
    }

}

impl From<ListItem> for SelectorItem {
    fn from(item: ListItem) -> SelectorItem {item.content}
}
