# Windows release qualification

Run from the repository root on 64-bit Windows with an x64 MSVC Rust toolchain, Visual Studio C++ Build Tools and Node 22.18 or later. Use the [installation prerequisites](../README.md#install) for the runtime. Start with a clean checkout on a test machine. The [Windows release workflow](../.github/workflows/release-windows.yml) builds and verifies the unsigned installer, portable archive, notices, SBOM, checksums, and per-user install/uninstall lifecycle on GitHub-hosted `windows-2025` runners, and publishes a draft GitHub Release when triggered by a `v*.*.*` tag. Because GitHub-hosted Windows runners run elevated (which Order intentionally refuses), private-desktop GUI suites (`tools/release/functional.mjs`) run locally on a non-elevated Windows 11 desktop or via the opt-in `run_private_desktop_suites` input on a non-elevated runner.

## Build and verify

```powershell
npm.cmd ci --ignore-scripts
npm.cmd run check:commands
npm.cmd run check:licenses
npm.cmd run release:prepare
npm.cmd run release:verify
npm.cmd run check
npm.cmd test
cargo fmt --all -- --check
cargo clippy --locked --workspace --lib --tests --examples --no-deps -- -D warnings
cargo test --locked --workspace
```

The [preparation script](../tools/release.ps1) checks the version, locked inputs and generated bindings, builds the embedded pages with module evidence, builds the Windows executable and creates a portable ZIP and per-user NSIS setup. The CLI uses an isolated bundle target. Only the reviewed application and three legal files belong in the payload. The generated installer source and input map remain in `target/order-release/nsis-audit` for inspection. They contain local build paths and stay out of the release.

The release build remaps the checkout to `/order` and the Cargo registry to `/cargo/registry`. Preparation and verification scan the staged `order.exe` for the build machine's checkout, registry and user profile paths in UTF-8 and UTF-16. Run both commands in the build environment before transferring the candidate.

Use `target/order-release/dist` for distribution candidates. Verify that the application, installer and portable files match the recorded product and architecture. The NSIS bootstrapper is x86 Unicode. The application is AMD64. Review the [package evidence](../tools/release/PACKAGES.md), [asset notices](release-assets.md) and [dependency policy](dependency-licenses.md) together.

`release:verify` checks the existing candidate without starting it. Compare `SHA256SUMS` against a trusted copy independently after transferring the files. The manifest records the candidate as unsigned. Signing, publishing and tagging are separate release decisions. Changing the binary, installer or packaged resources invalidates their previous hashes.

## Functional checks

Close Order first. The [functional runner](../tools/release/functional.mjs) validates the marked helpers and runs the suites sequentially using disposable profiles and a private desktop. It disables benchmarks and external agent calls. The release application runs in the base, picker, provider, workspace and scripted chat checks. Tests needing simulated Windows services use the release-built recording variant. Native file launches, the clipboard and screen capture use synthetic fixtures there.

```powershell
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target/order-release/cargo'
cargo build --locked --release -p order --features custom-protocol --example shell_fixture --example command_fixture --example editor_launcher
cargo build --locked --release -p order-agent --example scripted_agent
node tools/release/functional.mjs target/order-release/cargo/release
```

Append suite names such as `baseline native`, `settings exec` or `conversation presenter` to repeat specific checks. Keep all helpers outside the distribution.

## Installer lifecycle

```powershell
$root = Join-Path $PWD 'target/order-release'
$dist = Join-Path $root 'dist'
$manifest = Get-Content -LiteralPath (Join-Path $dist 'release-manifest.json') -Raw | ConvertFrom-Json -AsHashtable
$payload = Join-Path $root "Order_$($manifest.version)_x64"
```

For the installer lifecycle, use a fresh test account. For a release after an earlier public one, set `$previousSetup`, `$previousSetupHash` and `$previousVersion` to the trusted previous installer, its expected SHA-256 and its version, and add the `-Previous*` arguments below. Leave them out for the first release. This test writes real per-user installer registration and uses temporary installation and profile folders.

```powershell
$setup = $manifest.installer.name
$compiler = Join-Path $env:LOCALAPPDATA "tauri\NSIS-$($manifest.build.nsis)\makensis.exe"
.\tools\installer-smoke.ps1 -PreflightOnly
.\tools\installer-smoke.ps1 -Setup (Join-Path $dist $setup) `
  -SetupSha256 $manifest.artifactSha256[$setup] -PayloadDirectory $payload `
  -ExpectedVersion $manifest.version -NsisCompiler $compiler `
  -PreviousSetup $previousSetup -PreviousSetupSha256 $previousSetupHash -PreviousVersion $previousVersion
```

With a previous installer, the test checks install, upgrade, removal for rollback, reinstall of the older package, re-upgrade and uninstall. Without one, it checks installation and removal of the current candidate. The [payload inspector](../tools/inspect-installed-payload.ps1) compares installed bytes to the staged files.

Where an account already contains Order data, `-PreserveShellRegistration` on both calls permits only the guarded update-removal path, which leaves Jump Lists and existing startup preferences alone. This path cannot establish ordinary shell cleanup. Never override an existing installation or bypass the preflight checks.

## Remaining release gates

- Confirm the ordinary uninstall path in a fresh Windows account, including shortcut and sign-in behavior. Check both package types on the actual release hardware.
- Check real keyboard and pointer input, the notification area, Windows On-Screen Keyboard, Japanese IME, browser and Explorer drops, text selection in external editors, mixed DPI and capture.
- Run the [performance targets](spec.md#performance-targets) separately on a quiet reference machine when timing qualification is authorized. Functional passes do not establish latency, idle CPU or memory budgets.
- Record exceptions and sign-off against the exact hashes before distribution.
