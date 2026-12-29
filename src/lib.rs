pub use maverick_os::{Data, Hardware, Image, Media};
use futures::{FutureExt, future::{LocalBoxFuture, ready}};

use std::{collections::HashMap, future::Future, ops::{Bound, RangeBounds}, rc::Rc};

pub mod air;
pub use air::*;

pub type ValidateFn = Rc<dyn Fn(&Value) -> Result<(), String>>;
pub type FinishFn = Rc<dyn Fn(&Context, &[Value]) -> LocalBoxFuture<'static, Result<Outcome, String>>>;
pub type SaveFn = Rc<dyn Fn(&Context, &[Value]) -> Result<(), String>>;
pub type ActionFn = Rc<dyn Fn(&Context) -> LocalBoxFuture<'static, Result<Outcome, String>>>;
pub type TextInputFn = Rc<dyn Fn(&Context, String) -> Option<String>>;
pub type SubmitFn = Rc<dyn Fn(&Context, &Value) -> Result<(), String>>;
pub type ActivitySource = (
    Box<dyn DynInstances>, Option<InstanceSnapshotFn>, HashMap<Id, (Box<dyn DynInstance>, Option<Id>)>,
);
pub type InstanceWatch = (Box<dyn DynInstances>, Option<InstanceSnapshotFn>);
pub type SuppliedMessage = (messages::Message, profile::Profile, Option<String>);
pub type MessageActionFn = Rc<dyn Fn(&Context, messages::Message) -> Action>;
pub type Utility = (String, Action, bool);
pub type ViewFn = Rc<dyn Fn(&Context) -> (String, Option<Utility>, Vec<Display>)>;
pub type ItemsFn = Rc<dyn Fn(&Context) -> (Option<Utility>, Vec<Item>)>;
pub type InputContentFn = Rc<dyn Fn(&Context) -> (Option<Utility>, Vec<Display>)>;
pub type SearchFn = Rc<dyn Fn(&Context, &str) -> Vec<Display>>;

pub trait App: Default + 'static {
    fn name() -> String;
    fn appearance() -> Appearance {Appearance::Dark(Color::from_hex("#ffdd00", 255))}
    fn roots(&self, ctx: &Context) -> Vec<Root>;
    fn terms() -> Option<Vec<(String, String)>> {None}
    fn open_link(&self, _: &str) -> Option<Action> {None}
}

#[derive(Clone)]
pub enum Visual {
    Icon(String),
    Identity(Name),
    Image(Image),
}

#[derive(Clone)]
pub struct Root {
    pub content: Visual,
    pub label: String,
    pub badge: bool,
    pub activity: Activity,
}

impl Root {
    pub fn general(label: impl Into<String>, icon: impl Into<String>, badge: bool, activity: Activity) -> Root {
        Root {label: label.into(), content: Visual::Icon(icon.into()), badge, activity}
    }

    pub fn identity(label: impl Into<String>, airname: Name, badge: bool, activity: Activity) -> Root {
        Root {label: label.into(), content: Visual::Identity(airname), badge, activity}
    }
}

#[derive(Clone, Debug)]
pub enum Value {
    String(String),
    Choice(usize),
    Select(Vec<Id>),
    Data(Option<Data>),
    Gif(String),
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

    pub fn select(&self) -> &[Id] {
        match self {Value::Select(ids) => Some(ids.as_slice()), _ => None}.unwrap()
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
            Value::Gif(url) => url.trim().is_empty(),
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Open {
        label: String,
        icon: String,
        activity: Box<Activity>,
    },
    Run {
        label: String,
        run: ActionFn,
    },
    TextInput {
        label: String,
        icon: String,
        run: TextInputFn,
    },
    Copy(Data),
    Share(Data),
    Paste,
    TakePhoto,
    PickImage,
    PickVideo,
    PickGif,
    Done,
    Cancel,
}

impl Action {
    pub fn open(label: impl Into<String>, icon: impl Into<String>, activity: Activity) -> Action {
        Action::Open {label: label.into(), icon: icon.into(), activity: Box::new(activity)}
    }

    pub fn run(label: impl Into<String>, run: impl Fn(&Context) -> Result<Outcome, String> + 'static) -> Action {
        Action::Run {label: label.into(), run: Rc::new(move |ctx| ready(run(ctx)).boxed_local())}
    }

    pub fn run_async<F: Future<Output = Result<Outcome, String>> + 'static>(
        label: impl Into<String>, run: impl Fn(Context) -> F + 'static,
    ) -> Action {
        Action::Run {label: label.into(), run: Rc::new(move |ctx| run(ctx.clone()).boxed_local())}
    }

