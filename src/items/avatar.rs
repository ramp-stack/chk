use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::path::Path;

pub use ptsd::avatar::AvatarEvent;
use crate::{Action, AvatarContent, AvatarIconStyle, Bumper, Context, Display, Flow, Icons, ListItem, Offset, Page, Theme};

#[derive(Debug, Clone)]
pub enum AvatarPurpose {
    None,
    Custom {icon: Icons, style: AvatarIconStyle},
}
impl AvatarPurpose {
    pub fn new(icon: Icons, style: AvatarIconStyle) -> Self {AvatarPurpose::Custom {icon, style}}
}

impl Flow {
    pub fn avatar_picker(theme: &Theme, id: Uuid) -> Flow {
        let mut images: Vec<_> = theme.image_names().into_iter()
            .filter(|name| name.starts_with("avatars/")).collect();
        images.sort_unstable();
        let items = images.iter().map(|asset| {
            let content = AvatarContent::image(theme.image(asset).unwrap());
            let label = Path::new(asset).file_name().unwrap().to_str().unwrap()
                .split(|c: char| matches!(c, '-' | '_' | '.') || c.is_whitespace())
                .filter(|word| !word.is_empty()).map(|word| {
                    let mut characters = word.chars();
                    characters.next().unwrap().to_uppercase().chain(characters).collect::<String>()
                }).collect::<Vec<_>>().join(" ");
            let selected = content.clone();
            let action = Action::custom(move |ctx: &mut Context, _: &Theme| {
                let selected = selected.clone();
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    ctx.emit(AvatarEvent::Set(id, selected.clone()));
                }));
            });
            ListItem::avatar(content, &label, "", None, Some(action), false, None)
        }).collect();
        Flow(vec![Page::display(
            "Profile photo", vec![Display::list(None, items, None)], None,
            Bumper::custom("Upload photo", Action::custom(move |ctx: &mut Context, _: &Theme| {
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    ctx.emit(AvatarEvent::Upload(id));
                }));
            })), Offset::Start,
        )])
    }
}
