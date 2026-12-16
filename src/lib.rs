pub use ::air::{Contract, Id, Name, live::{Air, Instance}};
pub use image::RgbaImage;
pub use maverick_os::{Data, Hardware, Image};

use std::{ops::{Bound, RangeBounds}, rc::Rc};

pub mod media;
pub use media::*;
pub mod air;
pub use air::*;
pub mod account;
pub use account::*;
pub mod orange;

pub trait App {
    fn name() -> &'static str;
    fn roots(ctx: &Context) -> Vec<Root>;
    fn terms() -> Option<Vec<(String, String)>> {None}
}

#[derive(Clone)]
pub enum RootImage {
    Icon(String),
    Avatar(Option<Image>),
}

#[derive(Clone)]
pub struct Root {
    pub label: String,
    pub image: RootImage,
    pub badge: bool,
    pub activity: Activity,
}

impl Root {
    pub fn icon(label: impl Into<String>, icon: impl Into<String>, badge: bool, activity: Activity) -> Root {
        Root {label: label.into(), image: RootImage::Icon(icon.into()), badge, activity}
    }

    pub fn avatar(label: impl Into<String>, image: Option<Image>, badge: bool, activity: Activity) -> Root {
        Root {label: label.into(), image: RootImage::Avatar(image), badge, activity}
    }
}

#[derive(Clone, Debug)]
pub enum Value {
    String(String),
    Choice(usize),
    Select(Vec<usize>),
    Data(Option<Data>),
    Gif(media::Gif),
    Sticker(media::Sticker),
}

impl From<String> for Value {
    fn from(value: String) -> Value {Value::String(value)}
}

impl From<Option<Image>> for Value {
    fn from(value: Option<Image>) -> Value {Value::Data(value.map(Data::Image))}
}

impl Value {
    pub fn choice(&self) -> usize {
        match self {Value::Choice(index) => Some(*index), _ => None}.unwrap()
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Value::String(value) => value.trim().is_empty(),
            Value::Choice(_) => false,
            Value::Select(selected) => selected.is_empty(),
            Value::Data(None) => true,
            Value::Data(Some(Data::Text(value))) => value.trim().is_empty(),
            Value::Data(Some(Data::Image(image))) => {
                image.is_empty() || image.dimensions.0 == 0 || image.dimensions.1 == 0
            }
            Value::Data(Some(Data::Media(media))) => media.duration().is_zero(),
            Value::Data(Some(Data::File(path))) => path.as_os_str().is_empty(),
            Value::Gif(gif) => gif.url.trim().is_empty(),
            Value::Sticker(sticker) => sticker.bytes.is_empty(),
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Open {
        label: String,
        activity: Box<Activity>,
    },
    Run {
        label: String,
        run: ActionFn,
    },
    Copy(Data),
    Share(Data),
    Paste,
    QrCodeScan,
    TakePhoto,
    PickPhoto,
    PickVideo,
    PickGif,
    PickSticker,
    Done,
    Cancel,
}

impl Action {
    pub fn open(label: impl Into<String>, activity: Activity) -> Action {
        Action::Open {label: label.into(), activity: Box::new(activity)}
    }

    pub fn run(
        label: impl Into<String>,
        run: impl Fn(&Context) -> Result<Option<Activity>, String> + 'static,
    ) -> Action {
        Action::Run {label: label.into(), run: Rc::new(run)}
    }

    pub fn send<C: Contract>(
        label: impl Into<String>, instance: Instance<C>, message: C::Message,
    ) -> Action {
        Action::Run {label: label.into(), run: Rc::new(move |_| {
            instance.clone().send(message.clone());
            Ok(None)
        })}
    }

    pub fn copy_text(text: impl Into<String>) -> Action {Action::Copy(Data::Text(text.into()))}

    pub fn copy_image(image: Image) -> Action {Action::Copy(Data::Image(image))}

    pub fn share_text(text: impl Into<String>) -> Action {Action::Share(Data::Text(text.into()))}

    pub fn share_image(image: Image) -> Action {Action::Share(Data::Image(image))}

    pub fn scan_qr() -> Action {Action::QrCodeScan}

