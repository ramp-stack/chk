# CHK

CHK describes application content, questions, validation, actions, and flows. It does
not create widgets, windows, keyboards, navigation containers, or native media players.
It has no dependency on Prism, PTSD, Pelican UI, or a platform runtime.

A presentation adapter consumes the definitions. Pelican's adapter is `pelican-chk`;
a terminal or web adapter can consume the same definitions directly.

## Ask for an AirName

```rust
use chk::{Action, FormComplete, FormItem, Input, Step, State};

let step = Step::form(
    "Add contact",
    vec![FormItem::required("AirName", Input::text(""))],
    Action::new("Add", |answers| {
        if let Some(State::Text(name)) = answers.get(0) {
            println!("Adding {name}");
        }
        FormComplete::Continue
    }),
);
```

`Input::text("")` collects a string and returns `State::Text`. AirNames use the same
text input as other strings; contact validation checks their format where needed.
The input does not specify a widget, scanner, keyboard, focus state, or layout.

`Step::submit(&steps, index, FormValues::from(answers))` validates every field and invokes the action only when
all answers are valid. Field positions are zero-based; there are no string field IDs.
Validation failures contain the field position and its feedback. An empty required
field is invalid with empty feedback; an empty optional field is valid.

Use `Validation::custom` for additional application rules. The same rules run regardless
of which adapter presents the form. Callbacks can capture the application state they
need; CHK does not require an application context from a UI toolkit.

## Composition

- `Display` describes content: text, instructions, labels, values, lists, tables, and images.
- `Input` describes answers: text, numbers, choices, selections, booleans, and images.
- `FormItem` combines a question, its input, and validation.
- `Step::Content` groups content and actions. `Step::Form` groups questions and a submit action.
- A `Vec<Step>` orders steps. `FormComplete` describes continuing, staying, finishing, or replacing those steps.
- `Root` names an entry point. `App` supplies its name and roots.

CHK does not retain a current step, copy unsaved field values, or manage navigation.
The adapter owns those presentation operations. Semantic submission callbacks are
shared when their definitions are cloned.

Use a plain `Vec<Step>` for a sequence. `Step::fields` exposes questions through the
current step, and `Step::submit` validates their ordered answers before running that
step's action. Put `Action::None` on intermediate questions when only the final step
should perform an action. A bridge gathers current answers without storing unsaved copies.

`App::terms()` defaults to `None`. Apps that provide terms return their headings and
text; a bridge presents them only when the current profile has not accepted them.

## Actions

`Action::message(name)` finds an existing direct chat or creates it, subject to the
configured messaging restriction. The adapter then presents the resulting chat through AIR. Blocking, muting, leaving, copying, and sharing are also shared actions.

`Action::execute` uses AIR directly. Bridges supply whether starting a chat is allowed and a
callback for storing an archived chat; they do not implement a contract-access trait.
Copy and share return the corresponding action for the platform to perform.
Clipboard requests belong to CHK; operating-system clipboard access belongs to the platform.

A form callback can return `FormComplete::Action(Action::message(name))`. The adapter
executes it and presents its result. It does not implement its own chat creation rules.

## Pelican

Applications can depend on `pelican-chk` alone and import these definitions through
`pelican_chk::chk`.

```rust
let pelican_flow = pelican_chk::Flow::from(vec![step]);
```

`PelicanUi::application` renders an implementation of the independent `chk::App` using
an existing Pelican runtime context and theme. The adapter maps definitions to native
controls and calls CHK's validation and submission APIs.

Pelican's platform application setup, theming, root icons, messaging/profile presets,
refresh controllers, local storage, and media services live in
`pelican-chk`. Its platform `App` trait is separate from the independent `chk::App`.
Orange uses that platform integration for its existing messaging application.

## Other adapters

An adapter reads each step and question, collects ordered `State` values, and calls
`Step::submit`. It presents any validation feedback, then interprets the returned
`FormComplete`. A CLI can read text from stdin and perform this operation without any
graphics or platform packages. A web adapter can bind the same values to HTML controls.

Image inputs use encoded `Attachment` data, not native image handles. Selection and
presentation belong to the adapter. `FormItem` always contains CHK’s `Input` and
`Validation`; adapters map those definitions to their controls.

## AIR contracts

CHK retains profile, public-profile, chat, blocking, read-state, and profile-link
contract definitions and their authorization rules. AIR owns live contract access and subscriptions. CHK uses those handles directly for
profile, account, chat, and device-link decisions; persistence and presentation stay
with their integrations.

Profile avatars and group photos use `Option<RgbaImage>`. An absent photo is `None`;
the bridge chooses its placeholder. Images are serialized losslessly through the
existing attachment representation. Messages use the same concrete `MessageContent`, including shared photo, sticker,
GIF and video data, across all adapters. Native decoding and clipboard operations
remain in the platform layer.
