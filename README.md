# CHK

CHK describes presentation-independent application activities, inputs, validation,
and actions in `src/lib.rs`. It has no dependency on Prism, PTSD, or Pelican UI.
AIR records and Maverick hardware capabilities remain available to app workflows.

Bridges (such as Pelican UI or a CLI) interpret `Activity`, `Get`, and `Action` to
render native interfaces without changing application definitions.

`Context::new` starts with a public account when there are no saved accounts.
`Accounts::create` and `Accounts::insert` receive each new or linked account's own
visibility. Saved account settings are not overridden.
`Accounts::initialize` can choose the initial identity's visibility before opening
the context; it only writes when that identity has no saved account configuration.
Apps implement `Default` and keep their own state in fields. The bridge calls
`roots(&self, ctx)` and `open_link(&self, url)` on the same instance across
refreshes. Switching accounts starts a fresh instance for the active AirName.

Each CHK constructor builds its struct or enum variant directly. Never call
another constructor of the same type from a constructor.

`Action::run_async`, `Activity::collect_async`, and `Activity::form_async` accept
callbacks returning owned local futures. `Action::execute` and `Activity::submit`
return those futures directly; `Outcome` describes only the completed result.
The ordinary `run`, `collect`, and `form` constructors retain synchronous callbacks
and wrap their immediate results in ready futures. Adapters await unfinished work
without replacing the current controls with a waiting page, preserve recoverable
errors, and cancel work when its owner is dropped. `App::open_link` recognizes
incoming URLs and returns an ordinary app action for the adapter to execute.

`Action::Copy(None)` copies the field's current text. Use `Action::copy_text` or
`Action::copy_image` to copy a fixed value. `Action::Paste` reads the clipboard.
To insert a generated value, return `Outcome::Paste(Value::Text(text))` from the
field's action. This runs normal validation and leaves the clipboard unchanged.
GIFs reach the app as `Value::Text` containing the URL. The adapter handles playback.

`Activity::search_with` computes display content from the current context and
query, allowing apps to search their full records. The ordinary `search` constructor
still filters supplied rows by title, subtitle, and secondary text.
`Display::list(items, empty)` creates one untitled section. For grouped rows, use
`Display::List { sections, empty }` with an optional title for each section.
Adapters recycle rows across the whole list. `Visual::Image` presents a saved local
photo without treating the row as an AIR identity.

`Display::photo(image)` shows a photo. Use `Display::photo_action(image, action)`
for a photo that opens another activity when tapped.

`Activity::view` accepts a callback returning `(String, Option<Utility>, Vec<Display>)`,
so the title, header action, and content are computed together from the current context.
Both `Activity::view` and `Activity::view_and_edit` accept the same subscription list:

```rust
Some(vec![
    air.instances::<profile::PublicProfile>().watch_instances(vec![profile_id]),
    air.instances::<messages::ChatRoom>().watch_all(),
])
```

`watch_instances` observes only the supplied instance IDs; `watch_all` observes new
instances and edits to existing instances of that contract type. Use
`catalog.watch(predicate)` to discover records matching immutable ownership or
identity fields, including block/mute records created after opening a profile.
The `WatchInstances` extension trait lives in `chk::air` and is re-exported by CHK.
CHK handles discovery, instance notifications, and scoped snapshot comparisons through
`Context::refresh_instances` and `Context::next_instances`. Bridges retain this state
and rebuild their content only when CHK reports a relevant change. These subscriptions
use existing AIR notifications without polling timers or changes to the transport.

`Display::avatar(image, fallback, flair)` shows the fallback icon when there is no
image, with `None` for no flair or `Some((icon, tone))` for an action or status marker.
`Get::avatar(label, fallback, presets)` uses the same fallback for an empty photo input.
Group avatars use `"group"`; profile avatars use `"profile"`.

Actions can return `Outcome::Back(count)` to close that many opened activities and
restore the existing activity underneath, including its inputs and scroll position.
`Outcome::confirmation(...)` displays an action's result, including completion,
cancellation, or decline. Its supplied icon and tone determine the presentation.

`Value::Data(Option<maverick_os::Data>)` holds selected data; `None` clears an avatar.
Images and videos use Maverick's native types. `ChatRoom::send_message` creates normal
AIR media and message instances. Message status stays pending until both the message
and its media are confirmed.
Bridges prepare attachment bytes before calling `Activity::submit_media`. That call
passes native data to the application's callback and makes the prepared bytes available
only for that submitted value. The normal app context stays unchanged, and sending
reuses the prepared encoding.
There is no separate local message overlay or sending queue.
Restoring saved media keeps its encoded bytes and defers image/video decoding until
the content is requested. Clones share the decoded result. Message-list previews read
the stored media tag, so labeling a Photo or Video does not decode saved attachments.
Unavailable attachments omit preview text. Orange watches media arrivals so incoming
and outgoing previews update to Photo or Video without a generic Media placeholder.

## Core Types

- **`App` and `Root`**: An app defines its `roots()` and optional `terms()`.
  Each `Root` points to an `Activity`.
- **`Activity`**: Semantic unit of what the user is doing:
  - `List` (collections with optional `Headline`, `ListItem` rows, and actions)
  - `Details` (structured `Headline` + key-value `facts` + actions)
  - `Profile` (name, identifier, about, avatar, actions)
  - `QrCode` (raw `data` + optional note + actions; Pelican renders a QR page with
    share/copy, a CLI can render `#` blocks)
  - `Document` (titled prose sections + actions)
  - `Media` (image, photo, video, audio, GIF, or file + actions)
  - `Notice` (status, warning, or confirmation message + actions)
  - `Progress` (in-progress status)
  - `Chat` (messages, typing indicators, actions, and `SendFn`)
  - `Collect` (a list of `Get` prompts, an optional `review` builder, and a `finish`
    handler returning `Result<Option<Activity>, String>`)
  - `Edit` (pre-filled `Get` prompts and a `save` handler returning
    `Result<Option<Activity>, String>`)
- **`Get` and `Value`**: Declarative input requirements (`String`, `Number`, `Choice`,
  `Select`, `Bool`, `Range`, `DateTime`, `Media`, `QrCode`) with `.with_solutions(...)`,
  `.with_validation(...)`, `.with_unit(...)`, and `.optional()`.
- **`Action`**: Preset capabilities (`Open`, `Copy`, `Share`, `Paste`, `QrCodeScan`,
  `TakePhoto`, `PickPhoto`, `PickFile`, `Delete`).

## Example: Send Bitcoin

```rust
use chk::{Action, Activity, Get, Value};

let send = Activity::collect(
    "Send",
    vec![
        Get::string("Address")
            .with_solutions([Action::QrCodeScan, Action::Paste]),
        Get::number("Amount").with_unit("BTC"),
    ],
    None,
    |values| {
        let (Some(Value::Text(address)), Some(Value::Number(amount))) =
            (values.first(), values.get(1))
        else {
            return Err("Missing address or amount.".into());
        };
        Ok(Some(Activity::Notice {
            title: "Sent".into(),
            message: format!("Sent {amount} BTC to {address}."),
            actions: Vec::new(),
        }))
    },
);
```
