# Order: architecture

This document describes Order 0.2.0 for Windows x64. See the [specification](spec.md), [design system](DESIGN.md), [release qualification](release-qualification.md) and [decision records](decisions/).

## Overview

Order is one Rust executable built with Tauri v2. It creates the launcher and popup at startup, opens a separate Settings window on demand, and supervises one child process for each agent in use.

```text
┌──────────────────────────── order.exe (Rust) ────────────────────────────┐
│                                                                          │
│  Shell            Window manager      Action runner      Agent service   │
│  tray, hotkeys,   summon, dismiss,    tasks, chat,       adapters,       │
│  single instance  placement, glass    native launch      threads         │
│                                                                          │
│  Attachment service     Notes & Vault module  Markdown renderer  Config  │
│  clipboard, drop,       PKM adapters, daily,  streaming blocks   TOML    │
│  capture, staging       tasks, Base64/links   to HTML                    │
│                                                                          │
└──────┬─────────────────┬─────────────────┬───────────────────┬───────────┘
       │ commands/events │ commands/events │ commands/events   │ JSON-RPC
┌──────▼───────┐  ┌──────▼───────┐  ┌──────▼─────────┐  ┌──────▼─────────┐
│ Launcher     │  │ Popup        │  │ Settings       │  │ Agent CLI, ACP │
│ web view     │  │ web view     │  │ on demand      │  │ child process  │
└──────────────┘  └──────────────┘  └────────────────┘  └────────────────┘
```

Two rules shape everything else:

1. **The key-press path stays in the web view.** Filtering, selection and draft edits run in the page. Explicit actions, including OPEN target review, call Rust.
2. **Rust owns everything durable or dangerous.** Files, processes, the clipboard, settings and threads are handled in Rust. The pages hold the active drafts and presentation state.

## Technology

| Layer | Choice | Decision |
| --- | --- | --- |
| Application shell | Rust, Tauri v2 | [ADR 0001](decisions/0001-stack.md) |
| User interface | TypeScript and Svelte 5 in WebView2, built with Vite | [ADR 0001](decisions/0001-stack.md) |
| Global hotkey | `RegisterHotKey` through Tauri's `global-shortcut` plugin | [ADR 0002](decisions/0002-global-hotkey.md) |
| Agent connection | Agent Client Protocol version 1 over stdio | [ADR 0003](decisions/0003-agent-integration.md) |
| Notes & Vault writes | Direct file access (Obsidian, Logseq, Zettlr, Foam, Plain Markdown) | [ADR 0004](decisions/0004-obsidian-write-path.md) |
| Markdown | `pulldown-cmark` in Rust, rendered block by block | [ADR 0005](decisions/0005-markdown-rendering.md) |
| Screen capture | GDI screen copy and a native overlay window | [ADR 0006](decisions/0006-screen-capture.md) |
| Paste and drop | Web-view events plus the WebView2 file bridge | [ADR 0007](decisions/0007-attachment-intake.md) |

## Repository layout

```text
Order/
├─ README.md
├─ docs/                    spec, architecture, decisions
├─ Cargo.toml               Cargo workspace
├─ crates/
│  ├─ order-core/           settings, registry and pure logic
│  ├─ order-app/            command planning, workspace resolution and conversations
│  ├─ order-agent/          agent adapters and the ACP client
│  └─ order-win/            Win32 helpers
├─ src-tauri/               the application binary
│  ├─ tauri.conf.json
│  ├─ capabilities/
│  └─ src/
├─ ui/                      web front end
│  ├─ launcher.html
│  ├─ popup.html
│  ├─ settings.html
│  └─ src/
├─ tools/                   private-desktop integration drivers and installer checks
└─ package.json
```

| Crate | Contents | Why separate |
| --- | --- | --- |
| `order-core` | Settings, action descriptions, PKM vault adapters and note writer, Markdown stream renderer, attachment model | Unit tests run in milliseconds with no window or web view |
| `order-app` | Typed submission planning, workspace resolution, conversation policy and responders, provider-neutral agent contract | Use cases run without Tauri or Windows process supervision |
| `order-agent` | ACP transport, session routing, process supervision | Testable against a scripted fake agent |
| `order-win` | Foreground and cloaking calls, monitor and DPI queries, clipboard formats, the file bridge, capture, job objects, native launches | Keeps `unsafe` Win32 code in one place |
| `src-tauri` | Tauri setup, commands, events, window presentation, thread transcript storage | Wires the crates to Windows and the web views |

## Processes and threads

| Process | Count | Lifetime |
| --- | --- | --- |
| `order.exe` | 1 | From sign-in or first launch until Quit |
| WebView2 browser, GPU and renderer processes | One shared browser process and a renderer for each open web view | Launcher and popup stay resident. Settings creates its web view on demand |
| Agent CLI in ACP mode, such as `copilot --acp` | One per agent in use | Starts on the first request that needs it, a question or the model list, and stays running |

The agent process is placed in a Windows job object that terminates its members when Order exits, so no agent outlives the app, even after a crash. The job handle is created non-inheritable: if a child held a copy, the job would stay open after Order died and nothing would be terminated.

Threads inside `order.exe`:

| Thread | Work | Rule |
| --- | --- | --- |
| Main | Window messages: hotkey, show and hide, tray, window moves | Never does file, process or network I/O |
| Async runtime pool | Agent connection, file reads and writes, settings watcher, Markdown rendering | File writes go through the blocking pool |
| Agent reader and writer tasks | One pair per agent process: lines from stdout are parsed and dispatched; requests are queued to stdin | The reader never blocks on the UI |

## Windows

The launcher and popup are declared in `tauri.conf.json` and created hidden at startup. Settings opens on a worker thread when requested. Closing Settings destroys its web view after the editor checks for unsaved changes.

| Property | Launcher | Popup | Settings |
| --- | --- | --- | --- |
| Label | `launcher` | `popup` | `settings` |
| Decorations | None | None | Windows title bar and resize controls |
| Transparent, with a compositor backdrop | Yes | Yes | No |
| Always on top | Yes | Yes | Only while focused, to appear above the launcher |
| In the taskbar and Alt+Tab | No | No | Yes |
| Takes focus when shown | Yes | Only when requested | Yes |
| Tauri drag-and-drop handler | Disabled, so the page receives HTML5 drop events | Disabled | Disabled |
| Created | At startup | At startup | On demand |

**Notices.** The popup window also displays notices. Its page has two layouts. When no thread is showing, the window is sized to one strip in the popup's corner, shown without activation, and hidden again when the notice expires. When a thread is showing, the strip is drawn along the top edge inside the popup. Windows toast notifications are not used because an unpackaged app needs extra registration to send them.

### Window manager

