# CHK Overview

## Design-system selection

Each app chooses a type implementing `chk::DesignSystem`:

```rust
use pelican_chk::chk;

impl chk::App for MyApp {
    type DesignSystem = pelican_chk::PelicanUi;
    type Invitation = MyInvitation;
    // name, new, roots, and the app's other configuration...
}
```

The Pelican adapter is a separate sibling project:

```toml
pelican-chk = {path = "../pelican-chk"}
```

For another design system, choose its external bridge type:

```toml
chk = "2.0.0"
my_design_system = "1.0"
```

```rust
impl chk::App for MyApp {
    type DesignSystem = my_design_system::MyDesignSystem;
    type Invitation = MyInvitation;
    // ...
}
```

CHK compiles without Pelican. `App::DesignSystem` has no default, so every app
must provide its implementation. The selected backend travels with the app's
`Theme`; no global registration or CHK source changes are needed for another
adapter. Explicit theme creation uses `ChkTheme::build::<MyDesignSystem>(assets)`.

`DesignSystem` maps prepared descriptions to native constructors. For example,
its `list_item` method reads CHK's public `ListItem` fields and constructs the
native row. The Pelican mappings live in `pelican-chk/src/lib.rs`. Controls implement
`InputControl::state` and the page/avatar/camera/playback surface traits.
`Control` keeps field state and validation; the bridge wraps it in the drawable tree.

`pelican-chk/src/lib.rs` is the complete Pelican adapter template: widget construction,
callback translation, and control/surface implementations all live there. Other adapters can copy
its structure and supply their own widgets. Adapters in other crates use `chk::`
for CHK types and wrap foreign widgets in owned newtypes to implement CHK's traits
where Rust's orphan rules require it. Wrapped drawables forward `viewport` and `retain`
as well as drawing and events, so shared collections receive visibility and refresh state.
List and table constructors receive `ContentChildren`; adapters supply visual spacing and
map table entries and `list_item` to their native rows. They do not implement batch loading.
Page surfaces provide `set_header` and `set_footer` for runtime changes. Content pages
refresh their scrollable content independently of persistent input footers. The design-system
adapter preserves compatible input controls, including their drafts, attachments and focus.
Changing to an alert or removing the footer replaces that control. Pages with creation callbacks
rebuild their lifecycle and tasks together; ordinary content refreshes keep page-owned work alive.
Typing panels receive a watched value from CHK and update without rebuilding the conversation.
CHK contains no Pelican dependency, feature, or implementation. Its `Controller`
interface owns state, event decisions and asynchronous work without implementing
`Drawable` or `Component`. Bridges supply rendering, layout, clipping and runtime
wrappers through the design-system interface. `pelican-chk/src/rendering.rs` is
the reference renderer. App startup uses `pelican_chk::Application<MyApp>`.

CHK owns page assembly, labels, validation, filtering, navigation, submission,
read state, typing, and media lifecycles. Page composition stays alongside
its struct. Shared content, events, and serialized models live in PTSD, so
adapters reuse the same form behavior and stored data. Native widgets own their
layout and pointer handling.

CHK functions are public associated methods on their owning types; trait implementations
use Rust's required visibility syntax. Inline one-use glue instead of adding private
helpers. Use concrete type names instead of `Self::` calls, except associated types.
Constructors initialize their own types directly without chaining constructors of the same type.
Supply initial configuration through direct arguments or the initial struct literal; setters
are for runtime changes. Do not add tests or Rust doc comments to CHK.
Follow Ramp's `STYLE_GUIDE.md`.
Always update Orange alongside CHK changes, including affected API callers and configuration,
so Orange stays current. Preserve its existing capabilities when migrating callers.
CHK uses standard-library futures and the existing runtime for asynchronous work. PTSD’s
`Watch::shared` supplies local state notifications. Components receive worker results
through their change handlers; `ChangeHandler` coordinates waits. CHK has no direct
`futures` or `async_channel` dependency and does not use Tokio notification or watch channels.

## App integration and initial values

`App::build(ctx)` creates the interface using the app's theme and roots. CHK does not expose
an app-wide drawable wrapping hook. During normal startup, `AccountHost` loads the accounts, selects the active
AIR identity and registers the shared manager in the context before constructing the app.
Account switches rebuild the app using the same manager. A direct build in a fresh context
uses its current AIR identity without account management. Optional terms are
accepted before the normal interface is created. `App::theme() -> Theme` is the single app theming
method, used during normal startup, terms acceptance and resumed device linking.
Construct the backend, load assets and configure visual resources together in this method.
For standard styling, use `ChkTheme::Dark(color).build::<Self::DesignSystem>(assets)`.
For custom Pelican icons, use `Theme::new(PelicanUi::branded(config, assets, icons, width))`.
CHK discovers built-in avatar images from `resources/avatars/`, sorted by asset name.
Adding or removing an image in that folder updates the choices without a theme setting.
For device-link artwork, include `resources/device-linking.png` in the theme's assets.
CHK displays the `device-linking` image when present and omits it when absent;
there is no separate illustration setting.
`ChkTheme` remains the Dark/Light/Auto and accent-color configuration for the backend;
there are no separate app hooks for assets, backend construction or theme assembly.

