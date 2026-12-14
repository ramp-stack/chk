use prism::Context;
use ptsd::Validate;

use std::{future::Future, pin::Pin};

use crate::{Display, State};
use crate::form::{FormValues, FormComplete};

pub trait ValidityFn: Validate<State, Result<String, String>> {}
impl<V: Validate<State, Result<String, String>>> ValidityFn for V {}
dyn_clone::clone_trait_object!(ValidityFn);

impl Validate<State, Result<String, String>> for Box<dyn ValidityFn> {
    fn validate(&mut self, ctx: &mut Context, value: State) -> Result<String, String> {
        self.as_mut().validate(ctx, value)
    }
    fn change(&mut self) -> Pin<Box<dyn Future<Output = Option<()>> + '_>> {
        self.as_mut().change()
    }
}

impl std::fmt::Debug for dyn ValidityFn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {write!(f, "Validity check...")}
}

pub trait ReviewItemGetter: FnMut(&FormValues) -> Vec<Display> + dyn_clone::DynClone + 'static {}
impl<F: FnMut(&FormValues) -> Vec<Display> + Clone + 'static> ReviewItemGetter for F {}
dyn_clone::clone_trait_object!(ReviewItemGetter);

impl std::fmt::Debug for dyn ReviewItemGetter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ReviewItemGetter")
    }
}

pub trait FormSubmit:
    FnMut(&mut Context, &FormValues) -> FormComplete + dyn_clone::DynClone + 'static {}
impl<F: FnMut(&mut Context, &FormValues) -> FormComplete + Clone + 'static> FormSubmit for F {}
dyn_clone::clone_trait_object!(FormSubmit);

impl std::fmt::Debug for dyn FormSubmit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FormSubmit Closure")
    }
}
