use prism::drawable::Drawable;
use ptsd::layout::Offset;
use ptsd::utils::ValidationFn;
use ptsd::Validate;
use ptsd::selection::SelectorItem;
use uuid::Uuid;

use std::{future::Future, pin::Pin};

use crate::design_system::{
    AvatarContent, AvatarIconStyle, Callback, Context, Icons, QrCodeFound, TextPurpose,
    Theme,
};
use crate::items::{Action, ActionItem, AvatarInput};
use crate::closure::ValidityFn;
use crate::Control;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Slider(f32),
    Text(String),
    Enumerator(usize),
    Number(String),
    Avatar(AvatarContent),
    Selection(Vec<String>),
    ScanCode(Option<String>),
}

#[derive(Clone, Copy, Debug)]
pub enum NumberVariant {
    Currency,
    Date,
    Time,
    Number,
}

#[derive(Debug, Clone)]
pub enum Input {
    Slider {start: f32, label: Option<String>, description: Option<String>},
    Text {
        id: Uuid,
        label: String,
        placeholder: String,
        actions: Option<Vec<ActionItem>>,
        show_label: bool,
        preset: Option<String>,
    },
    Number {kind: NumberVariant, instructions: String, preset: Option<String>},
    Enumerator {items: Vec<(String, String)>, index: usize},
    Avatar {
        id: Uuid,
        content: AvatarContent,
        flair: Option<(Icons, AvatarIconStyle)>,
        action: Option<Action>,
    },
    Selection {
        id: Uuid,
        label: String,
        items: Vec<(SelectorItem, String)>,
        selected: Vec<String>,
        limit: usize,
        actions: Vec<FormAction>,
        chip_subtitles: bool,
        sort_by_title: bool,
    },
    Camera {on_capture: Box<dyn crate::PhotoCaptured>},
    QRCodeScanner {
        preset: Option<String>,
        instructions: String,
        alt: Option<(String, Icons, Action)>,
        on_find: Box<dyn QrCodeFound>,
    },
}

impl Input {
    pub fn slider(start: f32, label: Option<&str>, description: Option<&str>) -> Self {
        Input::Slider {
            start, label: label.map(str::to_owned), description: description.map(str::to_owned),
        }
    }

    pub fn currency(instructions: &str) -> Self {
        Input::Number {
            kind: NumberVariant::Currency, instructions: instructions.into(),
            preset: None,
        }
    }

    pub fn date(instructions: &str) -> Self {
        Input::Number {
            kind: NumberVariant::Date, instructions: instructions.into(),
            preset: None,
        }
    }

    pub fn time(instructions: &str) -> Self {
        Input::Number {
            kind: NumberVariant::Time, instructions: instructions.into(),
            preset: None,
        }
    }

    pub fn number(instructions: &str) -> Self {
        Input::Number {
            kind: NumberVariant::Number, instructions: instructions.into(),
            preset: None,
        }
    }

    pub fn number_with_preset(kind: NumberVariant, instructions: &str, preset: Option<&str>) -> Self {
        Input::Number {
            kind, instructions: instructions.into(), preset: preset.map(str::to_owned),
        }
    }

    pub fn enumerator(items: Vec<(String, String)>) -> Self {Input::Enumerator {items, index: 0}}

    pub fn enumerator_with_preset(items: Vec<(String, String)>, index: usize) -> Self {
        Input::Enumerator {items, index}
    }

    pub fn text(
        id: Uuid, label: &str, placeholder: Option<&str>, show_label: bool,
        preset: Option<String>, actions: Option<Vec<ActionItem>>,
    ) -> Self {
        let placeholder = placeholder.map(str::to_owned).unwrap_or_else(|| {
            let text = label.trim();
            // Keep acronyms and mixed-case names such as AirName in the placeholder.
            let mut chars = text.chars();
            let text = match chars.next() {
                Some(first) if !text.split_whitespace().next().unwrap_or_default()
                    .chars().skip(1).any(char::is_uppercase) => {
                    first.to_lowercase().chain(chars).collect()
                }
                _ => text.to_string(),
            };
            format!("Enter {text}...")
        });
        Input::Text {
            id, label: label.to_string(), placeholder, show_label, preset, actions,
        }
    }

    pub fn avatar(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>, action: Option<Action>) -> Self {
        Input::Avatar {id: Uuid::new_v4(), content, flair, action}
    }