The host coordinates focus, visibility and placement through the native window layer.

| Function | Steps |
| --- | --- |
| `summon()` | Record the time. Choose the monitor and position in physical pixels. Move the cloaked window there. Remove the cloak. Take the foreground. Move focus into the web view. Emit `order-summoned` |
| `dismiss()` | Cloak the window, return focus to the previous application, prepare for the next reveal and emit `order-hidden` |
| `present_popup()` | Position the popup. Show it without activating it |
| `summon_chat()` | Reveal or focus the launcher for an explicit conversation shortcut. Keep an existing launcher epoch and draft when it is open |

Mechanisms, each measured before the build:

- **Hide method.** Cloaking with `DWMWA_CLOAK`, as Command Palette does. At start-up the window is shown once while cloaked, with `DWMWA_TRANSITIONS_FORCEDISABLED` set. `dismiss()` cloaks it, calls `ShowWindow(SW_HIDE)` so that Windows activates the previous application, then `ShowWindow(SW_SHOWNOACTIVATE)` while still cloaked. `summon()` removes the cloak. This halves the median against plain show, because showing a window activates it and costs about 10 ms before the foreground can be taken. A cloaked window does not catch clicks.
- **Taking the foreground.** `SetForegroundWindow` directly after the hotkey message, which Windows permits for a registered hotkey, then `MoveFocus` on the WebView2 controller. Not Tauri's `set_focus()`, which injects an Alt key press when `SetForegroundWindow` fails. The input nudge is not used: it did not help.
- **Escape.** The launcher hides on Escape key-up, not key-down. Otherwise the previous application receives the rest of the key press: a full-screen browser left full-screen.
- **State while hidden.** The hidden or cloaked page is not throttled. Content it changes while hidden is on screen in the first frame after a summon, so the launcher prepares its next state (draft, list position) on dismiss. It stops animations and timers while hidden.
- **Showing without activation.** `ShowWindow` with `SW_SHOWNOACTIVATE` on the popup's window handle. Keyboard focus stays in the launcher, and a click on the popup activates it.

### Losing focus

The composer evaluates the blur policy, where the current draft and panel already live. DOM blur and native activation events initiate a 30 ms check. Rust reads the current mouse-button state. The page defers dismissal during a held-button drag, honours the configured blur policy and keeps a nonempty draft dimmed by default. Returning focus cancels a pending check.

The native dismissal command rechecks the summon generation, foreground HWND and mouse buttons. It retains an active launcher draft while Settings has focus. The composer defers blur dismissal during intake and the file chooser. Chips count as draft content. Capture owns the hide/restore cycle while its overlay is active.

**Focus after a drop.** The page snapshots the transfer, then calls `focus_after_drop` to focus the launcher through its normal summon path. Enter can submit immediately after an Explorer drop.

### Placement

Positions are computed in physical pixels from the target monitor's work area and DPI at each summon. With the default `top = "center"`, the top edge is placed so that the launcher at full height would be centred on the work area; a number places the top edge at that fraction of the work area's height. Remembered positions are stored per monitor arrangement, keyed by the set of monitor device names and resolutions, as a fraction of the work area. A stored position is ignored if less than half the window would be on screen.

### Appearance

The launcher and popup have transparent WebView2 surfaces. [Windows appearance code](../crates/order-win/src/shell/appearance.rs) requests the transient Acrylic backdrop and extends the frame over the client area. It tracks the system app theme, checks the Windows transparency preference and supports the accent-policy backdrop for compatibility. The solid setting or disabled Windows transparency produces an opaque surface. Settings uses an opaque surface with the same palette.

The [host](../src-tauri/src/appearance.rs) reads the [Windows accent color](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmgetcolorizationcolor). Each window listens for changes and obtains the initial appearance on startup. [Tokens](../ui/src/tokens.css) mix the accent with a neutral base and place one flat tint over the native backdrop. The tint control ranges from the minimum readable opacity to solid. The older `refraction` key remains readable for configuration compatibility.

[Contrast tests](../ui/tests/contrast.test.ts) cover the light and dark token sets, code highlighting, selected rows, status colors, the extremes of the backdrop and the accent mix. They use the [WCAG AA minimum for normal text](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) of 4.5 to 1. The tests measure text and color pairs. An accessibility review also needs keyboard, pointer and assistive technology checks.

## Front end

One Vite project builds the launcher, popup and on-demand Settings window. Each uses Svelte 5 runes. The launcher owns ordinary and conversation drafts. The popup displays answers, tool activity and request summaries. The Settings window owns a draft until its proposed changes pass host validation.

| Module | Responsibility |
| --- | --- |
| `ui/src/state.ts` | The input state machine as a pure function: `(state, event) → state`. No DOM and no IPC, so it is unit tested directly |
| `ui/src/match.ts` | Fuzzy matching and ranking of actions and rows |
| `ui/src/requests.ts` | Selects the failure recovery route using the submission's original epoch and draft |
| `ui/src/Launcher.svelte`, `launcher-controller.svelte.ts` | Compose the view and own cross-feature draft transitions. Each feature declares the narrower set of commands and reads it uses |
| `ui/src/launcher-draft.svelte.ts`, `launcher-effects.svelte.ts`, `launcher-input.svelte.ts` | Own drafts and expiry, execute reducer effects and route input and composition events |
| `ui/src/launcher-types.ts` | Translate tagged identities to opaque selection keys and recover the current wire identity before IPC |
| `ui/src/ResultList.svelte`, `ui/src/results.ts` | Shared accessible list, row identity and keyboard selection for actions, Ctrl+K, pickers, DONE, CALC and workspace search |
| `ui/src/note-draft.ts`, `ui/src/NoteReview.svelte`, `ui/src/CompletionComment.svelte` | Scoped page-text review and a separate comment field bound to a selected task |
| `ui/src/Chooser.svelte`, `ui/src/pickers.ts` | Workspace, model and history sources and nested picker lifecycle |
| `ui/src/task-feed.ts` | DONE loads, watch notifications and cancellation scoped by launcher epoch and workspace revision |
| `ui/src/search-feed.ts`, `ui/src/search-results.ts` | Debounced workspace search, batch reconciliation, result presentation and row actions |
| `ui/src/calc.ts` | Bounded local arithmetic evaluator for the CALC preview |
| `ui/src/Chips.svelte`, `ui/src/intake.ts` | Attachment chips, paste, drop and the launcher file bridge |
| `ui/src/chat.ts` | Applies numbered thread events and snapshots to the popup's conversations |
| `ui/src/ConversationBar.svelte`, `ui/src/ElicitationReview.svelte` | Thread drafts, permissions, structured questions, answer review and thread actions |
| `ui/src/Popup.svelte`, `ui/src/PopupInput.svelte` | Present streamed answers without activation. On request, focus a reply, approval or form scoped to this popup |
| `ui/src/Notice.svelte` | The notice strip, alone or along the top of a thread |
| `ui/src/Settings.svelte`, `ui/src/settings-model.ts`, `ui/src/CommandSettings.svelte` | Track unsaved drafts and conflicts. Search one inventory and edit or preview a command by target type |
| `ui/src/tokens.css` | Define light and dark surfaces, typography, spacing, window tint and accent for all three windows |
| `ui/src/types.ts` | Payload types generated from the Rust definitions by `npm run types` |
| `ui/src/glass.css` | The glass style sheet for the launcher and popup |

