//! Pelican's CHK adapter, using only the public APIs of both crates.
//! This file can also live in an app or adapter crate: select its `PelicanUi` as
//! `App::DesignSystem` and depend on CHK without its built-in `pelican_ui` feature.

use chk::design_system::*;
use chk::{DesignSystem, Control, NumberVariant, State};
use prism::drawable::{Drawable, LayoutTree, Instruction, Rect, Svg, text::Align};
use prism::events::{DynEvent, ListenFuture, ListenCallback};
use ptsd::display::Bin;
use ptsd::layout::{Offset, Padding, Size, Stack};
use ptsd::utils::TitleSubtitle;
use uuid::Uuid;
use ::pelican_ui::{Callback as NativeCallback, theme::Theme as NativeTheme};
use ::pelican_ui::components::{
    self as native, TextInput, RadioSelector, NumericalInput, SelectionInput,
    QRCodeScanner, Keypad, Icon, Alert, AspectRatioImage, DataItem, QRCode,
};
use ::pelican_ui::components::avatar::{Avatar, AvatarSize};
use ::pelican_ui::components::text::{Text, TextStyle as NativeTextStyle};
use ::pelican_ui::components::button::{ActionData, QuickActions, IconButtonGroup};
use ::pelican_ui::components::list_item::{ListItem as NativeListItem, ListItemInfoLeft, ListItemSection};
use ::pelican_ui::interface::general::{
    Page as NativePage, Header as NativeHeader, Bumper as NativeFooter, Interface,
};
use ::pelican_ui::interface::navigation::RootInfo as NativeRoot;

use std::{any::Any, future::Future, pin::Pin};

/// Owns the native theme or widget so its CHK trait implementations also work in external crates.
#[derive(Debug, Clone)]
pub struct PelicanUi<T = NativeTheme> {
    inner: T,
}

impl PelicanUi {
    pub fn branded(config: chk::ChkTheme, assets: Assets, icons: Vec<(Icons, Svg)>, wordmark_width: f32) -> Self {
        let (color, dark) = match config {
            chk::ChkTheme::Dark(color) => (color, Some(true)),
            chk::ChkTheme::Light(color) => (color, Some(false)),
            chk::ChkTheme::Auto(color) => (color, None),
        };
        PelicanUi {inner: NativeTheme::branded(&assets.inner, color, dark, icons, wordmark_width)}
    }

    pub fn native_theme(&self) -> &NativeTheme {&self.inner}

    pub fn callback(mut action: Box<dyn Callback>, theme: &Theme) -> Box<dyn NativeCallback> {
        let theme = theme.clone();
        Box::new(move |ctx: &mut Context, _: &NativeTheme| action(ctx, &theme))
    }

    pub fn action(action: chk::ActionPresentation, theme: &Theme) -> ActionData {
        ActionData {
            label: action.label, active: action.active, icon: action.icon,
            on_click: PelicanUi::callback(action.on_click, theme),
        }
    }

    pub fn profile(profile: ProfileView) -> native::Profile {
        native::Profile {name: profile.name, username: profile.username, pfp: profile.pfp}
    }

    pub fn header(&self, header: Header, theme: &Theme) -> NativeHeader {
        let native = &self.inner;
        let action = |(icon, action): (_, Box<dyn Callback>)| (icon, PelicanUi::callback(action, theme));
        match header {
            Header::Stack {title, action: callback, badge} => {
                NativeHeader::stack_with_badge(native, &title, callback.map(action), badge)
            }
            Header::End {title} => NativeHeader::stack_end(native, &title),
            Header::Home {title, action: callback, badge} => {
                NativeHeader::home_with_badge(native, &title, callback.map(action), badge)
            }
            Header::Leading {title, action: callback, badge} => {
                NativeHeader::home_leading_with_badge(native, &title, callback.map(action), badge)
            }
            Header::Messaging {title, profiles, avatar, steps, info} => {
                NativeHeader::messaging_with_avatar(
                    native, title, profiles.into_iter().map(PelicanUi::profile).collect(), avatar, steps,
                    info.map(|action| PelicanUi::callback(action, theme)),
                )
            }
        }
    }

