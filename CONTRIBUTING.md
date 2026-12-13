# Contributing to Order

Thank you for your interest in contributing to **Order**! Every contribution—bug reports, documentation improvements, UI polish, and code changes—is welcome as long as it preserves Order's core goals: **low-latency Windows UX, strict security boundaries, and permissive open-source licensing**.

## Prerequisites

- **OS:** Windows 11 x64
- **Rust:** Stable toolchain (`x86_64-pc-windows-msvc`) with `clippy` (`rustup component add clippy`)
- **C++ Build Tools:** Visual Studio 2022 Build Tools ("Desktop development with C++")
- **Node.js:** 22.18+ (CI runs Node 24)
- **WebView2:** Microsoft Edge WebView2 Runtime

## Local Setup

```powershell
git clone https://github.com/shimizu-takahiro/order.git
cd order
npm.cmd ci
npm.cmd run dev
```

To build the release executable locally:

```powershell
npm.cmd run build
```

## Verification Before Opening a PR

GitHub Actions (`.github/workflows/windows.yml`) runs every check below on Windows. Run them locally before pushing:

```powershell
# 1. Regenerate TypeScript types if you changed any Rust wire/settings structs
npm.cmd run types

# 2. Verify Tauri command manifest & per-window capability boundaries
npm.cmd run check:commands

# 3. Svelte / TypeScript type check
npm.cmd run check

# 4. UI & release-tooling unit tests (includes WCAG contrast checks)
npm.cmd test

# 5. Verify production UI bundle
npm.cmd run build:ui

# 6. Strict permissive license audit across Cargo.lock and package-lock.json
npm.cmd run check:licenses

# 7. Rust lints and tests
cargo clippy --locked --workspace --lib --tests -- -D warnings
cargo test --locked --workspace
```

> **Tip:** If an instance of `target\debug\order.exe` is already running in your system tray, quit it from the tray menu before running `cargo test --workspace` so Cargo can relink the binary.

## Strict Guidelines

1. **Permissive licenses only:** Order is MIT-licensed and enforces an automated SPDX allowlist (`npm run check:licenses`) across all Rust and npm dependencies (including build and dev dependencies). Do not introduce GPL, LGPL, AGPL, MPL, or non-OSI-licensed packages. See [docs/dependency-licenses.md](docs/dependency-licenses.md).
2. **Command & window isolation:** The launcher, popup, and settings windows have narrow Tauri command capabilities. Any new Tauri command must be registered in `src-tauri/build.rs`, `src-tauri/src/lib.rs`, the minimal capability file under `src-tauri/capabilities/`, and `tools/check-commands.mjs`.
3. **File & launch safety:** Vault writes must go through the atomic journaled writer (`order_core::apply_with_publisher`) and `within()` path/junction checks. External commands, scripts, and sensitive captures must retain explicit user review gates.
4. **Design system:** Keep UI work aligned with [docs/DESIGN.md](docs/DESIGN.md)—clean neutral surfaces, native Windows accent adaptation, WCAG AA contrast on solid/high-tint surfaces, keyboard + pointer parity, and zero blocking motion on the launcher hot path.
5. **Commit regenerated bindings:** Whenever a `ts_rs::TS` Rust payload changes, run `npm run types` and include the updated `ui/src/types.ts` in your PR.

## Pull Request Process

- Keep pull requests focused on a single feature, bug fix, or refactor.
- Add or update unit/integration tests covering your changes.
- Update relevant documentation (`README.md`, `docs/spec.md`, `docs/DESIGN.md`, or `CHANGELOG.md`) when behavior changes.
- Please follow our [Code of Conduct](CODE_OF_CONDUCT.md).