**Why the state machine is in the page.** The catalogue is small: a few dozen actions, the workspaces, and at most a few hundred task rows. Filtering it in the page keeps a key press to a single frame with no inter-process call, and avoids the dropped-keystroke and stale-result faults recorded for other launchers.

**Input methods.** The composer tracks `compositionstart` and `compositionend` and checks `isComposing` on every key event. While composing it forwards nothing to the state machine except text changes.

**Latency reporting.** After `order-summoned` the page focuses the text field. An animation frame and a posted message precede `report_painted`. Rust logs elapsed time since the shortcut handler and whether the composer had focus.

## Commands and events

The application manifest and invoke handler list the host commands. Window capabilities restrict each command. `npm run check:commands` checks those lists. The type generator emits the launcher catalogue, submissions, workspace search, conversation and settings payloads into the shared TypeScript declarations. [Manifest](../src-tauri/build.rs) · [Invoke handler](../src-tauri/src/lib.rs) · [Capabilities](../src-tauri/capabilities/) · [Type generator](../crates/order-app/examples/shell_types.rs) · [TypeScript declarations](../ui/src/types.ts)

### Main flows

| Surface | Commands and events |
| --- | --- |
| Launcher | `get_catalog` on startup, then `order-catalog` for refreshes. `launcher_ready` unlocks the first summon. `order-summoned` carries the epoch. `order-hidden` carries the epoch, time and the accepted submission ID when applicable. `dismiss_launcher` checks the epoch. |
| Task picker | `list_tasks` takes the launcher epoch, request generation and workspace revision and returns recent rows with opaque IDs. `order-tasks-changed` carries the active watch generation. `release_tasks` retires that generation and its watcher. |
| NOTE page review | Launcher-only `preview_page` takes the launcher epoch and an HTTPS URL and returns the final source URL and plain text. |
| Workspace search | `start_search` sends committed text and mode with the launcher epoch, generation and workspace revision. `order-search-batch` carries numbered hits and a terminal status. `cancel_search` retires a generation. `activate_search_result` takes the same scope, one opaque row ID and an offered verb. |
| Configured commands | `run_command` activates an eligible command. `preview_command` and `confirm_command` issue and consume a one-use review for the same plan. `discard_command_preview` invalidates a review. The launcher subscribes to `order-command-activity` before requesting `command_activity_snapshot`. Revisions protect against startup races. Each run has its own ID and cancellation. |
| Workspace and history | `workspace_list`, `select_workspace`, `add_workspace`, `list_models`, `select_model`, `history_list` and `history_open` |
| Launcher intake | `attach_clipboard`, `attach_bytes`, `attach_url`, `attachment_preview`, `remove_attachments`, `start_capture` and `focus_after_drop`. Native file transfers use the WebView2 bridge and `order-file`. |
| Conversation bar | `chat_bar_get` returns summaries, a surface grant and live requests. `chat-bar-changed` invalidates the summary. `chat-bar-opened` enters a thread. Selection and exit renew or revoke authority. File and capture intake remain in the bar. |
| Popup | `thread-event` carries numbered changes. `chat-changed` and `chat-resync` request a snapshot. The window presents answers without taking focus. A deliberate reply or response action obtains a thread-scoped grant. The host validates the sending window, grant, current turn and live request. Returning to the bar ends popup input. |
| Settings | `open_settings` is available to the launcher. Settings alone can load, save, preview or stage a prompt or configured command test, open the config in Notepad, browse for allowed paths and close the editor. `order-settings-test-command` stages a launcher draft for review. The title bar sends `order-settings-close` to the editor. `order-settings-changed` signals a new disk revision. |

### Host state

The [runtime](../src-tauri/src/shell/runtime.rs) keeps configuration, workspace preferences and the current launcher's acceptance checks in one guarded state. Launcher presentation moves through loading, hidden, visible and capturing. Capture retains the original epoch. A new summon invalidates old reviews, search sessions and picker state. State transitions return work for the caller to perform after releasing the guard. [Desktop presentation](../src-tauri/src/shell/presentation.rs) handles window placement, notices and measurements separately. Attachment storage, script execution, notes and conversations have distinct owners.

## Actions

[Settings::compile](../crates/order-core/src/settings.rs) validates the file and builds an [ActionRegistry](../crates/order-core/src/catalog.rs). One immutable configuration snapshot holds settings and definitions. Each descriptor supplies a typed identity, a kind, an input mode, an attachment policy, an optional fallback label and available operations. The launcher receives these descriptors with the agent's display name. Only Settings receives editable templates.

The [settings adapter](../crates/order-app/src/settings/wire.rs) projects the typed schema into camelCase IPC. It only renames known fields and enum values. User-defined IDs and literal arguments pass unchanged. [Configuration loading](../crates/order-core/src/settings/file.rs) reads the TOML, resolves launcher names and tagged IDs, and maps sparse overrides to [typed built-in settings](../crates/order-core/src/settings/actions.rs). [Document editing](../crates/order-core/src/settings/edit.rs) preserves comments and formatting outside the edit and tags ambiguous launcher IDs on save.

1. The launcher matches aliases or rows locally. Picker operations open a nested chooser. When it closes, focus returns to the draft's caret and its chips stay attached. DONE filters watched snapshots through the same list. A missing definition keeps the draft visible and disables submission.
2. Enter chooses the primary verb. Ctrl+Enter and the secondary panel item use the same optional verb. `saveAndOpen` requests Obsidian after a note write. `continueLatest` follows a workspace conversation.
3. The [builtin registry](../crates/order-core/src/catalog/builtins.rs) assigns a capability to each action. The [launcher adapter](../ui/src/launcher-types.ts) translates the local draft into a tagged host request for a note mutation, chat turn or native handoff. A task completion carries its task identifier and optional comment. OPEN takes either text or a single attachment. The [planner](../crates/order-app/src/submission.rs) validates the chosen operation. The [host](../src-tauri/src/commands.rs) checks the epoch and workspace revision before dismissing the submitting draft.
4. Note writes and native handoffs run on workers. Chat retains its attachment batch for the thread. The hide event clears the accepted draft from the composer so the next summon can accept input during the operation. On failure the launcher offers the saved draft through Ctrl+K and retains the current draft when the user restores it. A note failure can reopen its original draft immediately while that epoch is still hidden. The original note submission ID is retained for a retry.

