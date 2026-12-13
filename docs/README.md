# Order Documentation

Documentation for **Order** (`0.2.0`, Windows 11 x64).

## Product & Design

| Document | Contents |
| --- | --- |
| [DESIGN.md](DESIGN.md) | Visual aesthetic, Obsidian Glass material system, `0%–100%` tint, and typography |
| [spec.md](spec.md) | Windows, keyboard/pointer input, built-in actions, Notes & Vault, AI popup, and Settings |
| [presenter-protocol.md](presenter-protocol.md) | Opt-in `--presenter-stdout` protocol for external desktop character renderers |

## Architecture & Decisions

| Document | Contents |
| --- | --- |
| [architecture.md](architecture.md) | Crates, processes, threads, window manager, IPC boundaries, agent service, and security |
| [decisions/0001-stack.md](decisions/0001-stack.md) | ADR 0001: Rust and Tauri v2 with a Svelte 5 web UI |
| [decisions/0002-global-hotkey.md](decisions/0002-global-hotkey.md) | ADR 0002: Registering `Alt+Space` with Win32 `RegisterHotKey` |
| [decisions/0003-agent-integration.md](decisions/0003-agent-integration.md) | ADR 0003: Long-lived Agent Client Protocol (ACP) child connections |
| [decisions/0004-obsidian-write-path.md](decisions/0004-obsidian-write-path.md) | ADR 0004: Direct atomic file access for PKM vaults and Markdown notes |
| [decisions/0005-markdown-rendering.md](decisions/0005-markdown-rendering.md) | ADR 0005: Streaming block-by-block Markdown rendering in Rust (`pulldown-cmark`) |
| [decisions/0006-screen-capture.md](decisions/0006-screen-capture.md) | ADR 0006: Native Win32 GDI screen rectangle capture overlay |
| [decisions/0007-attachment-intake.md](decisions/0007-attachment-intake.md) | ADR 0007: Clipboard, drag-and-drop, and WebView2 file-path bridge |

## Releases, Licensing & Operations

| Document | Contents |
| --- | --- |
| [releases/0.2.0.md](releases/0.2.0.md) | Release notes, highlights, and known limitations for 0.2.0 |
| [release-qualification.md](release-qualification.md) | Building, verifying, and qualifying Windows release artifacts |
| [release-assets.md](release-assets.md) | Provenance and third-party notices for bundled native/syntax/installer assets |
| [dependency-licenses.md](dependency-licenses.md) | Permissive license policy and Cargo patch rationale |
