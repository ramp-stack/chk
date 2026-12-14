use prism::drawable::Drawable;
use prism::air::Name;
use ptsd::layout::Offset;
use ptsd::Validate;
use ptsd::selection::SelectorItem;
use uuid::Uuid;

use std::{future::Future, pin::Pin};

use crate::design_system::{
    AvatarContent, AvatarIconStyle, Callback, Context, Icons, QrCodeFound,
    Theme,
};
use crate::items::{Action, ActionItem};
use crate::closure::ValidityFn;
use crate::{ContactInvitations, Control};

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

impl State {
    pub fn is_empty(&self) -> bool {
        match self {
            State::Selection(keys) => keys.is_empty(),
            State::ScanCode(value) => value.as_ref().is_none_or(|value| value.trim().is_empty()),
            State::Text(value) | State::Number(value) => value.trim().is_empty(),
            State::Avatar(value) => !matches!(value, AvatarContent::Image(_)),
            State::Enumerator(_) | State::Slider(_) => false,
        }
    }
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
        actions: Vec<ActionItem>,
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
        actions: Vec<ActionItem>, chip_subtitles: bool, sort_by_title: bool,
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
        let control = |control| -> Box<dyn Drawable> {
            Box::new(ptsd::display::Bin::controlled(Control::field(control, field)))
        };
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
            Input::Avatar {id, content, flair, action} => vec![control(theme.avatar_input(
                *id, content.clone(), *flair, action.clone().map(|action| action.get()),
            ))],
            Input::Selection {id, label, items, selected, limit, actions, chip_subtitles, sort_by_title} => {
                vec![control(theme.selection_input(
                    *id, label, items.clone(), selected.clone(), *limit,
                    actions.clone(), *chip_subtitles, *sort_by_title,
                ))]
            }
            Input::Camera {on_capture} => vec![theme.camera_view(on_capture.clone())],
            Input::QRCodeScanner { preset, instructions, alt, on_find } => {
                let mut children: Vec<Box<dyn Drawable>> = vec![
                    control(theme.scanner_input(preset.clone(), on_find.clone())),
                    theme.instructions_view(instructions),
                ];
                if let Some((label, icon, action)) = alt {
                    children.push(theme.instructions_view("or"));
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
pub struct FormItem {
    pub title: String,
    pub input: Input,
    pub validation: Box<dyn ValidityFn>,
}

impl FormItem {
    pub fn contact(invitations: &ContactInvitations, input_id: Uuid, excluded: Vec<Name>, allow_self: bool) -> FormItem {
        let invitations = invitations.clone();
        crate::FormItem {
            title: "New contact".into(),
            input: crate::Input::text(input_id, "AirName", None, false, None, Some(vec![
                crate::ActionItem::new_with_active(
                    crate::Action::Paste {id: input_id}, "Paste clipboard", "Pasted", crate::Icons::Paste,
                ),
                crate::ActionItem::new(
                    crate::Action::scan_qr("Scan an AirName QR code", input_id), "Scan QR code", crate::Icons::QrCode,
                ),
            ])),
            validation: Box::new(crate::InputValidation::new(move |ctx: &mut Context, state: State| {
                let State::Text(value) = state else {return FormValidState::Invalid;};
                if value.trim().is_empty() {return crate::FormValidState::Invalid;}
                match invitations.validate_contact(ctx, &value, &excluded, allow_self) {
                    Ok(_) => crate::FormValidState::Valid,
                    Err(error) => crate::FormValidState::InvalidWithData(error.into()),
                }
            })),
        }
    }

    pub fn new(title: &str, input: Input, validation: Box<dyn ValidityFn>) -> Self {
        FormItem {title: title.into(), input, validation}
    }
}

#[derive(Clone)]
pub struct InputValidation(Box<dyn ValidityFn>);
impl InputValidation {
    pub fn new(valid: impl ValidityFn + 'static) -> Self {InputValidation(Box::new(valid))}

    pub fn required() -> Box<dyn ValidityFn> {
        Box::new(|_: &mut Context, state: State| {
            if state.is_empty() {FormValidState::Invalid} else {FormValidState::Valid}
        })
    }

    pub fn optional() -> Box<dyn ValidityFn> {
        Box::new(|_: &mut Context, _: State| FormValidState::Valid)
    }
}
impl Validate<State, FormValidState> for InputValidation {
    fn validate(&mut self, ctx: &mut Context, state: State) -> FormValidState {self.0.validate(ctx, state)}
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {self.0.change()}
}