### Workspace and arithmetic

SWITCH opens the workspace picker. Its default order follows workspace recency. Filtering ranks workspace names ahead of path matches and offers Add folder. Selecting a workspace updates the catalog and the task and search scopes while keeping the draft.

The [workspace identity registry](../crates/order-app/src/workspace/identity.rs) persists UUIDs in `state.json`. Selection, recency and per-agent preferences follow these identities. Exact matches take precedence over renames. A unique directory match can preserve a renamed workspace. Restoring a saved conversation also checks its recorded working directory. Reusing a name for another path cannot transfer an old workspace’s permissions.

CALC previews a bounded arithmetic expression locally and reports errors under the composer. Enter, the result row and the Copy result command copy the displayed value through the clipboard. The calculator has no host submission.

### Workspace search

FIND searches filenames. GREP searches literal text and shows one row per matching line. Both match without case sensitivity inside the active workspace. The shared result list shows workspace-relative paths, line snippets and progress. Truncation and the skipped count stay visible while results scroll.

The page waits 60 ms after committed text input. It retires the old generation on edit, action or workspace change, IME composition, picker entry, and hide. Each search is scoped to the launcher epoch and workspace revision. The feed buffers out-of-order batches until the next sequence arrives, and fails a stream if it stops responding. Within the same query, selection follows the displayed path and line. Each rendered row also carries its generation so a new result cannot activate through the old DOM row.

The [application scanner](../crates/order-app/src/search.rs) honors `.ignore` and `.gitignore` and skips hidden and generated directories and reparse points. GREP skips binary and oversized files. The `[search]` limits bound traversal, reads, batch size, snippet length and hits. Two disk workers and one replaceable pending search slot isolate the shell from a slow scan. The host keeps the real path and file stamp behind each opaque row ID and revalidates the file and any matched line before acting. [Search IPC and worker routing](../src-tauri/src/search.rs)

Enter runs the first verb offered by the selected row. FIND uses the default application for supported documents, VS Code for known source files and Explorer reveal for other files. GREP goes to the matched line in VS Code. Ctrl+K binds its file actions to the row shown at the time the panel opens. It can reveal, copy the location or attach the file to a chat draft. The attachment opens for review as a chip with the workspace-relative location in the composer. A separate Enter sends the chat turn.

### Native commands

SHOW opens the active workspace in File Explorer. CODE opens that workspace in Visual Studio Code. Enter runs a selected root row, while Tab or alias plus Space puts the action in the composer. Both commands require an empty input and no attachments. Set `[editor] code = "auto"` for discovery or supply an absolute path to `Code.exe`. When discovery fails, CODE offers an executable picker for that launch.

OPEN accepts one HTTP or HTTPS URL, one existing document inside the workspace, or one explicitly attached local document. Browser drops with a web target insert the URL into the composer. Enter asks the launcher-only `preview_open` command for the canonical target. The second Enter confirms the displayed target. The host binds it to the input, attachments, workspace revision and epoch, then resolves it again before handoff. An edit, hide or workspace revision change clears the review. OPEN uses a document allowlist and rejects executable, script, shortcut, device and network paths.

Built-in names are plain strings such as `show`, `code` and `open`. A tagged `ActionId` distinguishes a built-in from a user command of the same name. Built-ins with fixed aliases own their name; the others yield it to a same-named command and keep only a preferred alias. Each `NativeOperation` carries a typed target to the Win32 adapter. [Application launch types](../crates/order-app/src/launch.rs) · [Win32 adapter](../crates/order-win/src/launch.rs)

[Shortcut registration](../src-tauri/src/shortcuts.rs) reserves additions before releasing old chords. The active binding map routes callbacks, so a swap reuses existing registrations. Registration failure rolls back successful operations before the configuration changes. At startup a popup conflict still allows the launcher to register independently.

### Configured commands

The [registry](../crates/order-core/src/commands.rs) compiles prompts, apps, scripts and URL templates. The launcher edits arguments inline and sends one request to the [command planner](../crates/order-app/src/commands.rs). Free-text and named prompts follow the same planning path. One expansion inserts field values literally. Prompt overrides affect only the chosen command. The same planner constructs fixed executable arguments or encoded URL components.

The [host](../src-tauri/src/registered.rs) obtains the current compiled configuration from memory. For a reviewed run it binds the launcher epoch, workspace, configuration, exact arguments and attachment IDs. External values are read on request and frozen for confirmation. Before handoff the host checks the disk revision and verifies reviewed file identities and modification stamps. Detached apps receive original local attachments. Supervised scripts hold staged attachment leases until the process tree stops.

The [script index](../src-tauri/src/settings/scripts.rs) reads bounded [header metadata](../crates/order-app/src/script_headers.rs) from explicitly trusted directories, without starting an interpreter. Each directory has a configured absolute interpreter. Entries stay separate from the editable TOML registry. Discovery rejects links, limits scan size and reports conflicts. Discovered scripts always require review.

The Windows adapter starts scripts suspended, assigns a kill-on-close job, and resumes the interpreter on a worker. It terminates the job on Stop, after 30 seconds, or when the root process exits. The [activity registry](../src-tauri/src/registered/activity.rs) allows three supervised scripts concurrently, each with its own stop flag and result. A slot remains occupied until cleanup finishes. If Windows takes longer to finish stopping a tree, the result reports the error and the worker retains its leases while Windows finishes. The worker captures up to 16 KiB per stream and escapes control characters before the launcher displays or copies the result. [Windows script adapter](../crates/order-win/src/registered/script.rs)

### Script output

The [delivery adapter](../src-tauri/src/registered/output.rs) resolves the output destination at review time. After a successful script it checks that the configuration, active workspace and submission still match the review. Cancellation, truncated output, an unsuccessful exit or a missing target leave the result in command activity. A failed delivery keeps the text available to copy.

* Clipboard and manual copy use the same Windows Unicode text writer. The launcher owns the open clipboard while Windows takes ownership of the text buffer.
* Paste captures the foreground window and focused control before showing the launcher. A real target expires on focus loss. Delivery checks the original identities and focus before sending text to that control. Native edit controls can accept multiline replacement. Other controls receive one line of text, and the receiving application decides how to handle it. [Windows text target](../crates/order-win/src/text_target.rs)
* Prompt starts a new ASK turn through the current workspace agent. The current conversation and the script's input files stay separate.
* Note uses the note service for the reviewed vault, date and heading. If the destination changes before the command finishes, delivery stops.