    pub fn footer(&self, footer: Footer, theme: &Theme, disabled: bool) -> NativeFooter {
        let native = &self.inner;
        let action = |(label, action): (_, Box<dyn Callback>)| {
            (label, PelicanUi::callback(action, theme))
        };
        match footer {
            Footer::Stack {label, action: callback, secondary} => {
                NativeFooter::stack(
                    native, label.as_deref(), PelicanUi::callback(callback, theme),
                    secondary.map(action), disabled,
                )
            }
            Footer::End {steps} => NativeFooter::stack_end(native, steps),
            Footer::Home {first, second} => {
                NativeFooter::home(native, first.map(action), second.map(action), disabled)
            }
            Footer::Alert {notice, action: link} => NativeFooter::alert(
                native, &notice, link.map(|(label, callback)| ActionData {
                    label, active: None, icon: Icons::Info,
                    on_click: PelicanUi::callback(callback, theme),
                }),
            ),
            Footer::Input {placeholder, mut on_send, valid, attachments} => {
                let on_submit = move |ctx: &mut Context, value: &mut String| on_send(ctx, value);
                let valid = PelicanUi {inner: valid};
                if attachments {NativeFooter::input(native, &placeholder, on_submit, valid)}
                else {NativeFooter::text_input(native, &placeholder, on_submit, valid)}
            }
        }
    }

    pub fn native_list_item(&self, item: &chk::ListItem, theme: &Theme) -> NativeListItem {
        let native = &self.inner;
        NativeListItem::new(
            native,
            item.avatar.clone().map(|content| Avatar::new(native, content, None, AvatarSize::Md, None)),
            ListItemInfoLeft {
                title: TitleSubtitle::new(&item.title, Some(&item.subtitle)),
                description: None, flair: item.flair, badge: item.badge,
            },
            item.secondary.as_ref().map(|value| TitleSubtitle::new(value, Some("Details"))),
            None, item.action.is_some().then_some(Icons::Forward),
            PelicanUi::callback(item.action.as_ref().unwrap_or(&chk::Action::None).get(), theme),
        )
    }

    pub fn playback_callback(mut callback: Box<dyn PlaybackCallback>) -> Box<dyn native::PlaybackCallback> {
        Box::new(move |ctx: &mut Context, action: PlaybackAction| callback(ctx, action))
    }

}

impl<T: Drawable + Clone> Drawable for PelicanUi<T> {
    fn request_width(&mut self) -> (f32, f32) {self.inner.request_width()}
    fn request_height(&mut self, width: f32) -> (f32, f32) {self.inner.request_height(width)}
    fn layout(&mut self, size: (f32, f32)) -> LayoutTree {self.inner.layout(size)}
    fn draw(&self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) -> Vec<Instruction> {
        self.inner.draw(layout, offset, bound)
    }
    fn viewport(&mut self, layout: &LayoutTree, offset: (f32, f32), bound: Rect) {
        self.inner.viewport(layout, offset, bound);
    }
    fn retain(&mut self, ctx: &mut Context, old: &dyn Drawable) {
        if let Some(old) = old.downcast_ref::<PelicanUi<T>>() {self.inner.retain(ctx, &old.inner);}
    }
    fn event(&mut self, ctx: &mut Context, layout: &LayoutTree, event: Box<dyn DynEvent>) {
        self.inner.event(ctx, layout, event);
    }
    fn changed(&mut self) -> ListenFuture<'_> {
        Box::pin(async move {
            let callback = self.inner.changed().await;
            Box::new(move |target: &mut dyn Any, ctx: &mut Context| {
                let target = target.downcast_mut::<PelicanUi<T>>().unwrap();
                callback(&mut target.inner, ctx);
            }) as ListenCallback
        })
    }
}