    pub fn send<C: Contract>(label: impl Into<String>, instance: Instance<C>, message: C::Message) -> Action {
        Action::Run {
            label: label.into(),
            run: Rc::new(move |_| {
                instance.clone().send(message.clone());
                ready(Ok(Outcome::None)).boxed_local()
            }),
        }
    }

    pub fn text_input(label: &str, icon: &str, run: impl Fn(&Context, String) -> Option<String> + 'static) -> Action {
        Action::TextInput {label: label.into(), icon: icon.into(), run: Rc::new(run)}
    }

    pub fn copy_text(text: impl Into<String>) -> Action {Action::Copy(Data::Text(text.into()))}

    pub fn copy_image(image: Image) -> Action {Action::Copy(Data::Image(image))}

    pub fn share_text(text: impl Into<String>) -> Action {Action::Share(Data::Text(text.into()))}

    pub fn share_image(image: Image) -> Action {Action::Share(Data::Image(image))}

    pub fn label(&self) -> &str {
        match self {
            Action::Open {label, ..} | Action::Run {label, ..} | Action::TextInput {label, ..} => label,
            Action::Copy(_) => "Copy",
            Action::Share(_) => "Share",
            Action::Paste => "Paste Clipboard",
            Action::TakePhoto => "Take photo",
            Action::PickImage => "Pick image",
            Action::PickVideo => "Pick video",
            Action::PickGif => "Pick GIF",
            Action::Done => "Done",
            Action::Cancel => "Cancel",
        }
    }

    pub fn execute(&self, ctx: &Context) -> LocalBoxFuture<'static, Result<Outcome, String>> {
        let result = match self {
            Action::Open {activity, ..} => Ok(Outcome::Open((**activity).clone())),
            Action::Run {run, ..} => return run(ctx),
            Action::Copy(data) => {
                ctx.hardware.set_clipboard(data);
                Ok(Outcome::None)
            }
            Action::Share(data) => {
                ctx.hardware.share(data);
                Ok(Outcome::None)
            }
            Action::TextInput {..}
            | Action::Paste
            | Action::TakePhoto
            | Action::PickImage
            | Action::PickVideo
            | Action::PickGif
            | Action::Done
            | Action::Cancel => Ok(Outcome::None),
        };
        ready(result).boxed_local()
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
    ScanQr {
        label: String,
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
        fallback: String,
        presets: Option<String>,
        solutions: Vec<Action>,
    },
    Photo {
        label: String,
        required: bool,
    },
}

impl Get {
    pub fn steps(title: String, gets: Vec<Get>, instructions: Option<String>) -> Vec<(String, Vec<Item>)> {
        let mut steps = gets.into_iter().map(|get| {
            let value = get.initial();
            (title.clone(), vec![Item::Edit(get, value)])
        }).collect::<Vec<_>>();
        if steps.is_empty() {steps.push((title, Vec::new()));}
        if let Some(instructions) = instructions {
            steps[0].1.insert(0, Item::Display(Display::Text(instructions)));
        }
        steps
    }

    pub fn initial(&self) -> Value {
        match self {
            Get::String {..} | Get::ScanQr {..} => Value::String(String::new()),
            Get::Choice {..} => Value::Choice(0),
            Get::Select {..} => Value::Select(Vec::new()),
            Get::Avatar {..} | Get::Photo {..} => Value::Data(None),
        }
    }

    pub fn string(
        label: impl Into<String>, required: bool, solutions: Vec<Action>, validate: Option<ValidateFn>,
    ) -> Get {
        Get::String {label: label.into(), required, solutions, validate}
    }

