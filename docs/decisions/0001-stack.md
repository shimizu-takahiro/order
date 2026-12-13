# ADR 0001: Rust and Tauri v2 with a web user interface

- **Status:** Accepted. Order is built with Rust, Tauri v2 and Svelte 5 with TypeScript and Vite.

## Release constraints in 0.2.0

The Windows x64 release links the MSVC runtime dynamically and relies on an installed WebView2 Runtime. The setup program uses the zlib compression module. These choices keep the Windows redistributables outside Order's packages. The trade-off is a prerequisite check on a new machine. The build also pins a narrow HTML adapter for the trusted local pages. The [dependency record](../dependency-licenses.md) tracks removal conditions for Cargo patches and the [asset inventory](../release-assets.md) records native license evidence. Performance measurements below describe the original decision.

## Context

The requirements that constrain the stack:

1. The launcher must have a translucent glass surface and an HTML and Markdown view.
2. The launcher must appear with no perceptible delay.
3. Order needs deep Windows integration: a global hotkey, clipboard formats, drops from Explorer and browsers, screen capture, a window that appears without taking focus.
4. Order drives an agent CLI as a child process over the Agent Client Protocol.
5. Japanese input must behave correctly in the text field.

The project targets Rust, Tauri v2 and `pulldown-cmark`.

Facts that bear on the choice:

- The Agent Client Protocol has an official Rust library and no official .NET library.
- Tauri v2 documents every window feature Order needs, and its Windows behaviour has known rough edges: backdrop performance while dragging, drag-and-drop modes, focus after show, and first-show flashes.
- No published measurement exists for how fast a hidden WebView2 window can be shown.

## Decision

1. **Shell and all logic in Rust, with Tauri v2.**
2. **User interface in WebView2**, written in TypeScript with Svelte 5 and built with Vite.
3. **Direct Win32 calls from Rust**, through the `windows` crate, wherever Tauri's API stops short. Tauri exposes the window handle and the WebView2 controller, so this is always possible.
4. **Markdown rendered in Rust** with `pulldown-cmark`; see [ADR 0005](0005-markdown-rendering.md).

## Consequences

Positive:

- One language for the shell, the agent client, the vault logic and the Windows calls.
- The official ACP library is available.
- Chromium handles text input, input methods, HTML, CSS blur and specular glass highlights.

Negative:

- Each web view costs memory. The Windows figure is unknown.
- Summon latency depends on WebView2 behaviour that Order does not control.
- Drops need a bridge to recover file paths; see [ADR 0007](0007-attachment-intake.md).
- Tauri moves quickly; the version is pinned and upgraded deliberately.

## Front-end framework

Both pages use Svelte 5. The state machine and matcher remain plain TypeScript and run their tests outside a web view.

## Alternatives considered

| Alternative | Why not chosen |
| --- | --- |
| Fully native UI in WPF or WinUI 3 | Best summon latency, but the translucent HTML and Markdown view would have to be rebuilt by hand, and WinUI 3 has slow start-up without ahead-of-time compilation |
| Electron | Bundles its own Chromium; larger and slower to start for no gain on Windows |
| Native Rust GUI toolkit | No HTML view, and input-method support is a known weak point |

## Dissent on record

The Windows platform research ended with a different recommendation: a native WPF launcher bar, with WebView2 used only for the answer popup, and Tauri avoided because its whole UI is a web view whose summon latency nobody has published. Its strongest point is that a native WPF host avoids web-view activation overhead on the launcher hot path.

This decision stands against that recommendation for three reasons: Rust/Tauri keeps the host and ACP client in one language; the desired look is a translucent HTML and Markdown view; and the agent protocol's official library is in Rust. Both positions agreed that summon latency decides, so it was verified on prototypes before anything else was built; see Validation.

## Validation

Checked on prototypes before the build:

| Check | Passes when | Result |
| --- | --- | --- |
| Summon | Hotkey to focused text field is 50 ms or less at the 95th percentile, with no flash | Passed with cloaking: 31.8 ms to the painted frame and 38.9 ms to the screen at the 95th percentile, on a glass window with system acrylic |
| Glass and popup | The window drags smoothly with its backdrop, and the popup can appear without taking focus | Passed. The required native window control was reached through the window handle, as item 3 of the decision intends |
| Paste and drop | File paths and browser images both arrive | Passed; see [ADR 0007](0007-attachment-intake.md) |

## Revisit when

Warm summon latency rises above 100 ms at the 95th percentile after profiling, or a WebView2 change breaks the glass, the non-activating popup or drops. The fallback is a WPF host. The web UI, the crates `order-core` and `order-agent`, and the other decision records would carry over.