Numeric inputs share `NumberVariant` while retaining currency, date, time and
number constructors. `Input::number_with_preset`
accept the format, instructions, and initial value. `None`
retains the normal zero/default value; `Some("")` represents an empty optional field.
Pages initially focus their first numeric field, including preset values, so typing
works immediately. Selecting another field transfers focus to it. Enumerator preset
constructors accept the selected index, and
`Input::selection` accepts initially selected keys.

Avatar fields provide photo picking automatically. For a custom hardware-event workflow,
`AvatarEvent::Set(input_id, avatar)` updates a specific raw input and refreshes its form.
Use `Input::avatar_with_id` inside `FormItem::new` for that advanced case; normal form
constructors need no identifiers. `AvatarEvent::Pick` opens the configured photo choices,
and `Upload` opens the device picker.
Built-in avatar choices include all images under the `avatars/` resource path.
Their labels come from the filename,
with directories and extensions removed and hyphens, underscores, dots and whitespace turned
into word spacing; each word starts with a capital letter. Separate labels are not configured.

Profile display constructors accept app-provided action and identity sections,
plus additional displays. `None` selects the standard section and `Some(vec![])`
omits it. `Profile::editing` accepts a complete display section. Public-profile
editing also accepts optional username validation and an avatar ID/action pair. Both editors
accept their header action and badge during construction. `Page::root_profile` and
`RootInfo::profile` take a `ProfileMode` and a separate badge callback.
`ProfileMode::Multiple` enables switching and linking; `ProfileMode::Single` omits these controls.
The callback supplies unread state for each account. Orange supplies `RoomReadState::badge`;
other apps can supply their own watched boolean or `|_, _| false.into()`.
Applications supply their data and actions directly rather than parsing labels
or changing the constructed widget tree.

`Theme` contains the design-system implementation. Avatar choices and device-link artwork
are discovered through its existing image resources. Design-system adapters expose loaded
image keys through `DesignSystem::image_names`; CHK owns the avatar-folder convention and labels.
Messaging, account management, and GIF retrieval are context-owned capabilities.
`Application` configures independent deferred initializers for moderation and received media.
`Moderation::get(ctx)` constructs moderation from `App::moderation()` on first use;
`ReceivedMedia::get(ctx)` separately initializes the optional `App::media_filter(ctx)`.
Building an interface for another account registers fresh initializers.
Apps that never consume these capabilities do not construct their services.
Received media has no blanket hide setting. Configured local checks can still cover
flagged media, which the user can choose to reveal.

`Moderation` owns restrictions, reporting and appeals directly. There is no messaging-policy
trait or forwarding service. Composers check restrictions and commit their current draft;
`ApprovedSend` associates accepted text and attachments with their account and room.
The moderation crate owns `MediaChecks`, review scheduling, cached results and reveal choices.
CHK's `ReceivedMedia` converts message media into scan inputs and presents warnings and playback
progress. `LocalFilter::prepare_received` is the received-media check entry point.
`ModerationConfig` owns report submission and restriction lookup; `ModerationDiscovery` runs in
the moderation crate. CHK keeps report, appeal and restriction page composition.
Refreshing pages compose ordinary watchers, including optional moderation sources, without a
special messaging-page wrapper. Form callbacks apply their results immediately.
`Action::messaging_restriction` opens the configured moderation restriction page.
There is no substitute screen when no restriction exists.

`ArchivedChat` captures conversation history when leaving a group. It owns disk storage
and the account-and-room cache; `save(ctx)` updates both, and `load(ctx)`
returns the cached snapshot. Invalid existing data is not replaced with live room data. Callers do not perform a separate remember step.
Stored archive keys and data remain unchanged by the type rename.
`RoomView::new` chooses between the live room and its archive.
`Accounts::get(ctx)` returns the shared account manager registered by `AccountHost`, or `None`
when no manager is registered. Profile and terms pages use it for their account controls.
`ptsd::media::Gifs::get(ctx)` creates the shared GIF service on first use and provides
search and downloads independently of the selected design system. Giphy key configuration
belongs to that service. Public profiles are initialized by their profile consumers,
not by `Application` startup.

## Frontend development setup