## Attachments

Each chip exposes an opaque ID, display name, media type, size, directory flag and optional raster thumbnail. The host [attachment store](../src-tauri/src/intake/store.rs) owns the source path. The bridge, clipboard and capture adapters acquire sources independently. The host leases the ordered IDs for each submission and retains their files until publication finishes.

**Staging.** Paste, snips, virtual files and temporary browser paths use owned files under `%TEMP%\Order\staging\draft-*\`. Ordinary paths are read at submit time. Removing a chip, clearing or expiring a draft, and a successful save release its staged files. A failed submission retains the draft for retry. On startup, Order checks staging leases and cleans abandoned asset files. ASK archives thread-owned attachments through the history writer.

**Clipboard.** Plain text follows native text editing. For file and image paste the host tries a file list, PNG, then DIBV5/DIB. Decoding runs after the clipboard is released. Ctrl+V also checks native formats when WebView2 emits no paste event.

**Drop.** The page's `drop` handler sorts the `DataTransfer` contents:

| Content | Handling |
| --- | --- |
| `File` objects with a path on disk | The page sends a tagged string and file object to the WebView2 bridge. Rust opens a temporary source before its callback returns |
| `File` objects with no path (virtual files from a browser) | The page reads the bytes and calls `attach_bytes` |
| An image URL with no file | `attach_url` downloads it; see below |
| A link or plain text | Inserted into the text field |

A dropped file whose path lies in a temp directory is copied into staging at once, because Firefox deletes the temporary file behind its image drags after a short time. NOTE also inserts the source URL when a browser image supplies one.

**Images by URL.** `attach_url` fetches the image in Rust and stages it. It accepts only `http` and `https`, follows at most 5 redirects and never one from `https` to `http`, runs at most two downloads at once, makes the saved file name safe for Windows, keeps the data only if it decodes as an image, whatever media type the server declares, and gives up after 10 seconds or 20 MB. On any failure it returns an error and the page inserts the URL into the text field instead. The request carries no cookies, so an image behind a sign-in fails and takes the same fallback.

**Capture.** `start_capture` hides the launcher and popup, runs the capture, stages a PNG, restores the launcher and returns the attachment. See [ADR 0006](decisions/0006-screen-capture.md).

## Notes & Vault module

The application [note service](../crates/order-app/src/notes.rs) binds input to a provider operation for tasks, notes, answer saves or script output. The [vault provider](../crates/order-app/src/notes/obsidian.rs) owns vault-specific binding and journaled writes across Obsidian, Logseq, Zettlr, Foam, and plain Markdown folders. The shell injects the provider and supplies attachment inputs. `order-win` implements replacement with backup for existing files and no-overwrite rename for new files. Tests exercise both a fake provider and disposable filesystem fixtures.

Order resolves `vault.path` on demand (falling back to `~/Documents/Order Notes` when `path = "auto"` and no Obsidian registry exists). DONE orders notes by descending date and rows by descending line. Rust keeps the revision and surrounding lines for each selectable task. The launcher filters locally and preserves selection by identity on refresh. A missing identity clears selection, including when the only remaining row would log a new completion. Enter during loading leaves the draft open. Targeted filesystem notifications invalidate the visible picker. It also reconciles every 15 seconds while open for missed events and midnight rollover.

Ctrl+K opens a separate comment field for a selected nonrecurring task. The planner keeps the filter outside the completion action. The writer revalidates the task before publishing a single edit containing the new checkmark, configured stamp and optional comment. Recurring Obsidian Tasks items hand off to Obsidian.

NOTE saves timestamped Markdown (configurable via `vault.note_template`) with links, embeds, or inline Base64 images under the configured capture heading. **Include page text…** requests a bounded [HTTPS preview](../src-tauri/src/intake/page.rs). The host checks the destination and each redirect, and returns plain text and the source URL. The launcher discards replies after a draft change, hide or workspace switch. **Include excerpt** appends literal quoted text to the editable draft, while **Keep link only** retains the original URL. An unchanged retry uses the approved Markdown already in the draft.

Note I/O runs on the blocking pool after dismissal. The local submission time pins the note date. A retry preserves the writer's submission ID and journaled intent. Ctrl+Enter opens the resolved note via the configured `vault.open_with` target after publication. A launch failure after a successful save produces a warning and completes the write request.

| Component | Responsibility |
| --- | --- |
| `VaultLocator` | Resolves `vault.path` and `vault.kind`: checks `%APPDATA%\obsidian\obsidian.json` for Obsidian, detects `.obsidian/`, `logseq/config.edn`, `.vscode`/`.foam/`, or falls back to plain Markdown (`~/Documents/Order Notes`) |
| `VaultSettings` | Reads PKM metadata (`daily-notes.json`, `app.json`, Periodic Notes, `logseq/config.edn`, `.vscode/settings.json`) and applies `[vault]` overrides |
| `DateFormat` | Formats a date with supported Moment.js and Java/ISO tokens (`YYYY`, `yyyy`, `MM`, `dd`, etc.); rejects unsupported locale tokens |
| `DailyNote` | Computes today's path; creates the note from the configured or discovered template when missing |
| `TaskScanner` | Finds checkbox (`- [ ]`) and Logseq (`- TODO`) task lines with their line numbers, skipping fenced code blocks and front matter |
| `NoteEditor` | Inserts lines under a heading; toggles a single task marker |
| `AttachmentPlacer` | Resolves the attachment folder, picks a free name and copies files, or encodes images inline as Base64 data URIs when `image_embed = "base64"` |

**Opening a note.** Depending on `vault.open_with` (or auto-detection for the vault kind), Order opens the note via an `obsidian://open` or `logseq://` URI built strictly from the canonical vault path, in VS Code, in the Windows default Markdown app, or revealed in File Explorer—never from text an agent or web page supplied.

### Write procedure

Used for every change to a note.

1. Serialize Order submissions per note. Snapshot its original bytes or record that it is missing. Resolve the selected checkbox against that revision. Keep the BOM and preserve the original bytes outside the edit.
2. Plan free attachment names under the per-vault lock. Persist the paths and content hashes in a receipt. Stage and flush the edited note, then publish complete asset files with no-overwrite renames. If an external writer takes a name, rebuild the pending note with a free name. Retries reuse matching copies. The note journal records the submission intent, original and proposed content hashes, candidate and backup.
3. Re-read the destination and compare bytes. A changed revision requires recomputing the edit. For a new note, publish by a same-volume rename that fails if the destination already exists. If another writer created it first, re-read it as an existing note.
4. For an existing note, try `ReplaceFileW` with a unique same-volume backup. Compare the displaced bytes in the backup with the snapshot. A difference means an external save raced publication. Keep both versions, surface the conflict and stop automatic retries. After a verified success, remove the backup and release staging.
5. Keep the draft on failure. If publication returned an ambiguous error or the process restarted mid-write, inspect the note, candidate and backup before enabling Retry. Report their locations when reconciliation needs user input. A retry must never append the same accepted submission twice.