    pub fn label(&self) -> &str {
        match self {
            Action::Open {label, ..} | Action::Run {label, ..} => label,
            Action::Copy(_) => "Copy",
            Action::Share(_) => "Share",
            Action::Paste => "Paste",
            Action::QrCodeScan => "Scan QR",
            Action::TakePhoto => "Take photo",
            Action::PickPhoto => "Pick photo",
            Action::PickVideo => "Pick video",
            Action::PickGif => "Pick GIF",
            Action::PickSticker => "Pick sticker",
            Action::Done => "Done",
            Action::Cancel => "Cancel",
        }
    }

    pub fn execute(&self, ctx: &Context) -> Result<Option<Activity>, String> {
        match self {
            Action::Open {activity, ..} => Ok(Some((**activity).clone())),
            Action::Run {run, ..} => run(ctx),
            Action::Copy(data) => {
                ctx.hardware.set_clipboard(data);
                Ok(None)
            }
            Action::Share(data) => {
                ctx.hardware.share(data);
                Ok(None)
            }
            Action::Paste
            | Action::QrCodeScan
            | Action::TakePhoto
            | Action::PickPhoto
            | Action::PickVideo
            | Action::PickGif
            | Action::PickSticker
            | Action::Done
            | Action::Cancel => Ok(None),
        }
    }
}

#[derive(Clone)]
pub enum Get {
    String {
        label: String,
        required: bool,
        solutions: Vec<Action>,
        validate: Option<ValidateFn>,
    },
    Choice {
        label: String,
        options: Vec<(String, String)>,
    },
    Select {
        label: String,
        items: Vec<ListItem>,
        count: (Bound<usize>, Bound<usize>),
        solutions: Vec<Action>,
    },
    Avatar {
        label: String,
        required: bool,
        solutions: Vec<Action>,
    },
}

impl Get {
    pub fn string(
        label: impl Into<String>, required: bool, solutions: Vec<Action>, validate: Option<ValidateFn>,
    ) -> Get {
        Get::String {label: label.into(), required, solutions, validate}
    }

    pub fn choice(label: impl Into<String>, options: Vec<(&str, &str)>) -> Get {
        Get::Choice {
            label: label.into(),
            options: options.into_iter().map(|(label, description)| (label.into(), description.into())).collect(),
        }
    }

    pub fn select(
        label: impl Into<String>, items: Vec<ListItem>,
        count: impl RangeBounds<usize>, solutions: Vec<Action>,
    ) -> Get {
        Get::Select {
            label: label.into(), items,
            count: (count.start_bound().cloned(), count.end_bound().cloned()), solutions,
        }
    }

    pub fn avatar(label: impl Into<String>, required: bool) -> Get {
        Get::Avatar {
            label: label.into(),
            required,
            solutions: vec![Action::PickPhoto, Action::TakePhoto],
        }
    }

    pub fn is_required(&self) -> bool {
        match self {
            Get::String {required, ..} | Get::Avatar {required, ..} => *required,
            Get::Choice {..} => true,
            Get::Select {count, ..} => !count.contains(&0),
        }
    }

    pub fn validate(&self, value: &Value) -> Result<(), String> {
        if value.is_empty() {return Ok(());}
        if let Get::String {validate: Some(validate), ..} = self {validate(value)} else {Ok(())}
    }

    pub fn validate_all<'a>(
        gets: impl IntoIterator<Item = &'a Get>, values: &[Value],
    ) -> Result<bool, String> {
        let mut complete = true;
        for (index, get) in gets.into_iter().enumerate() {
            if let Some(value) = values.get(index) {
                complete &= match (get, value) {
                    (Get::Choice {options, ..}, Value::Choice(selected)) => *selected < options.len(),
                    (Get::Select {count, ..}, Value::Select(selected)) => count.contains(&selected.len()),
                    (Get::Choice {..} | Get::Select {..}, _) => false,
                    _ => !get.is_required() || !value.is_empty(),
                };
                get.validate(value)?;
            } else {
                complete = false;
            }
        }
        Ok(complete)
    }
}

#[derive(Clone)]
pub enum Display {
    Text(String),
    Actions(Vec<(String, Action)>),
    Data {
        label: String,
        body: String,
        items: Vec<ListItem>,
        actions: Vec<(String, Action)>,
    },
    Table {
        label: String,
        rows: Vec<(String, String)>,
        actions: Vec<(String, Action)>,
    },
    Avatar(Option<Image>),
    QrCode(String),
    List {
        items: Vec<ListItem>,
        empty: Option<String>,
    },
    Messages {
        messages: Vec<messages::Message>,
        on_select: Option<MessageActionFn>,
    },
}

