use prism::drawable::Component;
use prism::events::{ChildEvent, DynEvent, Event, OnChange, OnEvent, on_change, on_event};
use prism::hardware::{Image, Picked};
use ptsd::layout::Stack;
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::{fmt, path::Path};

use crate::design_system::{
    AvatarContent, AvatarIconStyle, AvatarView, Context, FormEvent, Icons, Theme,
};
use crate::items::Action;
use crate::{Bumper, Display, Flow, InputControl, ListItem, Offset, Page, PageType, State};

#[derive(Debug, Clone)]
pub enum AvatarEvent {Pick(Uuid), Upload(Uuid), Set(Uuid, AvatarContent)}
impl Event for AvatarEvent {
    fn pass(&self, _: &mut Context, children: &mut [ChildEvent<'_, Self>]) {
        for child in children {*child.event = Some(self.clone());}
    }
}

#[derive(Debug, Clone)]
pub enum AvatarPurpose {
    None,
    Custom { icon: Icons, style: AvatarIconStyle },
}

impl AvatarPurpose {
    pub fn new(icon: Icons, style: AvatarIconStyle) -> Self {AvatarPurpose::Custom { icon, style }}
}

#[derive(Clone, Component)]
pub struct AvatarInput {
    layout: Stack,
    avatar: AvatarView,
    #[skip]
    id: Uuid,
    #[skip]
    picked: Option<Picked<Image>>,
    #[skip]
    form: Option<Uuid>,
    #[skip]
    theme: Theme,
}

impl AvatarInput {
    pub fn options(theme: &Theme) -> Vec<String> {
        let mut images: Vec<_> = theme.image_names().into_iter()
            .filter(|name| name.starts_with("avatars/")).collect();
        images.sort_unstable();
        images
    }

    pub fn new(theme: &Theme, id: Uuid, content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>, action: Option<Action>) -> AvatarInput {
        let on_click = action.map(|action| action.get());
        AvatarInput {
            layout: Stack::default(), avatar: theme.avatar_input(content, flair, on_click), id,
            picked: None, form: None, theme: theme.clone(),
        }
    }
    pub fn content(&self) -> &AvatarContent {self.avatar.content()}

    pub fn picker(theme: &Theme, id: Uuid) -> Flow {
        let items = AvatarInput::options(theme).iter().filter_map(|asset| {
            let content = AvatarContent::image(theme.image(asset)?);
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
            Some(ListItem::avatar(content, &label, "", None, Some(action), false, None))
        }).collect();
        let upload = Action::custom(move |ctx: &mut Context, _: &Theme| {
            ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                ctx.emit(AvatarEvent::Upload(id));
            }));
        });
        Flow::new(vec![Page::Static(Box::new(PageType::display(
            "Profile photo", vec![Display::list(None, items, None)], None,
            Bumper::custom("Upload photo", upload), Offset::Start,
        )))])
    }
}

impl fmt::Debug for AvatarInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AvatarInput").field("avatar", &self.avatar).finish()
    }
}

#[on_event]
impl OnEvent<AvatarEvent> for AvatarInput {
    fn on(&mut self, ctx: &mut Context, event: AvatarEvent) -> Vec<Box<dyn DynEvent>> {
        match event {
            AvatarEvent::Pick(id) if id == self.id => {
                if AvatarInput::options(&self.theme).is_empty() {
                    self.picked = Some(ctx.hardware.pick::<Image>());
                } else {
                    AvatarInput::picker(&self.theme, id).build(ctx, &self.theme)(ctx, &self.theme);
                }
            }
            AvatarEvent::Upload(id) if id == self.id => self.picked = Some(ctx.hardware.pick::<Image>()),
            AvatarEvent::Set(id, content) if id == self.id => {
                self.picked = None;
                self.avatar.set_content(content);
                if let Some(form) = self.form {ctx.emit(FormEvent::Refresh(form));}
            }
            _ => return prism::events![event],
        }
        vec![]
    }
}

#[on_change(async {
    match &mut self.picked {
        Some(picked) => picked.next().await,
        None => std::future::pending().await,
    }
})]
impl OnChange<prism::hardware::PickResult<Image>> for AvatarInput {
    fn on_change(&mut self, ctx: &mut Context, result: prism::hardware::PickResult<Image>) {
        self.picked = None;
        if let Ok(image) = result {
            self.avatar.set_content(AvatarContent::image(image));
            if let Some(form) = self.form {ctx.emit(FormEvent::Refresh(form));}
        }
    }
}

#[on_event]
impl OnEvent<FormEvent> for AvatarInput {
    fn on(&mut self, _ctx: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if let FormEvent::Bind(id) = event {self.form = Some(id);}
        prism::events![event]
    }
}

impl InputControl for AvatarInput {
    fn state(&self) -> State {State::Avatar(self.content().clone())}
}
