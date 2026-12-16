# CHK

CHK describes presentation-independent application activities, inputs, validation,
and actions in `src/lib.rs`. It has no dependency on Prism, PTSD, Pelican UI, AIR,
or any platform runtime.

Bridges (such as Pelican UI or a CLI) interpret `Activity`, `Get`, and `Action` to
render native interfaces without changing application definitions.

## Core Types

- **`App` and `Root`**: An app defines its `name()`, `roots()`, and optional `terms()`.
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
        let (Some(Value::String(address)), Some(Value::Number(amount))) =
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