impl DesignSystem for PelicanUi {
    fn new(config: chk::ChkTheme, assets: Assets) -> Self {
        Self {
            inner: match config {
                chk::ChkTheme::Dark(color) => NativeTheme::dark(&assets.inner, color),
                chk::ChkTheme::Light(color) => NativeTheme::light(&assets.inner, color),
                chk::ChkTheme::Auto(color) => NativeTheme::from(&assets.inner, color),
            },
        }
    }
    fn colors(&self) -> &ptsd::ColorResources {self.inner.colors()}
    fn image(&self, name: &str) -> Option<prism::hardware::Image> {
        self.inner.brand().images.get(name).cloned()
    }
    fn image_names(&self) -> Vec<String> {self.inner.brand().images.keys().cloned().collect()}
    fn with_image(&self, name: &str, image: prism::hardware::Image) -> Box<dyn DesignSystem> {
        let mut theme = self.inner.clone();
        theme.brand_mut().images.insert(name.into(), image);
        Box::new(Self {inner: theme})
    }
    fn fonts(&self) -> &ptsd::FontResources {self.inner.fonts()}
    fn page(&self, theme: &Theme, header: Header, content: Content, footer: Option<Footer>, disabled: bool, edge_to_edge: bool) -> Box<dyn chk::PageSurface> {
        let header = self.header(header, theme);
        let footer = footer.map(|footer| self.footer(footer, theme, disabled));
        Box::new(PelicanUi {
            inner: if edge_to_edge {NativePage::edge_to_edge(header, content, footer)}
                else {NativePage::new(header, content, footer)},
        })
    }
    fn interface(&self, _: &Theme, ctx: &mut Context, roots: Vec<chk::RootInfo>, keyboard: Option<Box<dyn Drawable>>) -> Box<dyn Drawable> {
        let roots = roots.into_iter().map(|root| match root.icon {
            chk::RootIcon::Icon(icon) => NativeRoot::icon(icon, &root.label, root.page, root.badge),
            chk::RootIcon::Avatar(avatar) => NativeRoot::avatar(avatar, &root.label, root.page, root.badge),
        }).collect();
        Box::new(Interface::new(ctx, &self.inner, roots, keyboard))
    }
    fn slider_input(&self, _: &Theme, start: f32, label: Option<&str>, description: Option<&str>) -> Control {
        Control::new(PelicanUi {
            inner: native::Slider::new(
                &self.inner, start, label, description, |_: &mut Context, _: &NativeTheme, _: f32| {},
            ),
        })
    }
    fn text_input(&self, _: &Theme, id: Uuid, preset: Option<&str>, label: Option<&str>, placeholder: &str) -> Control {
        Control::new(PelicanUi {
            // Form fields keep their full height; the surrounding page owns scrolling.
            inner: Bin(
                Stack::new(
                    Offset::Start, Offset::Start, Size::Fit,
                    Size::custom(|heights| (heights[0].1, heights[0].1)), Padding::default(),
                ),
                TextInput::new(&self.inner, id, preset, label, Some(placeholder), None, None),
            ),
        })
    }
    fn choice_input(&self, theme: &Theme, index: usize, items: Vec<(&str, &str, Box<dyn Callback>)>) -> Control {
        let items = items.into_iter()
            .map(|(label, description, action)| (label, description, PelicanUi::callback(action, theme)))
            .collect();
        Control::new(PelicanUi {inner: RadioSelector::new(&self.inner, index, items)})
    }
    fn number_input(&self, _: &Theme, kind: NumberVariant, instructions: &str, preset: Option<&str>, focused: bool) -> Control {
        let input = match kind {
            NumberVariant::Currency => native::SlotDisplay::currency(&self.inner, preset),
            NumberVariant::Number => native::SlotDisplay::number(&self.inner, preset),
            NumberVariant::Date => native::SlotDisplay::date(&self.inner, preset),
            NumberVariant::Time => native::SlotDisplay::time(&self.inner, preset),
        };
        Control::new(PelicanUi {inner: NumericalInput::new(&self.inner, instructions, input, focused)})
    }
    fn keypad(&self, _: &Theme) -> Box<dyn Drawable> {Box::new(Keypad::new(&self.inner))}
    fn selection_input(&self, theme: &Theme, selector: Selector) -> Control {
        let actions = selector.actions.iter()
            .map(|action| PelicanUi::action(action.get(selector.id).presentation(), theme)).collect();
        let selector = native::Selector::from_parts(
            selector.id, selector.label, selector.items, selector.selected, selector.limit,
            selector.chip_subtitles, selector.sort_by_title,
        );
        Control::new(PelicanUi {inner: SelectionInput::with_actions(&self.inner, selector, actions)})
    }
    fn scanner_input(&self, _: &Theme, preset: Option<String>, mut on_find: Box<dyn QrCodeFound>) -> Control {
        Control::new(PelicanUi {
            inner: QRCodeScanner::new(
                &self.inner, preset, Box::new(move |ctx: &mut Context, value: String| on_find(ctx, value)),
            ),
        })
    }
    fn text_view(&self, _: &Theme, text: &str, size: TextSize, style: TextStyle, align: Align) -> Box<dyn Drawable> {
        let style = match style {
            TextStyle::Heading => NativeTextStyle::Heading,
            TextStyle::Primary => NativeTextStyle::Primary,
            TextStyle::Secondary => NativeTextStyle::Secondary,
            TextStyle::Error => NativeTextStyle::Error,
            TextStyle::Keyboard => NativeTextStyle::Keyboard,
            TextStyle::Label(color) => NativeTextStyle::Label(color),
        };
        Box::new(Text::linked(&self.inner, text, size, style, align, None, false))
    }
    fn alert_view(&self, theme: &Theme, text: &str, action: Option<(String, Box<dyn Callback>)>) -> Box<dyn Drawable> {
        let action = action.map(|(label, callback)| ActionData {
            label, active: None, icon: Icons::Info, on_click: PelicanUi::callback(callback, theme),
        });
        Box::new(Alert::danger(&self.inner, text, action))
    }
    fn icon_view(&self, _: &Theme, icon: Icons, size: f32) -> Box<dyn Drawable> {
        Box::new(Icon::new(
            &self.inner, icon, Some(self.inner.colors().get(colors::Text::Heading)), size,
        ))
    }
    fn image_view(&self, _: &Theme, name: &str, width: f32) -> Box<dyn Drawable> {
        match self.inner.brand().images.get(name) {
            Some(image) => Box::new(AspectRatioImage::new(image.clone(), width)),
            None => Box::new(AspectRatioImage::svg(
                self.inner.brand().svgs.get(name).unwrap().clone(), width,
            )),
        }
    }
    fn data_text(
        &self, theme: &Theme, label: &str, data: Option<&str>, instructions: &str,
        actions: Option<Vec<chk::ActionPresentation>>,
    ) -> Box<dyn Drawable> {
        let actions = actions.map(|items| items.into_iter()
            .map(|action| PelicanUi::action(action, theme)).collect());
        Box::new(DataItem::text(&self.inner, label, data, instructions, actions))
    }
    fn data_table(
        &self, theme: &Theme, label: &str, items: ContentChildren,
        actions: Option<Vec<chk::ActionPresentation>>,
    ) -> Box<dyn Drawable> {
        let actions = actions.map(|items| items.into_iter()
            .map(|action| PelicanUi::action(action, theme)).collect());
        Box::new(DataItem::table(&self.inner, label, items, actions))
    }
    fn table_row(&self, _: &Theme, title: &str, data: &str) -> Box<dyn Drawable> {
        Box::new(native::Tabular::new(&self.inner, title, data))
    }
    fn data_list(
        &self, theme: &Theme, label: &str, instructions: Option<&str>,
        items: ContentChildren, actions: Option<Vec<chk::ActionPresentation>>,
    ) -> Box<dyn Drawable> {
        let actions = actions.map(|items| items.into_iter()
            .map(|action| PelicanUi::action(action, theme)).collect());
        Box::new(DataItem::list(&self.inner, label, instructions, items, actions))
    }
    fn currency_view(&self, _: &Theme, amount: Number, instructions: &str) -> Box<dyn Drawable> {
        Box::new(NumericalInput::display_currency(&self.inner, amount, instructions))
    }
    fn number_view(&self, _: &Theme, number: Number, instructions: &str) -> Box<dyn Drawable> {
        Box::new(NumericalInput::display_number(&self.inner, number, instructions))
    }
    fn list_section(
        &self, _: &Theme, label: Option<String>, instructions: Option<String>, items: ContentChildren,
    ) -> Box<dyn Drawable> {
        Box::new(ListItemSection::new(&self.inner, label, instructions, items))
    }
    fn qr_code(&self, _: &Theme, data: &str) -> Box<dyn Drawable> {
        Box::new(QRCode::new(&self.inner, data))
    }
    fn avatar_display(&self, _: &Theme, content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>) -> Box<dyn Drawable> {
        Box::new(Avatar::new(&self.inner, content, flair, AvatarSize::Xxl, None))
    }
    fn quick_actions(&self, theme: &Theme, offset: Offset, actions: Vec<chk::ActionPresentation>) -> Box<dyn Drawable> {
        let actions = actions.into_iter().map(|action| PelicanUi::action(action, theme)).collect();
        Box::new(QuickActions::new(&self.inner, offset, actions))
    }
    fn icon_actions(&self, theme: &Theme, actions: Vec<(Icons, Box<dyn Callback>)>) -> Box<dyn Drawable> {
        let actions = actions.into_iter()
            .map(|(icon, action)| (icon, PelicanUi::callback(action, theme))).collect();
        Box::new(IconButtonGroup::new(&self.inner, actions))
    }
    fn list_item(&self, theme: &Theme, item: &chk::ListItem) -> ListItemView {
        Box::new(self.native_list_item(item, theme))
    }
    fn avatar_input(
        &self, theme: &Theme, content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>,
        action: Option<Box<dyn Callback>>,
    ) -> AvatarView {
        AvatarView::new(PelicanUi {
            inner: Avatar::new(
                &self.inner, content, flair, AvatarSize::Xxl,
                action.map(|action| PelicanUi::callback(action, theme)),
            ),
        })
    }
    fn photo_view(&self, _: &Theme, photo: &Photo) -> Box<dyn Drawable> {
        Box::new(native::FittedPhoto::new(photo))
    }
    fn video_poster(
        &self, _: &Theme, photo: &Photo, badge: PlaybackBadge, playing: bool,
        position: u64, duration: u64, progress: f32, action: Box<dyn PlaybackCallback>,
    ) -> VideoView {
        VideoView::new(PelicanUi {
            inner: native::PlaybackView::poster(
                &self.inner, photo, badge, playing,
                position, duration, progress, PelicanUi::playback_callback(action),
            ),
        })
    }
    fn video_player(
        &self, _: &Theme, player: prism::hardware::Player, size: (u32, u32),
        badge: PlaybackBadge, playing: bool, position: u64, duration: u64, progress: f32,
        action: Box<dyn PlaybackCallback>,
    ) -> VideoView {
        VideoView::new(PelicanUi {
            inner: native::PlaybackView::player(
                &self.inner, player, size, badge, playing,
                position, duration, progress, PelicanUi::playback_callback(action),
            ),
        })
    }
    fn camera_view(&self, theme: &Theme, disabled: bool, capture: Box<dyn Callback>) -> CameraView {
        CameraView::new(PelicanUi {
            inner: native::CameraView::new(&self.inner, disabled, PelicanUi::callback(capture, theme)),
        })
    }
    fn message_group(&self, theme: &Theme, ctx: &mut Context, messages: Vec<MessageView>, group: bool, room: bool) -> MessageGroups {
        let messages = messages.into_iter().map(|message| native::Message {
            body: message.body, timestamp: message.timestamp, author: PelicanUi::profile(message.author),
            status: message.status,
            show_info: message.show_info,
            obscured: message.obscured,
            checking: message.checking,
            progress: message.progress,
            on_click: PelicanUi::callback(message.on_click, theme),
        }).collect();
        Box::new(native::MessageGroups::new(ctx, &self.inner, messages, group, room))
    }
    fn typing_indicator(&self, _: &Theme, name: Option<&str>) -> TypingIndicator {
        Box::new(native::TypingIndicator::new(&self.inner, name))
    }
}