    pub fn scan_qr(label: impl Into<String>, validate: Option<ValidateFn>) -> Get {
        Get::ScanQr {label: label.into(), validate}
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

    pub fn avatar(label: impl Into<String>, fallback: &str, presets: Option<&str>) -> Get {
        Get::Avatar {
            label: label.into(),
            fallback: fallback.into(),
            presets: presets.map(Into::into),
            solutions: vec![Action::PickImage, Action::TakePhoto],
        }
    }

    pub fn photo(label: impl Into<String>, required: bool) -> Get {
        Get::Photo {label: label.into(), required}
    }

    pub fn is_required(&self) -> bool {
        match self {
            Get::String {required, ..} | Get::Photo {required, ..} => *required,
            Get::Avatar {..} => false,
            Get::ScanQr {..} | Get::Choice {..} => true,
            Get::Select {count, ..} => !count.contains(&0),
        }
    }

    pub fn validate(&self, value: &Value) -> Result<(), String> {
        if value.is_empty() {return Ok(());}
        match self {
            Get::String {validate: Some(validate), ..}
                | Get::ScanQr {validate: Some(validate), ..} => validate(value),
            _ => Ok(()),
        }
    }

    pub fn validate_all<'a>(
        gets: impl IntoIterator<Item = &'a Get>, values: &[Value],
    ) -> Result<bool, String> {
        let mut complete = true;
        for (index, get) in gets.into_iter().enumerate() {
            if let Some(value) = values.get(index) {
                complete &= match (get, value) {
                    (Get::ScanQr {..}, Value::String(code)) => !code.trim().is_empty(),
                    (Get::Choice {options, ..}, Value::Choice(selected)) => *selected < options.len(),
                    (Get::Select {count, ..}, Value::Select(selected)) => count.contains(&selected.len()),
                    (Get::ScanQr {..} | Get::Choice {..} | Get::Select {..}, _) => false,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Default,
    Brand,
    Success,
    Warning,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MessageType {
    Chat,
    Channel,
}

#[derive(Clone)]
pub enum Display {
    Text(String),
    Alert {
        message: String,
        tone: Tone,
    },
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
    Avatar {
        image: Option<Image>,
        fallback: String,
        flair: Option<(String, Tone)>,
    },
    Promotion {
        visual: Visual,
        title: String,
        subtitle: String,
        description: String,
        action: Option<Action>,
    },
    Photo {
        image: Image,
        action: Option<Action>,
    },
    Video(Media),
    QrCode {
        data: String,
        instructions: String,
    },
    List {
        items: Vec<ListItem>,
        empty: Option<String>,
    },
    SectionedList {
        sections: Vec<(String, Vec<ListItem>)>,
        empty: Option<String>,
    },
    Messages {
        room: Id,
        style: MessageType,
        messages: Option<Vec<Id>>,
        supplied: Option<(Vec<SuppliedMessage>, bool, bool)>,
        empty: Option<String>,
        on_select: Option<MessageActionFn>,
    },
}

impl Display {
    pub fn text(text: impl Into<String>) -> Display {Display::Text(text.into())}

    pub fn alert(message: impl Into<String>, tone: Tone) -> Display {
        Display::Alert {message: message.into(), tone}
    }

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

    pub fn avatar(image: Option<Image>, fallback: &str, flair: Option<(&str, Tone)>) -> Display {
        Display::Avatar {image, fallback: fallback.into(), flair: flair.map(|(icon, tone)| (icon.into(), tone))}
    }

    pub fn promotion(
        visual: Visual, title: impl Into<String>, subtitle: impl Into<String>,
        description: impl Into<String>, action: Option<Action>,
    ) -> Display {
        Display::Promotion {
            visual, title: title.into(), subtitle: subtitle.into(),
            description: description.into(), action,
        }
    }

    pub fn photo(image: Image) -> Display {Display::Photo {image, action: None}}

    pub fn photo_action(image: Image, action: Action) -> Display {
        Display::Photo {image, action: Some(action)}
    }

    pub fn video(video: Media) -> Display {Display::Video(video)}

    pub fn qr_code(data: impl Into<String>, instructions: impl Into<String>) -> Display {
        Display::QrCode {data: data.into(), instructions: instructions.into()}
    }

    pub fn list(items: Vec<ListItem>, empty: Option<String>) -> Display {
        Display::List {items, empty}
    }

    pub fn search_list(query: &str, mut items: Vec<ListItem>, empty: Option<String>) -> Display {
        let needle = query.to_lowercase();
        items.retain(|item| {
            let title = item.title.to_lowercase();
            let subtitle = item.subtitle.as_deref().unwrap_or("").to_lowercase();
            let secondary = item.secondary.as_deref().unwrap_or("").to_lowercase();
            needle.split_whitespace().all(|term| {
                title.contains(term) || subtitle.contains(term) || secondary.contains(term)
            })
        });
        Display::list(items, empty)
    }

    pub fn sectioned_list(sections: Vec<(String, Vec<ListItem>)>, empty: Option<String>) -> Display {
        Display::SectionedList {sections, empty}
    }

    pub fn messages(
        room: Id, style: MessageType, messages: Option<Vec<Id>>,
        empty: Option<String>, on_select: Option<MessageActionFn>,
    ) -> Display {
        Display::Messages {room, style, messages, supplied: None, empty, on_select}
    }

    pub fn room_messages(
        room: Id, messages: Vec<SuppliedMessage>,
        group: bool, show_info: bool, empty: Option<String>, on_select: Option<MessageActionFn>,
    ) -> Display {
        Display::Messages {
            room, style: MessageType::Channel, messages: None,
            supplied: Some((messages, group, show_info)), empty, on_select,
        }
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
        primary: Option<Action>,
        secondary: Option<Action>,
        instances: Option<Vec<InstanceWatch>>,
        content: ViewFn,
    },
    Collect {
        steps: Vec<(String, Vec<Item>)>,
        submit_label: String,
        finish: FinishFn,
    },
    Search {
        title: String,
        placeholder: String,
        content: SearchFn,
    },
    ViewAndEdit {
        title: String,
        instances: Option<Vec<InstanceWatch>>,
        items: ItemsFn,
        save: SaveFn,
    },
    ViewAndInput {
        title: String,
        content: InputContentFn,
        placeholder: String,
        solutions: Vec<Action>,
        submit: SubmitFn,
    },
}

impl Activity {
    pub fn view(
        primary: Option<Action>, secondary: Option<Action>,
        instances: Option<Vec<InstanceWatch>>,
        content: impl Fn(&Context) -> (String, Option<Utility>, Vec<Display>) + 'static,
    ) -> Activity {
        Activity::View {primary, secondary, instances, content: Rc::new(content)}
    }

    pub fn collect(
        title: impl Into<String>, gets: Vec<Get>, instructions: Option<String>,
        finish: impl Fn(&Context, &[Value]) -> Result<Outcome, String> + 'static,
    ) -> Activity {
        Activity::Collect {
            steps: Get::steps(title.into(), gets, instructions), submit_label: "Continue".into(),
            finish: Rc::new(move |ctx, values| ready(finish(ctx, values)).boxed_local()),
        }
    }

    pub fn collect_async<F: Future<Output = Result<Outcome, String>> + 'static>(
        title: impl Into<String>, gets: Vec<Get>, instructions: Option<String>,
        finish: impl Fn(Context, Vec<Value>) -> F + 'static,
    ) -> Activity {
        Activity::Collect {
            steps: Get::steps(title.into(), gets, instructions), submit_label: "Continue".into(),
            finish: Rc::new(move |ctx, values| finish(ctx.clone(), values.to_vec()).boxed_local()),
        }
    }

    pub fn form(
        steps: Vec<(String, Vec<Item>)>, submit_label: impl Into<String>,
        finish: impl Fn(&Context, &[Value]) -> Result<Outcome, String> + 'static,
    ) -> Activity {
        Activity::Collect {
            steps, submit_label: submit_label.into(),
            finish: Rc::new(move |ctx, values| ready(finish(ctx, values)).boxed_local()),
        }
    }

    pub fn form_async<F: Future<Output = Result<Outcome, String>> + 'static>(
        steps: Vec<(String, Vec<Item>)>, submit_label: impl Into<String>,
        finish: impl Fn(Context, Vec<Value>) -> F + 'static,
    ) -> Activity {
        Activity::Collect {
            steps, submit_label: submit_label.into(),
            finish: Rc::new(move |ctx, values| finish(ctx.clone(), values.to_vec()).boxed_local()),
        }
    }

    pub fn search(
        title: impl Into<String>, placeholder: impl Into<String>,
        items: Vec<ListItem>, empty: Option<String>,
    ) -> Activity {
        Activity::Search {
            title: title.into(), placeholder: placeholder.into(),
            content: Rc::new(move |ctx, query| {
                let mut items = items.clone();
                for item in &mut items {
                    if let Some(Visual::Identity(name)) = item.visual {
                        item.title = if name == ctx.air().me() {
                            format!("{} (You)", profile::Profile::me(ctx).username)
                        } else {profile::Profile::get(ctx, name).username};
                    }
                }
                vec![Display::search_list(query, items, empty.clone())]
            }),
        }
    }

    pub fn search_with(
        title: impl Into<String>, placeholder: impl Into<String>,
        content: impl Fn(&Context, &str) -> Vec<Display> + 'static,
    ) -> Activity {
        Activity::Search {
            title: title.into(), placeholder: placeholder.into(), content: Rc::new(content),
        }
    }

    pub fn view_and_edit(
        title: impl Into<String>,
        instances: Option<Vec<InstanceWatch>>,
        items: impl Fn(&Context) -> (Option<Utility>, Vec<Item>) + 'static,
        save: impl Fn(&Context, &[Value]) -> Result<(), String> + 'static,
    ) -> Activity {
        Activity::ViewAndEdit {
            title: title.into(),
            instances,
            items: Rc::new(items),
            save: Rc::new(save),
        }
    }

    pub fn view_and_input(
        title: impl Into<String>,
        content: impl Fn(&Context) -> (Option<Utility>, Vec<Display>) + 'static,
        placeholder: impl Into<String>, solutions: Vec<Action>,
        submit: impl Fn(&Context, &Value) -> Result<(), String> + 'static,
    ) -> Activity {
        Activity::ViewAndInput {
            title: title.into(),
            content: Rc::new(content),
            placeholder: placeholder.into(),
            solutions,
            submit: Rc::new(submit),
        }
    }

    pub fn results(&self, ctx: &Context, query: &str) -> Vec<Display> {
        match self {
            Activity::Search {content, ..} => content(ctx, query),
            Activity::View {..}
            | Activity::Collect {..}
            | Activity::ViewAndEdit {..}
            | Activity::ViewAndInput {..} => Vec::new(),
        }
    }

    pub fn can_submit(&self, ctx: &Context, values: &[Value]) -> Result<bool, String> {
        match self {
            Activity::Collect {steps, ..} => Get::validate_all(
                steps.iter().flat_map(|(_, items)| items.iter()).filter_map(|item| match item {
                    Item::Edit(get, _) => Some(get), Item::Display(_) => None,
                }), values,
            ),
            Activity::ViewAndEdit {items, ..} => {
                let (_, items) = items(ctx);
                Get::validate_all(items.iter().filter_map(|item| match item {
                    Item::Edit(get, _) => Some(get),
                    Item::Display(_) => None,
                }), values)
            }
            Activity::ViewAndInput {..} => Ok(values.first().is_some_and(|value| !value.is_empty())),
            Activity::View {..} | Activity::Search {..} => Ok(false),
        }
    }

    pub fn submit(&self, ctx: &Context, values: &[Value]) -> LocalBoxFuture<'static, Result<Outcome, String>> {
        let result = match self.can_submit(ctx, values) {
            Ok(true) => match self {
                Activity::Collect {finish, ..} => return finish(ctx, values),
                Activity::ViewAndEdit {save, ..} => save(ctx, values).map(|_| Outcome::None),
                Activity::ViewAndInput {submit, ..} => submit(ctx, &values[0]).map(|_| Outcome::None),
                Activity::View {..} | Activity::Search {..} => Ok(Outcome::None),
            },
            Ok(false) => Ok(Outcome::None),
            Err(error) => Err(error),
        };
        ready(result).boxed_local()
    }
}

#[derive(Clone)]
pub struct Context {
    base: Air,
    pub hardware: Hardware,
    pub accounts: Accounts,
}

impl Context {
    pub fn new(air: &Air, hardware: Hardware) -> Context {
        Context {base: air.clone(), accounts: Accounts::load(air.me(), &hardware), hardware}
    }

    pub fn base_name(&self) -> Name {self.base.me()}

    pub fn air(&self) -> Air {self.air_for(&self.accounts.current())}

    pub fn air_for(&self, account: &Account) -> Air {
        match &account.secret {
            Some(secret) => self.base.with_identity(secret.clone()),
            None => self.base.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ListItem {
    pub id: Id,
    pub title: String,
    pub subtitle: Option<String>,
    pub secondary: Option<String>,
    pub visual: Option<Visual>,
    pub badge: bool,
    pub flair: Option<(String, Tone)>,
    pub action: Option<Action>,
}


#[derive(Clone)]
pub enum Outcome {
    None,
    Open(Activity),
    Push(Activity),
    Back(usize),
    Select(ListItem),
    Confirmation {
        title: String,
        message: String,
        avatar: (Visual, String, Tone),
    },
}

impl Outcome {
    pub fn confirmation(
        title: impl Into<String>, message: impl Into<String>,
        visual: Visual, icon: impl Into<String>, tone: Tone,
    ) -> Outcome {
        Outcome::Confirmation {
            title: title.into(), message: message.into(),
            avatar: (visual, icon.into(), tone),
        }
    }
}


#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub fn from_hex(hex: &str, alpha: u8) -> Color {
        let hex = hex.strip_prefix('#').unwrap_or(hex);
        assert!(hex.len() == 6, "Color was not a Hex Value");
        let channel = |range: std::ops::Range<usize>| {
            u8::from_str_radix(&hex[range], 16).expect("Color was not a Hex Value")
        };
        Color {r: channel(0..2), g: channel(2..4), b: channel(4..6), a: alpha}
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Appearance {
    Dark(Color),
    Light(Color),
}