The procedure was exercised with short writes, same-length edits, sharing violations, recovery after interruption and Obsidian's watcher. Treat ambiguous publication as a recoverable conflict. [Windows file replacement](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew)

### Inserting under a heading

1. Find the heading line by exact text at any level, outside code blocks.
2. The section ends at the next heading of the same or a higher level, or at the end of the file.
3. Insert after the last non-blank line of the section. Keep one blank line before the next heading.

## Agent service

### Adapter interface

The shell builds provider-neutral text, image and file parts. `AgentAdapter` prepares a provider and opens or resumes an `AgentSession` in a pinned working directory. The session takes a prompt, an event listener and a cancellation token. Events carry text, thoughts, tool updates, foreground idle, tool permissions and structured forms. Requests carry a one-use response channel and a token the adapter closes on expiry, stop, prompt completion or disconnect. ACP wire messages, executable lookup and Windows process supervision live in `order-agent`. [Adapter contract](../crates/order-app/src/agent.rs)

[Provider profiles](../crates/order-core/src/providers.rs) supply startup arguments, discovery rules, permission modes, sign-in hints and the Copilot session-event flag. The built-in table describes Copilot, Gemini, Claude and Codex. The same ACP transport accepts custom profiles with an absolute entry point. Workspace and prompt references resolve against the loaded profiles. History keeps the original agent ID and display name so the transcript stays readable when a profile goes away.

T3 Code separates provider-specific extensions from its orchestration adapter. Its Claude adapter uses the Claude Agent SDK and its Codex adapter uses the app-server protocol. Orca's shared ACP server routes requests by provider session ID and removes inherited permission overrides when launching Copilot. Order uses the same routing boundary and keeps its popup thread ID independent of the provider session ID. [T3 Code provider adapter](https://github.com/pingdotgg/t3code/blob/7305e2241deef5038797fb67f9b2f3315befd463/packages/provider-core/src/server/ProviderAdapter.ts) · [Orca Copilot launch spec](https://github.com/stablyai/orca/blob/bb4b5cd69748cb0e5110f6b56dc62f3700e493f3/src/main/copilot/copilot-acp-launch-spec.ts)

### ACP client

| Part | Behaviour |
| --- | --- |
| Supervisor | Resolves the CLI path. Starts the agent's ACP command, for Copilot `copilot --acp --no-auto-update`, with stdio pipes and no console window. For Copilot, removes `COPILOT_ALLOW_ALL` and `COPILOT_ASSISTED_APPROVAL` from its environment. Starts a fresh server on the next request after an exit |
| Connection | Reads UTF-8 JSON lines and matches responses to outgoing request IDs. Dispatches notifications by session ID. Incoming requests have their own ID space. Reply to an unsupported request with JSON-RPC error `-32601` and ignore unknown notifications. A closed pipe fails outstanding calls |
| Handshake | `initialize` with protocol version 1 and form elicitation support. Copilot receives its idle-event subscription. Agent tools use the CLI's own file-system and terminal access. |
| Sessions | Create a session in the chosen workspace on the first submitted turn, because closing an unused session leaves a provider state directory. Keep the process and handshake warm |
| Library | The `agent-client-protocol` crate handles JSON-RPC over stdio. The adapter receives the Copilot idle extension through its untyped notification handler. |

| Protocol message | Portable event |
| --- | --- |
| `session/update` with `agent_thought_chunk` or `agent_message_chunk` | `Thought` or `Text` |
| `session/update` with `tool_call` or `tool_call_update` | `Tool` |
| `session/request_permission` | `Permission` with offered IDs |
| `elicitation/create` in form mode | `Elicitation` with validated fields |
| Copilot `assistant.idle` | `Idle` |
| Response to `session/prompt` | Completion with the returned stop reason |

### Sending an ASK

1. Capture the workspace, draft and submitting monitor at Enter. For a new thread call `session/new` with the absolute workspace directory on the warm connection. A follow-up uses the thread's stored workspace and provider session ID. A launcher follow-up with no thread in that workspace starts one there.
2. If the thread specifies a model, `session/set_config_option`.
3. Build the prompt: a text block, an image block for each image (base64, downscaled if larger than the configured edge length), and a `resource_link` for each other file.
4. Send `session/prompt`. Forward events to the thread.

### Permission policy

| Policy | Implementation |
| --- | --- |
| Ask | The user can decide a request in the bar or activate the popup to respond. The selected option ID is sent unchanged. Hiding a surface leaves the request pending. |
| Deny requests | The service answers every permission request with the offered `reject_once` option, or the ACP `cancelled` outcome if it is absent, and records it in the thread |
| Allow all | The adapter selects an advertised native option or session mode. Copilot uses `allow_all=on`, Claude uses `bypassPermissions`, Codex uses `agent-full-access` and Gemini uses `yolo`. An unavailable mode fails before prompt dispatch. |

The bar rechecks the stricter of original and current workspace policy before answering. Tightening to deny resolves pending permissions. Leaving allow-all invalidates the old session and stops its active turn. Cancelling a turn closes its pending requests, sends `session/cancel` and still accepts final tool updates. If the process must be stopped, other active sessions on that connection become interrupted and require explicit retry.

The prompt response's `stopReason` decides the turn's status. `end_turn` completes it, and so does `cancelled` after Copilot's `assistant.idle`. `refusal`, `max_tokens` and `max_turn_requests` mark the turn failed with an explanation, so it can be retried. Every setup request has a deadline (60 s to open a session, 30 s to change its model or mode), and an agent that misses one is restarted.

### Structured questions

The client advertises `clientCapabilities.elicitation.form` for non-sensitive answers. It supports bounded flat fields for strings, numbers, integers, booleans and named single or multiple choices. Host validation checks offered values, required fields and schema limits before consuming a response. The bar and activated popup share review, editing and response controls. Accepted field values are sent to the active session. Order keeps the question and outcome in the transcript. URL mode remains disabled. Agents can still ask in prose and receive a normal reply.

The adapter binds each request to the originating connection, session and active prompt. The portable conversation state binds one responder to the host thread and turn using an opaque request ID. A request is consumed once, with a five-minute expiry. Prompt completion, stop, disconnect and expiry invalidate it. History replay has no live responders. [Conversation state](../crates/order-app/src/chat.rs)

### Threads