impl chk::PageSurface for PelicanUi<NativePage> {
    fn content(&self) -> &Content {&self.inner.content}
    fn content_mut(&mut self) -> &mut Content {&mut self.inner.content}
    fn set_header(&mut self, theme: &Theme, header: Header) {
        self.inner.header = theme.downcast_ref::<PelicanUi>().unwrap().header(header, theme);
    }
    fn set_footer(&mut self, theme: &Theme, footer: Footer) {
        let footer = theme.downcast_ref::<PelicanUi>().unwrap().footer(footer, theme, false);
        self.inner.bumper = Some(footer);
    }
    fn disable_actions(&mut self, disabled: bool) {
        if let Some(footer) = &mut self.inner.bumper {footer.disable(disabled);}
    }
    fn composer_state(&mut self) -> Option<(Uuid, bool)> {
        let field = self.inner.bumper.as_mut()?.message_bar()?.field();
        Some((field.id(), field.has_focus()))
    }
    fn composer_draft(&mut self) -> Option<chk::design::ComposerDraft> {
        let draft = self.inner.bumper.as_mut()?.message_bar()?.draft();
        Some(chk::design::ComposerDraft {
            id: draft.id, text: draft.text, attachments: draft.attachments, preparing: draft.preparing,
        })
    }
    fn composer_pending(&mut self, ctx: &mut Context, pending: bool) {
        if let Some(bar) = self.inner.bumper.as_mut().and_then(NativeFooter::message_bar) {
            bar.pending(ctx, pending);
        }
    }
    fn composer_error(&mut self, ctx: &mut Context, error: Option<String>) {
        if let Some(bar) = self.inner.bumper.as_mut().and_then(NativeFooter::message_bar) {
            bar.error(ctx, error);
        }
    }
    fn composer_commit(&mut self, ctx: &mut Context, draft: &chk::design::ComposerDraft) -> bool {
        let Some(bar) = self.inner.bumper.as_mut().and_then(NativeFooter::message_bar) else {return false;};
        bar.commit(ctx, &::pelican_ui::interface::message_bar::MessageDraft {
            id: draft.id, text: draft.text.clone(), attachments: draft.attachments.clone(),
            preparing: draft.preparing,
        })
    }
    fn retain_state(&mut self, ctx: &mut Context, old: &dyn chk::PageSurface) {
        if let Some(old) = old.as_any().downcast_ref::<PelicanUi<NativePage>>()
            && let (Some(footer), Some(previous)) = (&mut self.inner.bumper, &old.inner.bumper) {
            Drawable::retain(footer, ctx, previous);
        }
    }
}
impl chk::AvatarSurface for PelicanUi<Avatar> {
    fn content(&self) -> &AvatarContent {self.inner.content()}
    fn set_content(&mut self, content: AvatarContent) {self.inner.set_content(content);}
}
impl chk::CameraSurface for PelicanUi<native::CameraView> {
    fn reset(&mut self, theme: &Theme) {
        self.inner.reset(theme.downcast_ref::<PelicanUi>().unwrap().native_theme());
    }
    fn error(&mut self, theme: &Theme, message: &str, disabled: bool) {
        let native = theme.downcast_ref::<PelicanUi>().unwrap().native_theme();
        self.inner.error(native, message, disabled);
    }
    fn disable(&mut self, disabled: bool) {self.inner.disable(disabled);}
    fn preview(&mut self, image: prism::hardware::Image) {self.inner.preview(image);}
    fn zoom(&self) -> f32 {self.inner.zoom()}
}
impl chk::PlaybackSurface for PelicanUi<native::PlaybackView> {
    fn set_player(&mut self, player: prism::hardware::Player, size: (u32, u32)) {
        self.inner.set_player(player, size);
    }
    fn progress(&mut self, value: f32) {self.inner.progress(value);}
    fn badge(&mut self, theme: &Theme, badge: PlaybackBadge) {
        let native = theme.downcast_ref::<PelicanUi>().unwrap().native_theme();
        self.inner.badge(native, badge);
    }
    fn playing(&mut self, theme: &Theme, playing: bool) {
        self.inner.playing(theme.downcast_ref::<PelicanUi>().unwrap().native_theme(), playing);
    }
    fn position(&mut self, theme: &Theme, seconds: u64) {
        self.inner.position(theme.downcast_ref::<PelicanUi>().unwrap().native_theme(), seconds);
    }
    fn duration(&mut self, theme: &Theme, seconds: u64) {
        self.inner.duration(theme.downcast_ref::<PelicanUi>().unwrap().native_theme(), seconds);
    }
}
impl chk::InputControl for PelicanUi<native::Slider> {
    fn state(&self) -> State {State::Slider(self.inner.current_value())}
}
impl chk::InputControl for PelicanUi<Bin<Stack, TextInput>> {
    fn state(&self) -> State {State::Text(self.inner.1.value())}
    fn feedback(&mut self, result: &chk::FormValidState) {self.inner.1.error(result.eval().map(|_|()))}
}
impl chk::InputControl for PelicanUi<NumericalInput> {
    fn state(&self) -> State {State::Number(self.inner.value())}
    fn feedback(&mut self, result: &chk::FormValidState) {self.inner.error(result.eval())}
}
impl chk::InputControl for PelicanUi<RadioSelector> {
    fn state(&self) -> State {State::Enumerator(self.inner.value())}
}
impl chk::InputControl for PelicanUi<SelectionInput> {
    fn state(&self) -> State {State::Selection(self.inner.results())}
}
impl chk::InputControl for PelicanUi<QRCodeScanner> {
    fn state(&self) -> State {State::ScanCode(self.inner.found())}
}

impl ptsd::Validate<&mut String, bool> for PelicanUi<Box<dyn ValidFn>> {
    fn validate(&mut self, ctx: &mut Context, value: &mut String) -> bool {
        self.inner.validate(ctx, value)
    }
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {self.inner.change()}
}