    pub fn avatar_picker(content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>) -> Self {
        let id = Uuid::new_v4();
        Input::Avatar {id, content, flair, action: Some(Action::pick_photo(id))}
    }

    pub fn avatar_with_id(id: Uuid, content: AvatarContent, flair: Option<(Icons, AvatarIconStyle)>, action: Option<Action>) -> Self {
        Input::Avatar {id, content, flair, action}
    }

    #[allow(clippy::too_many_arguments, reason = "Initial control configuration uses direct arguments.")]
    pub fn selection<I: Into<SelectorItem>>(
        id: Uuid, label: &str, items: Vec<(I, String)>, selected: Vec<String>, limit: usize,
        actions: Vec<FormAction>, chip_subtitles: bool, sort_by_title: bool,
    ) -> Self {
        Input::Selection {
            id, label: label.into(), items: items.into_iter().map(|(item, key)| (item.into(), key)).collect(),
            selected, limit, actions, chip_subtitles, sort_by_title,
        }
    }

    pub fn camera(on_capture: impl crate::PhotoCaptured + 'static) -> Self {
        Input::Camera {on_capture: Box::new(on_capture)}
    }

    pub fn qr_code_scanner(instructions: &str, alt: Option<(String, Icons, Action)>, on_find: Box<dyn QrCodeFound>) -> Self {
        Input::QRCodeScanner {preset: None, instructions: instructions.to_string(), alt, on_find}
    }

    pub fn build(&self, theme: &Theme, is_mobile: bool, focused: bool, field: Option<usize>) -> Vec<Box<dyn Drawable>> {
        let control = |control| theme.controller(Box::new(Control::field(control, field)));
        let mut children: Vec<Box<dyn Drawable>> = match self {
            Input::Slider { start, label, description } => {
                vec![control(theme.slider_input(*start, label.as_deref(), description.as_deref()))]
            }
            Input::Text { id, label, placeholder, actions, show_label, preset } => {
                let mut children: Vec<Box<dyn Drawable>> = vec![control(theme.text_input(
                    *id, preset.as_deref(), show_label.then_some(label.as_str()), placeholder,
                ))];
                if let Some(actions) = actions.as_ref().filter(|actions| !actions.is_empty()) {
                    children.push(theme.quick_actions(
                        Offset::Start, actions.clone(),
                    ));
                }
                children
            }
            Input::Enumerator { items, index } => vec![
                control(theme.choice_input(
                    *index,
                    items.iter().map(|item| {
                            (
                                item.0.as_str(), item.1.as_str(),
                                Box::new(|_: &mut Context, _: &Theme| {}) as Box<dyn Callback>,
                            )
                        }).collect(),
                )),
            ],
            Input::Number {kind, instructions, preset} => vec![control(
                theme.number_input(*kind, instructions, preset.as_deref(), focused),
            )],
            Input::Avatar {id, content, flair, action} => vec![control(theme.input_controller(Box::new(
                AvatarInput::new(theme, *id, content.clone(), *flair, action.clone()),
            )))],
            Input::Selection {id, label, items, selected, limit, actions, chip_subtitles, sort_by_title} => {
                vec![control(theme.selection_input(
                    *id, label, items.clone(), selected.clone(), *limit,
                    actions.iter().map(|action| action.get(*id)).collect(), *chip_subtitles, *sort_by_title,
                ))]
            }
            Input::Camera {on_capture} => vec![theme.controller(Box::new(
                crate::CameraCapture::new(theme, on_capture.clone()),
            ))],
            Input::QRCodeScanner { preset, instructions, alt, on_find } => {
                let mut children: Vec<Box<dyn Drawable>> = vec![
                    control(theme.scanner_input(preset.clone(), on_find.clone())),
                    theme.text_view(
                        instructions, TextPurpose::Instructions,
                    ),
                ];
                if let Some((label, icon, action)) = alt {
                    children.push(theme.text_view(
                        "or", TextPurpose::Instructions,
                    ));
                    children.push(theme.quick_actions(
                        Offset::Center,
                        vec![ActionItem::new(action.clone(), label, *icon)],
                    ));
                }
                children
            }
        };
        if is_mobile && matches!(self, Input::Number {..}) {children.push(theme.keypad());}
        children
    }

