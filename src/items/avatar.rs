use prism::events::{ChildEvent, DynEvent, Event};
use prism::hardware::{Image, Picked};
use ptsd::navigation::NavigationEvent;
use uuid::Uuid;

use std::{fmt, path::Path};

use crate::design_system::{
    AvatarContent, AvatarIconStyle, AvatarView, Context, FormEvent, Icons, Theme,
};
use crate::items::Action;
use crate::{Bumper, Display, Flow, ListItem, Offset, Page, PageType, State};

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

#[derive(Clone)]
pub struct AvatarInput {
    avatar: AvatarView,
    id: Uuid,
    picked: Option<Picked<Image>>,
    form: Option<Uuid>,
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
        AvatarInput {
            avatar: theme.avatar_input(content, flair, action.map(|action| action.get())), id,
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
        Flow::new(vec![Page::Static(Box::new(PageType::display(
            "Profile photo", vec![Display::list(None, items, None)], None,
            Bumper::custom("Upload photo", Action::custom(move |ctx: &mut Context, _: &Theme| {
                ctx.emit(NavigationEvent::reset_with_fn(move |ctx: &mut Context| {
                    ctx.emit(AvatarEvent::Upload(id));
                }));
            })), Offset::Start,
        )))])
    }
}

impl fmt::Debug for AvatarInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AvatarInput").field("avatar", &self.avatar).finish()
    }

}

impl AvatarInput {
    pub fn on_avatar_event(&mut self, ctx: &mut Context, event: AvatarEvent) -> Vec<Box<dyn DynEvent>> {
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

    pub fn on_picked_changed(&mut self, ctx: &mut Context, result: prism::hardware::PickResult<Image>) {
        self.picked = None;
        if let Ok(image) = result {
            self.avatar.set_content(AvatarContent::image(image));
            if let Some(form) = self.form {ctx.emit(FormEvent::Refresh(form));}
        }
    }

    pub fn on_form_event(&mut self, _ctx: &mut Context, event: FormEvent) -> Vec<Box<dyn DynEvent>> {
        if let FormEvent::Bind(id) = event {self.form = Some(id);}
        prism::events![event]
    }
}

impl crate::Controller for AvatarInput {
    fn view(&self) -> &dyn prism::drawable::Drawable {self.avatar.view()}
    fn view_mut(&mut self) -> &mut dyn prism::drawable::Drawable {self.avatar.view_mut()}
    fn dispatch(&mut self, ctx: &mut Context, event: Box<dyn DynEvent>) -> Vec<Box<dyn DynEvent>> {
        if let Some(value) = event.downcast_ref::<AvatarEvent>() {return self.on_avatar_event(ctx, value.clone());}
        if let Some(value) = event.downcast_ref::<FormEvent>() {return self.on_form_event(ctx, value.clone());}
        vec![event]
    }
    fn input_state(&self) -> Option<State> {Some(State::Avatar(self.content().clone()))}
    fn changed(&mut self) -> prism::events::ListenFuture<'_, dyn crate::Controller> {
        let mut waits: Vec<prism::events::ListenFuture<'_, dyn crate::Controller>> = vec![];
        let source = &mut self.picked;
        waits.push(Box::pin(async move {
            let update = (async {
                match source {
                    Some(picked) => picked.next().await,
                    None => std::future::pending().await,
                }
            }).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                target.downcast_mut::<AvatarInput>().unwrap().on_picked_changed(ctx, update);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        let view = self.avatar.view_mut();
        waits.push(Box::pin(async move {
            let callback = prism::drawable::Drawable::changed(view).await;
            Box::new(move |target: &mut dyn crate::Controller, ctx: &mut Context| {
                callback(target.view_mut().as_any_mut(), ctx);
            }) as prism::events::ListenCallback<dyn crate::Controller>
        }));
        Box::pin(prism::events::ChangeHandler::select(waits))
    }
}
