pub use ::air::{Id, Name};
pub use image::RgbaImage;

pub mod media;
pub use media::Attachment;
pub mod items;
pub use items::{Display, Input, ListItem, State};
pub mod form;
pub use form::{FormItem, FormValues, Validation};
pub mod account;
pub use account::TermsOfService;
pub mod action;
pub use action::Action;
pub mod step;
pub use step::{FormComplete, Step};
pub mod air;
pub use air::{link, messages, profile};

#[derive(Clone, Debug)]
pub struct Root {
    pub label: String,
    pub step: Step,
}

pub trait App {
    fn name(&self) -> &str;
    fn roots(&self) -> Vec<Root>;
    fn terms(&self) -> Option<Vec<(String, String)>> {None}
}
