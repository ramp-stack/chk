use std::{fmt, rc::Rc};

use crate::{Input, State};

type Validate = Rc<dyn Fn(&State) -> Result<(), String>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormValues(pub Vec<Option<State>>);
impl From<Vec<State>> for FormValues {
    fn from(values: Vec<State>) -> Self {FormValues(values.into_iter().map(Some).collect())}
}
impl FormValues {
    pub fn get(&self, index: usize) -> Option<&State> {self.0.get(index)?.as_ref()}
    pub fn validated<'a>(&self, items: impl IntoIterator<Item = &'a FormItem>) -> Result<FormValues, Vec<(usize, String)>> {
        let mut answers = Vec::new();
        let mut errors = Vec::new();
        for (index, item) in items.into_iter().enumerate() {
            match self.get(index).cloned().ok_or_else(String::new).and_then(|value| item.validate(value)) {
                Ok(value) => answers.push(value),
                Err(error) => errors.push((index, error)),
            }
        }
        if errors.is_empty() {Ok(FormValues::from(answers))} else {Err(errors)}
    }
}

#[derive(Clone, Debug)]
pub struct FormItem {
    pub title: String,
    pub input: Input,
    pub validation: Validation,
}
impl FormItem {
    pub fn required(title: impl Into<String>, input: Input) -> Self {
        FormItem {title: title.into(), input, validation: Validation::Required}
    }
    pub fn optional(title: impl Into<String>, input: Input) -> Self {
        FormItem {title: title.into(), input, validation: Validation::Optional}
    }
    pub fn new(title: impl Into<String>, input: Input, validation: Validation) -> Self {
        FormItem {title: title.into(), input, validation}
    }
    pub fn validate(&self, value: State) -> Result<State, String> {
        if value.is_empty() {
            return if self.validation.required() {Err(String::new())} else {Ok(value)};
        }
        let value = self.input.parse(value)?;
        if let Validation::Custom {check, ..} = &self.validation {check(&value)?;}
        Ok(value)
    }
}

#[derive(Clone)]
pub enum Validation {
    Required,
    Optional,
    Custom {required: bool, check: Validate},
}
impl Validation {
    pub fn custom(required: bool, check: impl Fn(&State) -> Result<(), String> + 'static) -> Self {
        Validation::Custom {required, check: Rc::new(check)}
    }
    pub fn required(&self) -> bool {
        match self {
            Validation::Required => true,
            Validation::Optional => false,
            Validation::Custom {required, ..} => *required,
        }
    }
}
impl fmt::Debug for Validation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Validation::Required => f.write_str("Required"),
            Validation::Optional => f.write_str("Optional"),
            Validation::Custom {required, ..} => f.debug_struct("Custom")
                .field("required", required).finish_non_exhaustive(),
        }
    }
}