The host snapshots the workspace, model preference and permission policy when a new thread starts. TOML supplies the defaults and state.json holds the selected workspace, recent folders and per-workspace model selections. Opening the model picker requests the provider’s advertised choices. Providers advertising `session/options` can supply these choices without creating a session. Otherwise Order retains the discovery session for the next question in the same directory.

```text
%LOCALAPPDATA%\Order\threads\<thread id>\
├─ thread.json        version, title, workspace path, agent, initial settings and timestamps
├─ events.jsonl       user turns and transcript records, one per line, in order
├─ attachments\       durable image copies keyed by attachment ID
└─ staging\           temporary non-image copies from outside the workspace
```

- The append-only event log records raw Markdown deltas, user turns, attachment descriptors, tool activity, permission decisions, completion status and the provider session checkpoint. Replay feeds raw text through the same renderer used for live output. Reading history works offline.
- A single background writer orders durable records, flushes completed turns and retries writes within a bounded backlog. Writer failures surface in the bar, popup and tray. If the backlog cannot preserve a complete transcript, the saved prefix remains readable and the affected thread cannot continue. A truncated final event is discarded on the next append. An interrupted ACP turn has a compatible failed record with an optional interruption marker.
- Ctrl+S in the bar sends the completed turn’s original Markdown through the journaled daily-note writer. Its receipt is scoped to the vault, turn and date.
- On restart, a saved allow-all thread requires matching permission in the current workspace configuration. A deny policy in either the saved or current workspace takes precedence.
- To continue a thread whose session is no longer open, the service calls `session/load` with the stored provider session id, discards the replayed history, and then sends the new prompt.
- A thread with no completed turn is never loaded this way; a known Copilot CLI issue makes such a load fail. It is restarted as a new session.
- If the agent is running but cannot reopen the session (it lacks `session/load` and `session/resume`, or answers the request with an error), the turn goes to a new session. Sign-in, launch, crash and timeout failures stay errors, because the saved session may open once they are fixed. The adapter reports the first case as `ResumeUnavailable`; a connection the protocol library closed locally is not an answer from the agent.
- Whenever a turn starts a new session for a thread that already has answered turns (after that fallback, after a failed restored turn, or after a stricter permission policy closed the session), the earlier turns go ahead of the new message as one text block, oldest first. The newest turns are kept within about 16,000 tokens, and an oversized newest turn keeps its start and end. The turn records `restored` (turns sent, turns left out) in history, and the popup shows it as a note. This follows T3 Code's recovery of a lost provider session; Orca likewise announces a fresh session rather than restoring silently.

### Presenter events

The [application conversation book](../crates/order-app/src/chat/book.rs) owns the threads, turns and session state. [Input grants](../crates/order-app/src/chat/surfaces.rs) belong to a surface and its conversation. The host supplies the actual window identity and holds platform-specific presentation resources separately.

The application [presenter stream](../crates/order-app/src/presenter.rs) publishes a turn's start, streamed answer, thinking, tool activity, approval requests, questions and final outcome. These updates carry the thread ID, agent title and the answer through that event. Each event shares a buffer with later events and retains its own prefix length. A reader sees the text as it stood when the event was created. The stream covers background conversations too.

Each subscriber gets a replay of current state and a bounded receiver. A lagging subscriber can request another replay independently. The [popup subscriber](../src-tauri/src/chat/popup.rs) maintains its own view and schedules [Markdown rendering](../src-tauri/src/chat/popup/render.rs) for the displayed thread. The popup reads snapshots and copyable answers from presenter state. Display changes, approvals and replies stay under the host's existing action and permission checks. The durable writer receives raw transcript records independently.

The host sends the displayed thread's numbered `thread-event` changes outside the conversation lock. A `turn` starts a question or replaces a retried turn. `block` and `tail` carry rendered Markdown. On a gap or view-queue overflow, the WebView requests a snapshot.

A snapshot can reuse a finished turn when the popup reports its ID and acknowledges the current sequence with `haveSeq`. If the final Markdown block arrived after the end status, an older sequence forces a full copy. Changing a workspace to `deny-requests` resolves outstanding approvals immediately, records each automatic decision and rejects stale clicks.

The [character model](../crates/order-app/src/presenter/character.rs) projects conversation and desktop events into expression, attention and behavior. An external renderer can opt into a read-only inherited pipe at launch. The default frame excludes message text, paths and identifiers. See [the external presenter protocol](presenter-protocol.md) for startup flags, redaction and backpressure.

## Markdown renderer

Specified in [ADR 0005](decisions/0005-markdown-rendering.md). In outline:

1. Each message has a renderer holding the source text of its unfinished part.
2. When text arrives it is appended. The renderer parses only the unfinished part and finds its top-level blocks.
3. Once a following block has a complete first line, commit its predecessor and highlight finalized code. This preserves partial headings and list markers while typing.
4. The popup receives committed HTML blocks and a replaceable tail. Svelte keeps the committed DOM nodes stable as chunks arrive.
5. A 25 ms timer per conversation coalesces rendering, which runs off the conversation lock. Opening the popup bypasses that timer.
6. Changes reach the popup as numbered `thread-event`s. A gap, overflow or event it cannot apply triggers a full snapshot. A hidden thread advances its sequence without emitting view events. A snapshot can include text ahead of the rendered stream, so later blocks and tails apply idempotently.

Raw HTML in the source is escaped, not passed through. Link targets are limited to `http`, `https` and `mailto`. Images with remote URLs are replaced by a link.

## Settings

`%APPDATA%\Order\config.toml` is authoritative for settings. The editor loads the typed configuration and a revision derived from the file contents. An unreadable document leaves the last working configuration active and displays the file error. A typed document with a shortcut conflict remains editable so the user can select a different chord.

The editor applies valid preference changes automatically. Commands, script folders, agents, workspaces and the external editor stay staged until the user applies them. A concurrent edit on disk is merged when the fields are independent. The user resolves overlapping edits. A draft in progress survives a background save.

The settings host coordinates GUI saves with watcher reloads. It validates the proposed values, edits the original TOML document in place in memory, and writes a staged file. It reserves new shortcuts while the old bindings remain active. After rechecking the file revision, it atomically replaces the file, switches shortcut roles and publishes the new configuration. It drops temporary files and releases reserved chords on failure. Duplicate notifications for the same file revision are ignored. Each save replaces `config.toml` atomically from a synced staged file after rechecking that the file on disk is unchanged. [Storage](../src-tauri/src/storage.rs) · [Editor](../src-tauri/src/settings.rs)

Prompt preview and submission share the same expansion code. Testing a saved prompt offers a draft in the launcher scoped to the current workspace revision. The user can review it, preserve their previous draft and choose when to submit.

The optional settings below show commonly used defaults. [Full default configuration](../crates/order-core/config.default.toml)

