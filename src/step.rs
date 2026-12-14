use crate::{Action, Display, FormItem, FormValues};

#[derive(Clone, Debug)]
pub enum FormComplete {
    Continue, Stay, Finish, Home, Replace(Vec<Step>), Open(Vec<Step>), Action(Action), Reset(Action),
}

#[derive(Clone, Debug)]
pub enum Step {
    Content {title: String, items: Vec<Display>, actions: Vec<Action>},
    Form {title: String, items: Vec<FormItem>, submit: Action},
}
impl Step {
    pub fn content(title: impl Into<String>, items: Vec<Display>, actions: Vec<Action>) -> Self {
        Step::Content {title: title.into(), items, actions}
    }
    pub fn form(title: impl Into<String>, items: Vec<FormItem>, submit: Action) -> Self {
        Step::Form {title: title.into(), items, submit}
    }
    pub fn fields(steps: &[Step], index: usize) -> impl Iterator<Item = &FormItem> {
        steps[..=index].iter().flat_map(|step| match step {
            Step::Form {items, ..} => items.as_slice(), Step::Content {..} => &[],
        })
    }
    pub fn submit(steps: &[Step], index: usize, values: FormValues) -> Result<FormComplete, Vec<(usize, String)>> {
        match &steps[index] {
            Step::Form {submit, ..} => Ok(submit.run(&values.validated(Step::fields(steps, index))?)),
            Step::Content {..} => Ok(FormComplete::Continue),
        }
    }
}