impl Display {
    pub fn text(text: impl Into<String>) -> Display {Display::Text(text.into())}

    pub fn actions(actions: Vec<(&str, Action)>) -> Display {
        Display::Actions(actions.into_iter().map(|(icon, action)| (icon.into(), action)).collect())
    }

    pub fn data(
        label: impl Into<String>, body: impl Into<String>, actions: Vec<(&str, Action)>,
    ) -> Display {
        let actions = actions.into_iter().map(|(icon, action)| (icon.to_string(), action)).collect();
        Display::Data {label: label.into(), body: body.into(), items: Vec::new(), actions}
    }

    pub fn data_list(
        label: impl Into<String>, body: impl Into<String>,
        items: Vec<ListItem>, actions: Vec<(&str, Action)>,
    ) -> Display {
        let actions = actions.into_iter().map(|(icon, action)| (icon.to_string(), action)).collect();
        Display::Data {label: label.into(), body: body.into(), items, actions}
    }

    pub fn table(
        label: impl Into<String>, rows: Vec<(String, String)>, actions: Vec<(&str, Action)>,
    ) -> Display {
        let actions = actions.into_iter().map(|(icon, action)| (icon.to_string(), action)).collect();
        Display::Table {label: label.into(), rows, actions}
    }

    pub fn avatar(image: Option<Image>) -> Display {Display::Avatar(image)}

    pub fn qr_code(data: impl Into<String>) -> Display {Display::QrCode(data.into())}

    pub fn list(items: Vec<ListItem>, empty: Option<String>) -> Display {
        Display::List {items, empty}
    }

    pub fn messages(messages: Vec<messages::Message>, on_select: Option<MessageActionFn>) -> Display {
        Display::Messages {messages, on_select}
    }
}

#[derive(Clone)]
pub enum Item {
    Display(Display),
    Edit(Get, Value),
}

#[derive(Clone)]
pub enum Activity {
    View {
        title: String,
        primary: Option<Action>,
        secondary: Option<Action>,
        utility: Option<(String, Action)>,
        content: Vec<Display>,
    },
    Collect {
        title: String,
        gets: Vec<Get>,
        instructions: Option<String>,
        finish: FinishFn,
    },
    ScanQr {
        title: String,
        prompt: String,
        on_scan: Rc<dyn Fn(&Context, &str) -> Result<Option<Activity>, String>>,
    },
    Search {
        title: String,
        placeholder: String,
        items: Vec<ListItem>,
        empty: Option<String>,
    },
    ViewAndEdit {
        title: String,
        utility: Option<(String, Action)>,
        items: Vec<Item>,
        save: SaveFn,
    },
    ViewAndInput {
        title: String,
        utility: Option<(String, Action)>,
        content: Vec<Display>,
        placeholder: String,
        solutions: Vec<Action>,
        submit: SubmitFn,
    },
}

impl Activity {
    pub fn view(
        title: impl Into<String>, primary: Option<Action>,
        secondary: Option<Action>, utility: Option<(&str, Action)>, content: Vec<Display>,
    ) -> Activity {
        Activity::View {
            title: title.into(),
            primary,
            secondary,
            utility: utility.map(|(icon, action)| (icon.to_string(), action)),
            content,
        }
    }

    pub fn collect(
        title: impl Into<String>, gets: Vec<Get>, instructions: Option<String>,
        finish: impl Fn(&Context, &[Value]) -> Result<Option<Activity>, String> + 'static,
    ) -> Activity {
        Activity::Collect {title: title.into(), gets, instructions, finish: Rc::new(finish)}
    }

    pub fn scan_qr(
        title: impl Into<String>, prompt: impl Into<String>,
        on_scan: impl Fn(&Context, &str) -> Result<Option<Activity>, String> + 'static,
    ) -> Activity {
        Activity::ScanQr {
            title: title.into(),
            prompt: prompt.into(),
            on_scan: Rc::new(on_scan),
        }
    }

    pub fn search(
        title: impl Into<String>, placeholder: impl Into<String>,
        items: Vec<ListItem>, empty: Option<String>,
    ) -> Activity {
        Activity::Search {
            title: title.into(),
            placeholder: placeholder.into(),
            items,
            empty,
        }
    }