```toml
[hotkeys]
launcher = "Alt+Space"
popup = "Alt+Shift+Space"

[launcher]
monitor = "active-window"        # "cursor" | "primary"
top = "center"                   # or a fraction of the work area, for example 0.25
hide_on_blur = "when-empty"      # "always" | "never"
draft_keep_seconds = 120
ime_off_on_summon = false
default_action = "ask"           # the fallback row
pinned = ["todo", "done", "ask"]

[appearance]
backdrop = "acrylic"             # "acrylic-accent" | "clear" | "none"
refraction = true
tint_strength = 35               # 0 (fully transparent) to 100 (fully solid)

[popup]
corner = "bottom-right"          # "top-right" | "bottom-left" | "top-left"
auto_hide_seconds = 0            # 0 = never

[vault]
kind = "auto"                    # "obsidian" | "logseq" | "zettlr" | "foam" | "markdown"
path = "auto"                    # or an absolute path or "~"
# The following override vault auto-discovery when set:
# daily_folder = "20_Daily"
# daily_format = "YYYY/YYYY-MM-DD"
# daily_template = "_templates/daily"
# attachment_folder = "_assets"
# link_style = "wikilink"        # "markdown"
# image_embed = "file"           # "base64"
# task_style = "auto"            # "checkbox" | "logseq"
# note_template = "- {timestamp} {text}"
# open_with = "auto"             # "obsidian" | "logseq" | "code" | "default-app" | "reveal"

[attachments]
image_name = "Pasted image {timestamp}"

[actions.todo]
aliases = ["todo", "t"]
heading = "Tasks"
line = "- [ ] {text}"

[actions.done]
aliases = ["done", "d"]
heading = "Tasks"
lookback_days = 7
stamp = ""                       # for example " ({time})"

[actions.note]
heading = "Captured"

[actions.ask]
aliases = ["ask", "a"]
agent = "copilot"
image_max_edge = 2000
save_heading = "Captured"        # where Ctrl+S in the conversation bar appends an answer

[agents.copilot]
command = "auto"                 # or a full path to copilot.exe
model = ""                       # empty = the agent's default
permission = "ask"               # "deny-requests" | "allow-all"

# [agents.gemini], [agents.claude] and [agents.codex] use the same keys.
# Launch arguments belong to each adapter; prompts travel over stdio.

[[workspaces]]
name = "home"
path = "~"
# agent, model and permission may be overridden per workspace
```

## Where data lives

| Data | Location |
| --- | --- |
| Settings | `%APPDATA%\Order\config.toml` |
| Window positions, ranking history, current workspace | `%LOCALAPPDATA%\Order\state.json` |
| Threads | `%LOCALAPPDATA%\Order\threads\` |
| Logs | `%LOCALAPPDATA%\Order\logs\` |
| Staged attachments | `%TEMP%\Order\staging\` |
| WebView2 profile | `%LOCALAPPDATA%\Order\` (managed by Tauri) |

Order stores no credentials. Each agent CLI keeps its own sign-in.

## Distribution

The [release command](../tools/release.ps1) builds the application for the Windows x64 MSVC target, records the modules used in the WebView assets and stages the executable with its license, third-party notices and CycloneDX inventory. The portable ZIP and per-user NSIS packages use the same payload. NSIS uses zlib compression. The Windows installation supplies WebView2 and the x64 Visual C++ runtime. The installer checks these before installation. [Asset evidence](release-assets.md) · [Release qualification](release-qualification.md) · [Installation](../README.md#install)

## Logging and measurement

- The shell sends structured events to a background JSONL writer. A daily file under `%LOCALAPPDATA%\Order\logs` records summon timing, focus, notices and action duration. Files older than the seven-day window are removed when opening a day's log.
- Every summon logs hotkey-to-paint. Every action logs its duration. Every agent turn logs time to first text and time to idle.
- A debug overlay in the launcher shows the last summon latency and frame times.

## Security

| Concern | Measure |
| --- | --- |
| Agent output is untrusted text | Raw HTML is escaped in Rust; link schemes are restricted; the page's content security policy forbids inline script and remote resources |
| An agent acting without consent | The default policy asks; allow-all requires an explicit provider or workspace policy choice. Cancel and deny are always available |
| Web-view privileges | Each window gets only the Tauri capabilities it uses |
| Elevation | Order refuses to start elevated |
| Leftover processes | The job object terminates the agent with Order |
| Sensitive paths in logs | Logs record paths but never file contents or prompt text |
| Opening links | Only `http`, `https` and `mailto`, in the default application, on a user click. The only other URI schemes Order opens are `obsidian://open` and `logseq://`, built strictly from a canonical vault path |
| Downloading a dropped image URL | This is the only network request Order makes itself. It is made only as the direct result of a drop by the user. Only `http` and `https` are followed, including after redirects, of which at most 5 are allowed. No cookies or credentials are sent. The data is kept only if it decodes as an image, whatever media type the server declares. Limits: 20 MB and 10 seconds. Addresses on the local machine or a private network are allowed, because the image comes from a page the user's browser has already loaded from there |

## Testing

| Level | What | How |
| --- | --- | --- |
| Unit, `order-core` | Date formats, daily path, template substitution, task scanning, note editing with CRLF and LF, byte-order marks and Japanese text | In-memory vault fixtures |
| Unit, `order-core` | Markdown stream renderer | Splitting a document at every character boundary must give the same final blocks as rendering it whole |
| Unit, `order-agent` | ACP client | The scripted ACP agent in `crates/order-agent/examples/scripted_agent.rs` and inline Node.js agents in `crates/order-agent/tests/acp.rs` |
| Unit, `order-win` | Vault writer and attachment placement | Disposable folders in `crates/order-win/tests/` |
| Unit, `order-app` | Conversation policy, request binding, form validation, stop and expiry | Portable scripted sessions |
| Unit, `src-tauri` | Thread history, bounded view queue, tasks, shortcut rollback and settings revision conflicts | `cargo test --locked --workspace` runs all Rust tests |
| Unit, front end | Input state machine, matcher, thread events, glass contrast | `npm test` (Node's test runner) and `npm run check` (`svelte-check`) |
| Integration | Exercise the optimized application and marked recording variants on a private Win32 desktop with isolated data | `tools/release/functional.mjs` runs the functional suites serially |
| Live agents | Real agent CLIs with the user's sign-in | Opt-in switches on the integration run, `provider_probe` and `tools/gemini-transport-check.mjs` |
| Installer | Verify setup and portable payloads, clean install, optional previous-version upgrade/rollback, retention and uninstall | `tools/installer-smoke.ps1` |
| By hand | Placement on monitors with different scale factors, drag and drop from each browser, Japanese input, capture on HDR displays | Before each release |
