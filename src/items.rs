use crate::{Action, Attachment};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Text(String), Number(f64), Choice(usize), Selection(Vec<usize>),
    Toggle(bool), Attachment(Option<Attachment>),
}
impl State {
    pub fn is_empty(&self) -> bool {
        match self {
            State::Text(value) => value.trim().is_empty(),
            State::Selection(values) => values.is_empty(),
            State::Attachment(value) => value.is_none(),
            State::Number(_) | State::Choice(_) | State::Toggle(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Text {preset: String},
    Number {preset: Option<f64>},
    Choice {options: Vec<String>, selected: Option<usize>},
    Selection {options: Vec<String>, selected: Vec<usize>},
    Toggle {preset: bool},
    Image {preset: Option<Attachment>},
}
impl Input {
    pub fn text(preset: impl Into<String>) -> Self {Input::Text {preset: preset.into()}}
    pub fn number(preset: Option<f64>) -> Self {Input::Number {preset}}
    pub fn choice(options: Vec<String>, selected: Option<usize>) -> Self {
        Input::Choice {options, selected}
    }
    pub fn selection(options: Vec<String>, selected: Vec<usize>) -> Self {
        Input::Selection {options, selected}
    }
    pub fn parse(&self, value: State) -> Result<State, String> {
        match (self, value) {
            (Input::Text {..}, value @ State::Text(_)) => Ok(value),
            (Input::Number {..}, State::Text(value)) => value.trim().parse::<f64>()
                .ok().filter(|value| value.is_finite()).map(State::Number)
                .ok_or_else(|| "Enter a valid number.".into()),
            (Input::Number {..}, State::Number(value)) if value.is_finite() => Ok(State::Number(value)),
            (Input::Choice {options, ..}, State::Choice(index)) if index < options.len() => Ok(State::Choice(index)),
            (Input::Selection {options, ..}, State::Selection(indices))
                if indices.iter().all(|index| *index < options.len()) => Ok(State::Selection(indices)),
            (Input::Toggle {..}, value @ State::Toggle(_)) => Ok(value),
            (Input::Image {..}, value @ State::Attachment(_)) => Ok(value),
            _ => Err("Enter a value matching this question.".into()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ListItem {
    pub title: String,
    pub description: String,
    pub action: Option<Action>,
}

#[derive(Clone, Debug)]
pub enum Display {
    Text(String), Instructions(String), Label(String), Confirmation(String),
    Value {label: String, value: String},
    List {label: String, items: Vec<ListItem>},
    Table {label: String, rows: Vec<(String, String)>},
    Image(Attachment),
}
impl Display {
    pub fn text(text: impl Into<String>) -> Self {Display::Text(text.into())}
    pub fn instructions(text: impl Into<String>) -> Self {Display::Instructions(text.into())}
    pub fn label(text: impl Into<String>) -> Self {Display::Label(text.into())}
    pub fn confirmation(text: impl Into<String>) -> Self {Display::Confirmation(text.into())}
    pub fn value(label: impl Into<String>, value: impl Into<String>) -> Self {
        Display::Value {label: label.into(), value: value.into()}
    }
}