    pub fn view_and_edit(
        title: impl Into<String>, utility: Option<(&str, Action)>, items: Vec<Item>,
        save: impl Fn(&Context, &[Value]) -> Result<(), String> + 'static,
    ) -> Activity {
        Activity::ViewAndEdit {
            title: title.into(),
            utility: utility.map(|(icon, action)| (icon.to_string(), action)),
            items,
            save: Rc::new(save),
        }
    }

    pub fn view_and_input(
        title: impl Into<String>, utility: Option<(&str, Action)>,
        content: Vec<Display>, placeholder: impl Into<String>, solutions: Vec<Action>,
        submit: impl Fn(&Context, &Value) -> Result<(), String> + 'static,
    ) -> Activity {
        Activity::ViewAndInput {
            title: title.into(),
            utility: utility.map(|(icon, action)| (icon.to_string(), action)),
            content,
            placeholder: placeholder.into(),
            solutions,
            submit: Rc::new(submit),
        }
    }

    pub fn results(&self, query: &str) -> Vec<ListItem> {
        match self {
            Activity::Search {items, ..} => {
                let needle = query.trim().to_lowercase();
                if needle.is_empty() {return items.clone();}
                items.iter().filter(|item| {
                    let title = item.title.to_lowercase();
                    let subtitle = item.subtitle.as_deref().unwrap_or("").to_lowercase();
                    let secondary = item.secondary.as_deref().unwrap_or("").to_lowercase();
                    needle.split_whitespace().all(|term| {
                        title.contains(term) || subtitle.contains(term) || secondary.contains(term)
                    })
                }).cloned().collect()
            }
            Activity::View {..}
            | Activity::Collect {..}
            | Activity::ScanQr {..}
            | Activity::ViewAndEdit {..}
            | Activity::ViewAndInput {..} => Vec::new(),
        }
    }

    pub fn can_submit(&self, values: &[Value]) -> Result<bool, String> {
        match self {
            Activity::Collect {gets, ..} => Get::validate_all(gets, values),
            Activity::ViewAndEdit {items, ..} => Get::validate_all(items.iter().filter_map(|item| match item {
                Item::Edit {get, ..} => Some(get),
                Item::Display(_) => None,
            }), values),
            Activity::ViewAndInput {..} => Ok(values.first().is_some_and(|value| !value.is_empty())),
            Activity::View {..} | Activity::ScanQr {..} | Activity::Search {..} => Ok(false),
        }
    }

    pub fn submit(&self, ctx: &Context, values: &[Value]) -> Result<Option<Activity>, String> {
        if !self.can_submit(values)? {return Ok(None);}
        match self {
            Activity::Collect {finish, ..} => finish(ctx, values),
            Activity::ViewAndEdit {save, ..} => {
                save(ctx, values)?;
                Ok(None)
            }
            Activity::ViewAndInput {submit, ..} => {
                submit(ctx, &values[0])?;
                Ok(None)
            }
            Activity::View {..} | Activity::ScanQr {..} | Activity::Search {..} => Ok(None),
        }
    }
}

#[derive(Clone)]
pub struct Context {
    pub hardware: Hardware,
    pub accounts: Accounts,
}

impl Context {
    pub fn new(air: &Air, app: impl Into<String>, hardware: Hardware) -> Context {
        let accounts = Accounts::load(air, app, &hardware);
        Context {hardware, accounts}
    }

    pub fn air(&self) -> Air {self.accounts.active()}
}

#[derive(Clone)]
pub struct ListItem {
    pub title: String,
    pub subtitle: Option<String>,
    pub secondary: Option<String>,
    pub avatar: Option<Image>,
    pub badge: bool,
    pub action: Option<Action>,
}

pub type ValidateFn = Rc<dyn Fn(&Value) -> Result<(), String>>;
pub type FinishFn = Rc<dyn Fn(&Context, &[Value]) -> Result<Option<Activity>, String>>;
pub type SaveFn = Rc<dyn Fn(&Context, &[Value]) -> Result<(), String>>;
pub type ActionFn = Rc<dyn Fn(&Context) -> Result<Option<Activity>, String>>;
pub type SubmitFn = Rc<dyn Fn(&Context, &Value) -> Result<(), String>>;
pub type MessageActionFn = Rc<dyn Fn(&Context, messages::Message) -> Action>;