Cargo retrieves Pelican UI 3.0.0 and PTSD 0.2.0 from pinned Git revisions, with backend
dependencies from crates.io. Keep the committed lockfile; sibling checkouts are optional.
Use local Cargo overrides when editing multiple frontend crates together, and keep those
overrides out of release manifests. Follow the [Orange setup instructions](https://github.com/ramp-stack/orange#frontend-setup)
for Cargo Piston, the shared team identity, and build troubleshooting.

CHK is a Rust application-building layer designed to sit on top of UI systems built with **Prism**. Rather than requiring developers to construct user interfaces manually, CHK allows builders to describe the **data they want to collect or display**, and automatically generates the corresponding application interface.

Instead of choosing specific UI components such as text inputs, radio selectors, or tables, developers simply define the information a user should interact with. CHK then determines how that information should be presented within the underlying UI system.

CHK currently supplies a **Pelican UI** adapter; its public `DesignSystem` trait accepts adapters from external crates.

## Page items and standard screens

`Item::Input(Input::...)` and `Item::Display(Display::...)` explicitly distinguish
editable controls from presentation. `Page::content` accepts an ordered list
of these items. `Page::display` is a convenience for display-only content; it produces the same
`Content` variant. Supply lifecycle, identity, and reveal settings directly in a
`Page::Content` value when the page needs them.

```rust
let page = Page::content("Details", vec![
    Item::Display(Display::text("Choose a contact to continue.")),
    Item::Input(Input::number("How many?")),
], None, Bumper::Default, Offset::Start);
```

Use `FormItem` for fields requiring validation and submission. `Page::edit`
accepts those fields directly with optional display content and a header action;
there is no separate `EditAndDisplay` variant. `Form::page` uses the same editor.
`FormItem::new(title, input, validation)` combines an existing input with its validator.
`FormItem::required(title, input)` and `optional(title, input)` cover presence-only validation.
`FormItem::new(title, input, Box::new(validator))` accepts a validator directly. Validators read
`State` and return `Result<String, String>`: `Ok` enables submission, `Err` disables it, and
the string supplies optional feedback. Empty fields never display validation errors.
`Form::flow(inputs, pages, on_submit)` provides one field per step followed by ordinary pages.
`Page::review(title, primary_label, getter, on_submit)` composes a review from displays and a
submit callback. `Page::success(title, getter)` composes a confirmation. It never submits or
waits for an operation. There are no separate `Review` or `Success` objects.
`Flow::from(page)` and `flow.show(ctx, theme)` handle navigation.
Flows pass their next action and length into page construction. A standalone page can use
`page.build(ctx, theme, None, 1)`; navigation state is not stored in `Page`.

`Page` represents `Content`, `Form`, `Edit`, or `Refreshing` content driven by a watcher.
There is no separate page-definition wrapper. `PageView` owns page lifecycle behavior and delegates
its surface to the design system. `Bumper` is the single footer configuration type.
`Page::edge_to_edge(title, items, action)` creates ordinary `Content` with an
edge-to-edge presentation flag. It accepts `Vec<Item>`, with the same `Display`/`Input`
composition, page state, lifecycle, validation and refresh behavior as other content pages.
The design system decides its spacing and width. Photos, videos and prepared playback
are `Display` items; camera capture is an `Input` item. Raw custom drawables are not page content.

Messages and search use `PageView` with the ordinary page shell. Shared `ContentChildren`
keeps a window of at most 20 logical rows, constructing display rows as they are needed. Start-anchored
pages load forward; end-anchored pages start with the newest items and load earlier items
when scrolling upward. Lists and tables use the same collection inside their existing
headings and actions. This is the normal content behavior, not a messaging-specific loader.
Form controls retain their values and validation while complete fields enter and leave the
visible window. Lists, tables, selectors and enumerator options use that same window. Scrolling constructs nearby
options and releases rows outside the window; the selected index and callbacks remain
owned by the selector, including when the selected option is off-screen.
`Display::Deferred` describes a logical item count and a callback that returns only the
requested range of displays. Message pages use this general mechanism to defer profile,
media and widget preparation until their rows are needed.
`PageView` retains the visible window, scrolling and drafts across content refreshes;
`Content` can reveal a selected item beyond the current batch. `Page::search(label, watcher, renderer)` uses a normal
content page. Its renderer receives context, theme, the current watched value, and
query text, and returns `Vec<Display>`. It retains the search input while updating
results and introduces no result limit. Contacts and messages use this same composition.

Standard screens are associated functions on `Page` and `Flow`. Chat applications can construct
their navigation directly, including the user's avatar on the Profile tab.
`RootInfo`, `RootIcon`, and `ProfileMode` live together in `root.rs` and are
re-exported at the crate root. Root constructors accept an ordinary `Page`.
`Header::Home`, `Header::Stack`, and `Header::Leading` accept an optional `HeaderIcon`
containing its icon symbol, action, and live `badge: Watch<bool>`. Edit pages use the
same icon configuration; neither pages nor headers have a separate badge field.
Badge updates are independent of form rebuilding.
Root constructors accept `false`, `true`, or `Watch::new(source, listen, value)`;
the watcher returns whether anything needs attention. Numeric displays use the same
watching mechanism through `Number = Watch<f64>`.
The Profile tab watches the saved avatar, including synced changes, and refreshes
when shown if changes arrived while navigation was hidden:

```rust
let features = vec![
    chk::ProfileFeature::Message, chk::ProfileFeature::Mute,
    chk::ProfileFeature::Block, chk::ProfileFeature::Report,
];
vec![
    RootInfo::messages(ctx, theme, invitations, features.clone()),
    RootInfo::contacts(ctx, theme, invitations, features),
    RootInfo::profile(
        ctx, theme, invitations, chk::ProfileMode::Multiple, chk::messages::RoomReadState::badge,
    ),
]
```

`RootInfo::messages` enables AIR's initial notification default for new chat contracts.
AIR retains each instance's saved on/off setting, so reopening a root does not unmute chats.
`Action::mute(instance, muted)` uses the contract's `notify(!muted)` switch directly;
`notifications_enabled()` supplies the current button state. CHK has no separate notification
contracts or notification services. Profile mute is available only for an existing direct chat
and affects that chat. Declining a message request or leaving a group disables its notifications;
accepting a request enables them.
Mute settings belong to AIR's per-installation instance cache; CHK does not synchronize
a separate person-wide preference or automatically re-enable a previously disabled chat.
`Page::{root_messages, root_contacts, root_profile}` supplies the underlying root pages.
Group conversations support `ChatRoomAction::Announce { id, text }` for system messages.
Only existing room members can submit them. Supply a stable event ID; repeated submissions
with that ID do not add another message. Announcements use the normal system-message
presentation and cannot be deleted like ordinary chat messages.
`Form::{new_message, new_contact, select_contact}` supplies the individual flows,
with a `ContactInvitations` argument for contact link parsing.
`ProfileFeature::{Message, Mute, Block, Report}` selects the built-in actions on contact
profiles. Pass an explicit `Vec<ProfileFeature>` to contacts and messages root constructors,
`Form::new_contact`, `Form::new_message`, and standalone profile/conversation page builders.
An empty list enables none of these actions; there is no all-enabled default.
The selected features follow navigation through search, new contacts, conversations,
group members, and message sender profiles. Reporting is independent of Message and still
requires a configured reporting policy. These choices control profile actions, not service
permissions or group/message-specific actions. Explicit custom profile actions remain app-owned;
supplying a custom action section replaces the built-in actions, including Report.
`ContactInvitations` handles contact link parsing and sharing, without profile feature settings.
The own-profile root continues to use `ProfileMode` for account controls.
The message list watches rooms, profiles, and per-reader read state. Contacts and
messages retain their existing navigation, sorting, unread badges, and previews.
All contact identity labels use **AirName**. Apps provide their invitation URL,
parser, and receive action through `App::invitations`; no Orange URLs or branding
are embedded in these screens. `ContactInvitations::default()` supports raw AirNames
without requiring an invitation configuration. `select_contact` also supports
an exclusion list, used by the group-member picker.
Construct the invitation service directly in `App::invitations` when the app does not
otherwise need to retain it. CHK calls this once during setup and retains the shared
instance for incoming links and root actions, including across terms acceptance.

PTSD owns `Invitations<T>`, re-exported by CHK. Apps supply URL construction, parsing,
and an open callback receiving `(&mut Context, payload)`. The callback performs the
app action directly. PTSD queues links received through Maverick’s hardware API and
dispatches them when the interface is ready; it does not depend on CHK actions or themes.
`prism::service::ContractDelivery` owns AIR transport and is re-exported by CHK: `publish(instance, publisher, token)`
waits for confirmed initialization and a stored, authenticated invitation before
returning; `receive_contract(air, sender, token, id)` receives that exact contract
through the reader's normal AIR inbox. Run these asynchronous operations in an AIR
service. Use a random secret token, and show share/copy/QR only after publication
completes. The app's contract still owns membership and validates its join action;
CHK does not grant membership or decide who can invite. Once published, the sender
does not need to be online. Device linking uses the same delivery transport after
verifying the scanned session.

Forms take an ordered `Vec<FormItem>`. Submit, review, and success callbacks read the
corresponding zero-based position in `FormValues`, for example
`if let Some(State::Text(name)) = values.get(0)`. Do not clone fields into callbacks.
Display-only content does not occupy a field position. Tables and enumerators use
`(String, String)` entries. Selection configuration belongs to `Input::Selection`;
`Action::select` updates an existing selection control.

`Display::room_messages` renders `MessageView`s with room-style avatars, author
labels, timestamps, and left-aligned text. Apps supply the author profile and their
own storage; using this presentation does not create a `ChatRoom`. `Bumper::text_input`
provides a text-only composer without attachments, stickers, GIFs, or capture. Its
send callback clears the supplied text only when accepted; leaving it intact keeps
the draft. A stable page identity preserves the composer across watched updates.
The existing `Display::messages` and `Bumper::input` retain their chat behavior.

## Search

`Page::search(label, watcher, render)` accepts any watched data and a callback that
returns displays for the current query. `page.rs` contains this general
page behavior: retaining the query, refreshing results and resetting result scrolling.
There is no fixed source enum. Profile and message searches are presets in
`page/profile.rs` and `page/messages.rs`; they keep their own matching and presentation.

## Message requests

Each DM stores its recipient’s decision as `Option<bool>`: `None` is undecided,
`Some(true)` accepts and `Some(false)` declines. Only the receiving member can set
that decision through `ChatRoomAction::Respond`; the creator can use their own chat.
Group chats need no request decision. Request UI lives in `page/message_requests.rs`.
There is no separate request contract or cross-conversation familiarity index.
Existing request decisions are intentionally not migrated. New received DMs start undecided.
Decisions now belong to individual rooms, and both participants can read the shared
room state. Deploy the updated chat contract to both clients before responding.

## Public profiles

Profile contracts live in `air/profile.rs`, with their page and form composition in
`page/profile.rs`. `PublicProfile` is an owner-edited AIR contract containing a username,
avatar and About me. `PublicProfile::me(&air)` initializes the owner's profile;
`PublicProfile::find(&air, name)` reads a profile already available on that device.
`PublicProfile::share(&air, recipient)` shares the owner's existing public profile
through AIR. Creating a chat, adding members and accepting a DM share it with the
other participant. Apps can also use the returned instance's ordinary `share` method.

There is no public-profile mailbox, discovery contract or directory service. An
AirName alone does not fetch a profile. Importing CHK does not create or publish one.
Previously shared profiles remain available; removing directory code does not revoke
copies already shared. Private `Profile` records remain scoped to their owner.
`Profile` and `ChatRoom` use ordinary derived serialization. Old packed profile flags,
versioned room encodings and legacy chat actions are intentionally unsupported.
Old contract data may fail to load; no compatibility bridges or migrations are included.

## Profiles and device linking

`air/link.rs` owns the linking contract, code format and credential transfer.
`page/link.rs` owns the scanner, QR and linking pages. Account selection and credential
installation remain in `accounts.rs`; there is no nested account-link module.

Enable profile management with `ProfileMode::Multiple` and pass the badge callback separately to the profile root constructor.
Pass `ProfileMode::Single` for a root without switching or linking controls. There is no separate
app method for this setting. `Application` restores the selected identity and resumes unfinished
device linking before constructing the app, independently of which roots it displays.
The terms screen offers profile switching only when more than one profile is already saved,
so users can return to another profile before accepting terms for the selected one.
The Profiles page lists the device's profiles and provides **Create** and **Link** bumper actions.
Selecting another profile shows its avatar and name with **Switch** and **Cancel** actions.
The current profile is labeled **Current** and does not open a switch confirmation.
Each profile row shows an unread dot beside its name, including the current profile.
The Profile tab and profile selector button show a notification dot only when another
saved profile has unread messages or a pending message request. Switching to that
profile clears those navigation dots if no other profile has unread activity; its
row and Messages tab keep their unread state until the messages are read.
Indicators update as messages arrive or are read, excluding declined requests and
groups already left. They use the same unread rules as the Messages tab; opening
Profiles or switching accounts does not mark messages read. This does not change push registration.
**Create** opens the New Profile enumerator with **Private** and **Public** options.
Creating a profile generates a new AirName; **Link** opens the scanner to import an existing identity.

The standard My Profile page includes a **Link to device** action beneath the
AirName to show a linking QR code. On the receiving device, open **Profiles → Link**
to scan it. Scanning the source device's code opens **Linking profile...**.
`Page::scan_device_link` builds the scanner; `Page::device_link` builds the watched
QR or transfer page. `DeviceLink` owns the AIR operation, and the page handles navigation
and account-import events. There are no linking error pages or retry controls. Parsing,
transport, and import failures use ordinary unwraps. No approval, code comparison,
or Continue step is required.
Showing and scanning codes use the same flows on all hardware targets.
The source shows its locally generated QR immediately while AIR publishes the session in the
background. Scanning can begin before publication completes; session authentication and the
encrypted transfer still wait for confirmed AIR data on the receiving device. Linking watches
the session's live updates directly, without waiting for coalesced history snapshots or
subscription acknowledgement. The receiving device then keeps its loading page while account
data catches up.

The linking QR contains only the AIR session's 32-byte channel key and 32-byte
instance hash. URL-safe Base64 plus the `chk-link-v3:` prefix makes it 98 text bytes.
There is no expiry or separate invitation token. App matching and a fresh session
nonce stay in the authenticated AIR record, outside the QR. Linking uses one
`CHK.ProfileLink.Session.v3` contract. The receiver signs `Join` with a fresh public
encryption key, locking both its AirName and that key. The source signs `Deliver`
with the session ID, root credentials, and visibility encrypted to that recipient
using AIR's existing encryption API. Only that receiver holds the decryption key;
other holders of the QR cannot decrypt the credentials. There is no separate
Transfer contract, transfer sharing, or transfer watcher. The initial session still
enters the receiving account through AIR's inbox discovery.
Going Back cancels an unfinished link; cancelled and completed sessions cannot be reused.
Both devices must use the current linking format; older QR prefixes are rejected.
The receiver deduplicates by AirName and saves the imported credentials before
signing `Complete`, which returns the source to My Profile. The receiving key stays
in memory for the active link; an interrupted link before credentials are saved needs
a fresh source code. The receiver first waits for profile history, then constructs the app
behind its loading page. The app's features request their own contracts through normal use;
the account host waits for those histories before revealing the interface. App authors do not
provide a registration function or duplicate a list of contract types.
Terms acceptance is checked after profile history has loaded.
Already accepted terms are not shown again; an account that never accepted still
needs to accept. Saved accounts use the existing account-loading path after an app restart.

The loading barrier covers AIR-backed records, including inline images and video
posters. External GIF downloads and device-local caches, including left-group
snapshots, are separate from this synchronization step.

Both devices then use the same AirName and load its AIR-backed data. Device-local
caches and settings are not automatically copied. My Profile refreshes username,
About me, and avatar changes received from the other device. Linking transfers the full
identity; there is no per-device revocation mechanism in this flow. Additional
identities still use `Air::with_identity` without push registration; that support
remains deferred. These paths have been source-reviewed, not runtime-validated
between devices.

## Confirmation flows

`Flow::action_target` takes the confirmation's `(title, message)`, a `Display`
for its illustration, labeled confirm and cancel actions, and an optional completion
`(title, message)`. Callers supply complete sentences; the preset does not infer
verbs, capitalization, or wording. The illustration can be an avatar or icon.

Block/unblock and mute/unmute include a completion page. Profile switching, message
deletion, leaving a group, and the media warning use a single confirmation and retain
their own navigation or asynchronous action handling. `ActionItem::leave_group`
owns the group-leaving confirmation.

Completion is presentation, not an asynchronous success check. When provided, the
preset advances after invoking the action. Operations that must wait before navigating
keep their completion handling in the action and pass `None` here.

## Fields and saving

Put `FormItem`s into a vector in their display order. Callbacks read values by the
same zero-based position and match the state they expect:

```rust
if let Some(State::Text(username)) = values.get(0) {
    // Save the first field's text.
}
```

Fields are not cloned into callbacks and have no field-identity keys. In a
`Form::flow`, positions follow the original input vector across all steps. In a
single form or edit page, they follow that page's item vector. Display items,
labels, and action buttons do not count. Reordering fields requires updating the
corresponding positions in callbacks. Review and success callbacks use the same order.

Empty fields never display validation errors or error styling, including whitespace-only
values and fields cleared after an error. CHK still runs their validators: required
fields can keep Continue or Save disabled, while optional empty fields remain valid.
This rule applies to every design-system adapter through shared input validation.

Return `FormComplete::Continue` on success to advance to the next flow step, or
`FormComplete::Stay` to keep the current page without advancing.
Use `Replace(page)` to replace the flow and
`Reset(callback)` to return to the root and run a callback. Return a completion outcome
instead of navigating from inside the submit callback.
Form callbacks run directly. Refreshing data uses `Page::watching`; pages do not own a task registry.
Controls report values using their assigned form positions. Those positions count fields,
not layout children. Forms read live fields at submission without retaining field snapshots.
`Bumper::Custom` runs its action before continuing.

Edit pages enable Save when their fields are valid. They do not track unsaved changes
or restore earlier values when navigating. Pushed pickers and dialogs retain the editor underneath them.
`Form::build_form` and `Form::build_edit` install their behavior on each page;
there is no application-wide form wrapper. Navigation calls the active page's
`AppPage::before_navigation` before changing pages. Custom navigation implementations
must call the same hook before leaving a page; PTSD's `Pages` handles this automatically.

## Group conversations

The group info screen provides name/photo editing, contact selection (including a new
AirName or QR code), and a confirmation before leaving. Any current member can
edit the group or invite someone. New members receive the existing conversation history;
available video attachments are shared separately. Confirming Leave saves a private
snapshot before changing membership. The room stays in the messages list and search,
with its saved history, name, photo, and members. Later room changes do not update that
view; notifications and sending are disabled, and "You left this group." replaces the
composer. Required snapshot serialization and storage use direct operations.

Snapshots persist on the device where the user leaves and are scoped to the AirName.
They do not sync to other devices or reconstruct groups left before this feature.
Photo/sticker bytes are retained; GIF/video references keep their existing availability
requirements. The group keeps its identity even with fewer than three members. Another
current member can invite a departed member again, restoring the live conversation.

Adding or leaving writes a typed, read-only membership notice in the same AIR update.
The conversation renders it as plain centered text, with no avatar, bubble, sender
label, or tap action. List previews use the same notice without a sender prefix.
Group names and photos are shared room data; personal contact edits do not change them.

Chat contracts use the current derived schema and action enum directly. There are no
old-format readers or compatibility actions. All participants must use the current schema.

Leaving is an application membership change, not cryptographic revocation: AIR currently
exposes sharing but no unshare/key rotation API. Former members retain existing channel
credentials. Enforcing read-access revocation requires backend support.

## Design Goals

CHK prioritizes **intent and simplicity** over manual UI construction. The system is designed to reduce the amount of UI code developers need to write by allowing them to focus on application logic and data rather than component selection and layout decisions.

Applications built with CHK are typically defined in terms of:

* **Displays** for presenting information
* **Forms** for collecting user input
* **Roots** for defining the main sections of an application

From these definitions, CHK constructs the appropriate pages, navigation, and input interfaces automatically.

This approach allows developers to build structured applications quickly without needing to understand the details of the underlying UI framework.

## Scope

CHK provides:

* A declarative system for defining application flows and forms
* Automatic generation of pages and navigation
* Structured displays for presenting data
* A consistent interface layer built on top of Prism UI systems

CHK intentionally avoids exposing low-level UI components to the builder. Instead, it focuses on describing **what the application should do**, leaving the UI implementation details to the framework.

## Relationship to UI Systems

CHK operates above the Prism ecosystem and generates interfaces for supported UI systems.

```text
Application
    ↓
CHK
    ↓
UI System (Pelican UI)
    ↓
Prism
    ↓
wgpu
```

Because CHK operates at the application-description layer, it can support multiple Prism-based UI frameworks without requiring developers to change how their application logic is defined.

## Searchable selection

Use `Input::selection` for contacts or application-owned records. Keys are strings; the
selector does not create identities, load profiles, or access AIR. Each handle has
its own event scope, and clones refer to that same input.

```rust
let selector_id = uuid::Uuid::new_v4();
let selector = Input::selection(selector_id, "passwords", vec![
    (ListItem::plain("Amazon", "family@example.test", None, None, false, None), "login-123".into()),
], vec![], 32, vec![], true, true);
let items = vec![FormItem::required("Choose passwords", selector)];
// In the callback: if let Some(State::Selection(keys)) = values.get(0) { ... }
```

The standard form supplies searchable rows, removable selected chips, and Continue
validation requiring at least one selection. Search filters visible titles and
subtitles in place. Limits count unique keys; empty and duplicate initial keys are
ignored. Selected chips show titles by default; opt into subtitles when they help
distinguish records. Applications must still validate returned keys against their
current data and permissions before performing an action.

Pass `ActionItem`s in the selector constructor. When a nested flow creates a
record, return `FormComplete::Reset(Action::select(selector_id, item, key))` to add
and select its row in the original selector. Repeating this action updates the row and
keeps it selected. Create a fresh selection input for each independent input.

## Application events

`App::build` constructs the interface without retaining the application in an event callback.
Handle page-local actions with page lifecycle callbacks. Controllers handle their own
events through `Controller::dispatch`; the bridge forwards remaining events to widgets. App-wide call, file and media runtime integration
will be designed separately; CHK has no generic app wrapper hook.

## Refreshing pages

`Page::watching` subscribes to AIR changes through its controller’s asynchronous listener. `ContractWatch::new`
watches one instance; `ListWatch::default` watches both new instances and changes to existing
members. Tuples combine sources, for example a chat room and the block list.

These watchers use published contract snapshots. AIR still applies every historical
action in order, and each applied update becomes available immediately, including during
catch-up. Snapshot readers combine already-applied changes into one refresh instead of
replaying queued notifications; they do not wait for the contract's final subscription
response. Changes arriving in separate refreshes can still appear progressively.
Local sends remain immediate. A new contract can show its initial shell while its history
loads; separate rooms are still discovered independently. Newly linked profiles retain
their separate `Air::loaded()` gate. No timer is added and no messages are skipped.

`PageView` receives navigation information before building a watched page, so
construction builds once. Subsequent notifications rebuild the page with the same
navigation and preserve message drafts. Notifications coalesce while a page is hidden;
reactivation reloads its snapshot before consuming a potentially lagged queue. Idle polls do not clone or compare contract
snapshots, and watched contracts no longer need `PartialEq`.

`PageView` owns its refresh builders directly, without an additional page wrapper.
Nested watchers share the same page view. Custom `PageBuilder`
implementations provide a cancelable `next()` future returning `Some(())` when a rebuild is
needed, or `None` when there are no further notifications. A cloned watched page refreshes
once on activation to reconcile changes that preceded its new subscriptions.

## Validators with changing dependencies

Ordinary closures remain valid form validators. When validity also depends on a
changing value, pass `Validator::watch(source, listen, validate)` instead. `listen` is an async
callback that borrows the source and returns its next update. The form checks
initially, after input edits, and when the source wakes it; no `TickEvent`, manual
refresh, or page rebuild is needed.

The validation callback receives `&Watched<S, U>`. It dereferences to the source, so Air instance
methods such as `pending()` and player methods such as `frame()` remain available.
For a source that delivers values only through updates, `latest()` returns the
last update, or `None` before the first update. The last update remains available
after the source completes and when the user edits an input again.

For example, a source delivering available amounts as `u64` can validate a number:

```rust
use chk::{Context, FormItem, Input, State, Validator, Watched};

struct Payment;
impl Payment {
    fn amount<S: Clone + 'static>(balance: S, listen: impl AsyncFnMut(&mut S) -> u64 + Clone + 'static) -> FormItem {
        let valid = Validator::watch(
            balance, listen, |_: &mut Context, balance: &Watched<S, u64>, state: State| {
                let State::Number(value) = state else {return Err(String::new());};
                let Some(available) = balance.latest() else {return Err(String::new())};
                match value.parse::<u64>() {
                    Ok(amount) if amount > 0 && amount <= *available => Ok(String::new()),
                    _ => Err(String::new()),
                }
            },
        );
        FormItem::new("Amount", Input::number("Amount"), Box::new(valid))
    }
}
```

For an Air instance, the listener can be `async |instance| instance.next().await`.
Sources and callbacks must be clonable because forms are clonable. Cloning a
validator follows the source's clone semantics and retains its last update;
updates themselves do not need to implement `Clone`. A player emits frame updates,
so a validator watching it runs as frames arrive. Change-listening futures must be safe to
cancel and recreate. When an optional source is absent or a one-shot source has finished,
the listener should await `std::future::pending()` until the component changes its source.

## Numbers with changing values

Use a plain value for a fixed display: `Display::currency(12.50, "Available")` or
`Display::number(42.0, "Items")`. For a changing value, pass
`Number::watch(source, listen, value)`. The display updates through `OnChange` and only
rebuilds its digit slots when the formatted text changes.

```rust
use chk::{Display, Number};

struct Balance;
impl Balance {
    fn display<S: Clone + 'static>(source: S, listen: impl AsyncFnMut(&mut S) -> f64 + Clone + 'static, initial: f64) -> Display {
        let number = Number::watch(source, listen, move |_, latest| latest.copied().unwrap_or(initial));
        Display::currency(number, "Available")
    }
}
```

The value callback receives `&S` and `Option<&U>`, where `U` is the listener's output. It reads
the initial value when the number is constructed and refreshes it when a display is built.
For an Air instance, the callback can read `instance.pending()`; for update-only sources, it can use
`latest`, which is `None` until the first notification. The last number remains
displayed after the source completes.

Sources and callbacks must be clonable. Cloning keeps the last received update
and follows the source's subscription semantics; updates need not be clonable.
Every dependency that can change the displayed number must notify the watched
source. Arbitrary getter closures are no longer polled each tick.

## Unread messages

`ListItem::with_badge(true)` displays a small brand-colored dot beside the title.
Orange watches rooms and `RoomReadState` instances to refresh these badges when messages
arrive or are read. Own messages and messages hidden from the reader do not count as unread.

`RoomReadState` stores a boolean per message ID in a private, per-reader AIR instance,
keyed by the room's instance ID. Missing flags mean unread. This preserves the existing
binary format of shared messages and delete actions, and keeps group members' read state
independent. Read-state instances are not shared and do not enable notifications.

The messages builder registers a page lifecycle `on_show` callback to acknowledge its displayed
history. Constructing a page does not mark it read, and background or hidden pages do not
acknowledge messages.
Refreshing an open conversation acknowledges newly displayed incoming messages; reopening
the app retains saved flags. Existing history has no flags until first opened.

## Typing indicators

`ChatRoom.typing` contains the AirNames currently typing. The composer sends
`ChatRoomAction::Typing(true)` when typing starts and `Typing(false)` when it stops.
Only the signing member's entry changes. Sending a message, declining a request,
or leaving a group also clears the relevant activity.

CHK observes the room and profile/block changes through `Watch`. It excludes your
own activity and blocked members, and supplies names for groups or unnamed
indicators for DMs. Pelican UI renders the indicators through `typing_panel`.
The composer lifecycle lives in `src/page/messages.rs`; there is no separate
activity contract or typing drawable in CHK.

Typing uses the room's normal notification settings for now. There is no expiry
field, so an interrupted connection can leave an entry until the next stop or send.

## Optional moderation

`Moderation` supplies shared reporting forms, acknowledgements, restrictions and appeals.
Apps opt in through `App::moderation() -> Option<ModerationConfig>`. Construct the
configuration with `ModerationConfig::new(id, app_name, authority, recipient)`;
`Moderation::get` uses it on first access. The default is `None`.
`Moderation::flow(&self, ctx, subject, kind)` builds the report or appeal flow from
that configuration. `action` adds a caller-supplied button label; message reports,
profile reports and appeals share the same flow. `status(&self, report)` reads the
report kind from the report and validates acknowledgement against the configured authority.
One stable ID replaces the app's scope struct and its separate ban/report/discovery methods.
Use different IDs for separate apps, even when one team moderates both.
`ModerationConfig` belongs to the shared `moderation` crate and is re-exported by CHK.
Its `export(path)` method writes public JSON settings for that crate's standalone
`moderation --config APP.json` executable. Signing keys and mail credentials stay on the server.
The new protocol requires migration of previously deployed scope-based state before rollout.

CHK’s media filtering lives in `src/moderation/media/`: the filter adapter, received-media
review and warning flow, and covered-message views.

Apps can provide
`App::media_filter(ctx: &Context) -> Option<moderation::media::LocalFilter>`.
The hook is always available and defaults to `None`. CHK gives the supplied filter to
`ReceivedMedia`, independently of whether `App::moderation()` is configured;
apps do not construct `Moderation` or wrap it in `Rc`.
`LocalFilter::new(&ctx.hardware, cache_namespace)`
takes a stable, app-owned namespace. CHK handles scanning, native-model loading,
progressive previews, and persistent verdict caching. The separate `moderation`
crate owns the shared protocol contracts and bundled model assets.
Filtering is configured through the app hook, without a CHK feature flag. Classifier dependencies
are part of CHK; models are initialized only when an app supplies a filter.
Native loaders use native models; platforms without a native loader use CPU models.
Loading and scanning failures do not silently change implementations or return clear verdicts.
See [model notices](../moderation/moderation/model-NOTICE.txt) for licenses and limitations.

Reports contain the reporter's and subject's AirNames, the selected reason, and
reporter-written details. Reporting from a message identifies the reported user
without copying the message's text, media, attachments, or metadata into the report.
Profile reports and appeals also contain no conversation content or room access.
Normal on-device filtering is unchanged.
Only a confirmed signed ban restricts sending. Apps retain their own terms,
moderator identity, and service deployment configuration.

The separate [moderation crate](../moderation) provides the AIR receiver,
SES/SMTP forwarding, and manual ban/unban commands without bringing CHK's UI
dependencies into the service. Its app wrapper
supplies branding, environment prefix, recipient, storage path, and protocol scope.
The existing report schema is unchanged; CHK submits an empty evidence vector.
The service retains evidence review for older clients and stored reports, but
reports from updated CHK apps have no attached content to classify.

`App::terms()` optionally returns `Vec<(String, String)>` sections, each containing
a title and terms text. `Application::interface` first checks whether the app supplies terms,
then calls `TermsOfService::accepted` for the current profile. It only sets up acceptance
handling and calls `TermsOfService::page` if acceptance is still required.
`TermsOfService::page(ctx, profile, terms, on_accepted) -> Page` constructs an ordinary content
page with the Agree action and account-switching controls; it does not decide whether to show it.
Apps returning `None` skip terms setup entirely, and accepted profiles skip page construction.
`TermsOfService` owns acceptance and profile ownership checks; it stores no app, drawable or
invitations and does not construct an interface. The page's lifecycle task waits for acceptance
and invokes the supplied callback. `Application` retains the app and invitations until that
callback requests the normal interface. Dropping the page drops its acceptance wait.
The persisted `terms_of_service_accepted` flag and
`ProfileAction::AcceptTermsOfService` remain part of the profile contract.
Returning `None` leaves startup ungated. Invitations are queued while terms are shown
and dispatched after acceptance, and saved-profile switching remains available on the terms screen.

## Platform Support

* Linux
* Windows
* macOS
* Android
* iOS
* Web

## Examples

Example applications demonstrating CHK are included in the repository. 

Developers are encouraged to explore these examples to understand how CHK structures applications and generates interfaces automatically.

## Discord

https://discord.gg/53ERRpS4S4

Join the Discord server to ask questions, discuss development, or share projects.

- Do not add assertion macros to CHK. Keep user-input validation with its owning operation.

- Apps do not expose a contract-registration hook. Feature usage requests contracts; account loading waits for them.