    pub fn offset(&self) -> Offset {
        match self {
            Input::Slider { .. }
            | Input::Text { .. }
            | Input::Number { .. }
            | Input::Enumerator { .. }
            | Input::Avatar { .. }
            | Input::Selection {..} => Offset::Start,
            Input::QRCodeScanner { .. } | Input::Camera { .. } => Offset::Center,
        }
    }

    pub fn state(ctx: &Context, child: &dyn Drawable) -> Option<State> {
        ctx.resource::<Theme>()?.controller_ref(child)?.downcast_ref::<Control>().map(Control::state)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FormValidState {
    InvalidWithData(String),
    Invalid,
    Valid,
    ValidWithData(String),
}

impl FormValidState {
    pub fn eval(&self) -> Result<String, String> {
        match self {
            FormValidState::InvalidWithData(s) => Err(s.to_string()),
            FormValidState::Invalid => Err(String::new()),
            FormValidState::Valid => Ok(String::new()),
            FormValidState::ValidWithData(s) => Ok(s.to_string()),
        }
    }

    pub fn from(r: Result<String, String>) -> Self {
        match r {
            Ok(e) if e.is_empty() => FormValidState::Valid,
            Ok(e) => FormValidState::ValidWithData(e),
            Err(e) if e.is_empty() => FormValidState::Invalid,
            Err(e) => FormValidState::InvalidWithData(e),
        }
    }
}

#[derive(Debug, Clone)]
pub enum FormAction {
    Paste,
    ScanQRCode(String),
    Custom(ActionItem),
}

impl FormAction {
    pub fn scan_qr_code(instructions: &str) -> Self {
        FormAction::ScanQRCode(instructions.to_string())
    }

    pub fn get(&self, id: Uuid) -> ActionItem {
        match self {
            FormAction::Paste => ActionItem::new_with_active(
                Action::Paste { id }, "Paste clipboard", "Pasted", Icons::Paste,
            ),
            FormAction::ScanQRCode(instructions) => {
                ActionItem::new(Action::scan_qr(instructions, id), "Scan QR code", Icons::QrCode)
            }
            FormAction::Custom(action) => action.clone(),
        }
    }
}
#[derive(Debug, Clone)]
pub struct FormItem {
    pub title: String,
    pub input: Input,
    pub validation: Box<dyn ValidationFn>,
}

impl FormItem {
    pub fn new(title: &str, input: Input, validation: Box<dyn ValidationFn>) -> Self {
        FormItem {title: title.into(), input, validation}
    }
}

#[derive(Clone)]
pub struct InputValidation(Box<dyn ValidityFn>);
impl InputValidation {
    pub fn new(valid: impl ValidityFn + 'static) -> Self {InputValidation(Box::new(valid))}

    pub fn required() -> Box<dyn ValidationFn> {
        Box::new(|ctx: &mut Context, children: Vec<&mut Box<dyn Drawable>>| {
            match children.first().and_then(|child| Input::state(ctx, child.as_ref())) {
                Some(State::Selection(keys)) => !keys.is_empty(),
                Some(State::ScanCode(value)) => value.is_some_and(|value| !value.is_empty()),
                Some(State::Text(value) | State::Number(value)) => !value.trim().is_empty(),
                Some(State::Avatar(value)) => value.get_image().is_some(),
                Some(State::Enumerator(_) | State::Slider(_)) => true,
                None => false,
            }
        })
    }

    pub fn optional() -> Box<dyn ValidationFn> {
        Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true)
    }
}
impl Validate<Vec<&mut Box<dyn Drawable>>, bool> for InputValidation {
    fn validate(&mut self, ctx: &mut Context, mut children: Vec<&mut Box<dyn Drawable>>) -> bool {
        let Some(child) = children.first_mut() else {return false;};
        let theme = ctx.resource::<Theme>().unwrap();
        let Some(control) = theme.controller_mut(child.as_mut())
            .and_then(|controller| controller.downcast_mut::<Control>()) else {return true;};
        let value = match control.state() {
            State::Text(value) | State::Number(value) => value,
            State::Avatar(value) => value.get_image().unwrap_or_default().to_string(),
            _ => return false,
        };
        let empty = value.trim().is_empty();
        let result = self.0.validate(ctx, value);
        if empty && matches!(result, FormValidState::Invalid | FormValidState::InvalidWithData(_)) {
            control.feedback(&FormValidState::Valid);
        } else {control.feedback(&result);}

        matches!(result, FormValidState::Valid | FormValidState::ValidWithData(_))
    }
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {self.0.change()}
}
