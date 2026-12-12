use prism::air::Name;
use prism::drawable::{Drawable, text::Align};
use ptsd::layout::Offset;
use ptsd::utils::ValidationFn;
use ptsd::Validate;
use uuid::Uuid;

use std::{future::Future, pin::Pin};

use crate::design_system::{
    AvatarContent, AvatarIconStyle, Callback, Context, Icons, QrCodeFound, TextSize, TextStyle,
    Theme,
};
use crate::items::{Action, ActionItem, AvatarInput, Selector, ValueItem};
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
    Enumerator {items: Vec<ValueItem>, index: usize},
    Avatar {
        id: Uuid,
        content: AvatarContent,
        flair: Option<(Icons, AvatarIconStyle)>,
        action: Option<Action>,
    },
    Selection(Selector),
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

    pub fn enumerator(items: Vec<ValueItem>) -> Self {Input::Enumerator {items, index: 0}}

    pub fn enumerator_with_preset(items: Vec<ValueItem>, index: usize) -> Self {
        assert!(index < items.len(), "Enumerator preset must address an item");
        Input::Enumerator {items, index}
    }

    pub fn text(
        id: Uuid, label: &str, placeholder: Option<&str>, show_label: bool,
        preset: Option<String>, actions: Option<Vec<ActionItem>>,
    ) -> Self {
        let placeholder = placeholder.map(str::to_owned).unwrap_or_else(|| {
            let text = label.trim();
            let first_word = text.split_whitespace().next().unwrap_or_default();
            // Keep acronyms and mixed-case names such as AirName in the placeholder.
            let mut chars = text.chars();
            let text = match chars.next() {
                Some(first) if !first_word.chars().skip(1).any(char::is_uppercase) => {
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

    pub fn selection(selector: Selector) -> Self {Input::Selection(selector)}

    pub fn camera(on_capture: impl crate::PhotoCaptured + 'static) -> Self {
        Input::Camera {on_capture: Box::new(on_capture)}
    }

    pub fn qr_code_scanner(instructions: &str, alt: Option<(String, Icons, Action)>, on_find: Box<dyn QrCodeFound>) -> Self {
        Input::QRCodeScanner {preset: None, instructions: instructions.to_string(), alt, on_find}
    }

    pub fn build(&self, theme: &Theme, is_mobile: bool, focused: bool, field: Option<&FormItem>) -> Vec<Box<dyn Drawable>> {
        let control = |control| Box::new(Control::field(control, field)) as Box<dyn Drawable>;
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
                        Offset::Start, actions.iter().map(ActionItem::presentation).collect(),
                    ));
                }
                children
            }
            Input::Enumerator { items, index } => vec![
                control(theme.choice_input(
                    *index,
                    items.iter().map(|item| {
                            (
                                item.title.as_str(), item.data.as_str(),
                                Box::new(|_: &mut Context, _: &Theme| {}) as Box<dyn Callback>,
                            )
                        }).collect(),
                )),
            ],
            Input::Number {kind, instructions, preset} => vec![control(
                theme.number_input(*kind, instructions, preset.as_deref(), focused),
            )],
            Input::Avatar {id, content, flair, action} => vec![control(Control::new(
                AvatarInput::new(theme, *id, content.clone(), *flair, action.clone()),
            ))],
            Input::Selection(selector) => vec![control(theme.selection_input(selector.clone()))],
            Input::Camera {on_capture} => vec![Box::new(
                crate::CameraCapture::new(theme, on_capture.clone()),
            )],
            Input::QRCodeScanner { preset, instructions, alt, on_find } => {
                let mut children: Vec<Box<dyn Drawable>> = vec![
                    control(theme.scanner_input(preset.clone(), on_find.clone())),
                    theme.text_view(
                        instructions, TextSize::Md, TextStyle::Secondary, Align::Center,
                    ),
                ];
                if let Some((label, icon, action)) = alt {
                    children.push(theme.text_view(
                        "or", TextSize::Md, TextStyle::Secondary, Align::Center,
                    ));
                    children.push(theme.quick_actions(
                        Offset::Center,
                        vec![ActionItem::new(action.clone(), label, *icon).presentation()],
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
            | Input::Selection(..) => Offset::Start,
            Input::QRCodeScanner { .. } | Input::Camera { .. } => Offset::Center,
        }
    }

    pub fn restore(&mut self, state: &State) {
        match (self, state) {
            (Input::Slider {start, ..}, State::Slider(value)) => *start = *value,
            (Input::Text {preset, ..}, State::Text(value))
            | (Input::Number {preset, ..}, State::Number(value)) => *preset = Some(value.clone()),
            (Input::Enumerator {index, ..}, State::Enumerator(value)) => *index = *value,
            (Input::Avatar {content, ..}, State::Avatar(value)) => *content = value.clone(),
            (Input::Selection(selector), State::Selection(value)) => selector.selected = value.clone(),
            (Input::QRCodeScanner {preset, ..}, State::ScanCode(value)) => *preset = value.clone(),
            _ => panic!("Saved form state must match its input"),
        }
    }

    pub fn state(child: &dyn Drawable) -> Option<State> {
        child.downcast_ref::<Control>().map(Control::state)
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
    identity: Uuid,
    pub title: String,
    pub input: Input,
    pub validation: Box<dyn ValidationFn>,
}

impl PartialEq for FormItem {
    fn eq(&self, other: &Self) -> bool {self.identity == other.identity}
}
impl Eq for FormItem {}

impl FormItem {
    pub fn new(title: &str, input: Input, validation: Box<dyn ValidationFn>) -> Self {
        FormItem {identity: Uuid::new_v4(), title: title.into(), input, validation}
    }

    pub fn contact(invitations: &ContactInvitations, excluded: Vec<Name>, allow_self: bool) -> Self {
        let input_id = Uuid::new_v4();
        let invitations = invitations.clone();
        let valid = Box::new(move |ctx: &mut Context, value: String| {
            if value.trim().is_empty() {return FormValidState::Invalid;}
            match invitations.validate_contact(ctx, &value, &excluded, allow_self) {
                Ok(_) => FormValidState::Valid,
                Err(error) => FormValidState::InvalidWithData(error.into()),
            }
        });
        let actions = vec![
            FormAction::Paste, FormAction::ScanQRCode("Scan an AirName QR code".into()),
        ].into_iter().map(|action| action.get(input_id)).collect();
        FormItem {
            identity: input_id, title: "New contact".into(),
            input: Input::text(input_id, "AirName", None, false, None, Some(actions)),
            validation: Box::new(InputValidation(valid)),
        }
    }

    pub fn text(title: &str, request: &str, actions: Option<Vec<FormAction>>, valid: impl ValidityFn + 'static) -> Self {
        let input_id = Uuid::new_v4();
        let actions = actions.map(|actions| {
            actions.into_iter().map(|action| action.get(input_id)).collect()
        });
        FormItem {
            identity: input_id, title: title.into(),
            input: Input::text(input_id, request, None, false, None, actions),
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn text_with_preset(
        title: &str, preset: &str, placeholder: Option<&str>,
        actions: Option<Vec<FormAction>>, valid: impl ValidityFn + 'static,
    ) -> Self {
        let input_id = Uuid::new_v4();
        let actions = actions.map(|actions| {
            actions.into_iter().map(|action| action.get(input_id)).collect()
        });
        FormItem {
            identity: input_id, title: title.into(),
            input: Input::text(input_id, title, placeholder, true, Some(preset.into()), actions),
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn number(title: &str, number: NumberVariant, valid: impl ValidityFn + 'static) -> Self {
        let input = match number {
            NumberVariant::Currency => Input::currency("Enter dollar amount"),
            NumberVariant::Date => Input::date("Enter date"),
            NumberVariant::Time => Input::time("Enter time"),
            NumberVariant::Number => Input::number("Enter number"),
        };
        FormItem {
            identity: Uuid::new_v4(), title: title.into(), input,
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn number_with_preset(
        title: &str, kind: NumberVariant, instructions: &str,
        preset: Option<&str>, valid: impl ValidityFn + 'static,
    ) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::number_with_preset(kind, instructions, preset),
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn enumerator(title: &str, items: Vec<(&str, &str)>) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::enumerator(items.into_iter().map(|(a, b)| ValueItem::new(a, b)).collect()),
            validation: Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true),
        }
    }

    pub fn enumerator_with_preset(title: &str, items: Vec<(&str, &str)>, index: usize) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::enumerator_with_preset(
                items.into_iter().map(|(title, data)| ValueItem::new(title, data)).collect(), index,
            ),
            validation: Box::new(|_: &mut Context, _: Vec<&mut Box<dyn Drawable>>| true),
        }
    }

    pub fn selection(title: &str, selector: Selector) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(), input: Input::selection(selector),
            validation: Box::new(|_: &mut Context, children: Vec<&mut Box<dyn Drawable>>| {
                children.first().and_then(|child| Input::state(child.as_ref())).is_some_and(
                    |state| matches!(state, State::Selection(keys) if !keys.is_empty()),
                )
            }),
        }
    }

    pub fn avatar(title: &str, valid: impl ValidityFn + 'static) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::avatar_picker(
                AvatarContent::default(), Some((Icons::Edit, AvatarIconStyle::Secondary)),
            ),
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn avatar_with_preset(title: &str, avatar: AvatarContent, valid: impl ValidityFn + 'static) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::avatar_picker(avatar, Some((Icons::Edit, AvatarIconStyle::Secondary))),
            validation: Box::new(InputValidation(Box::new(valid))),
        }
    }

    pub fn scan_qr_code(title: &str, instructions: &str, alt: Option<(String, Icons, Action)>) -> Self {
        FormItem {
            identity: Uuid::new_v4(), title: title.into(),
            input: Input::qr_code_scanner(
                instructions, alt, Box::new(|_: &mut Context, _: String| {}),
            ),
            validation: Box::new(|_: &mut Context, children: Vec<&mut Box<dyn Drawable>>| {
                children.first().and_then(|child| Input::state(child.as_ref())).is_some_and(
                    |state| matches!(state, State::ScanCode(Some(value)) if !value.is_empty()),
                )
            }),
        }
    }
}

#[derive(Clone)]
struct InputValidation(Box<dyn ValidityFn>);
impl Validate<Vec<&mut Box<dyn Drawable>>, bool> for InputValidation {
    fn validate(&mut self, ctx: &mut Context, mut children: Vec<&mut Box<dyn Drawable>>) -> bool {
        let Some(child) = children.first_mut() else {return false;};
        let Some(control) = child.downcast_mut::<crate::Control>() else {return true;};
        let value = match control.state() {
            State::Text(value) | State::Number(value) => value,
            State::Avatar(value) => value.get_image().unwrap_or_default().to_string(),
            _ => panic!("This validator requires text, number, or avatar input"),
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
