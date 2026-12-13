# Windows release assets and notices

The Windows x64 portable and NSIS packages include `LICENSE`, `sbom.cdx.json`, and `THIRD-PARTY-NOTICES.txt`. The package portion of the CycloneDX 1.6 SBOM records the locked Cargo and npm inputs and their evidence. The release supplement covers the static loader, syntax data, icons, and installer components below. SBOM hashes identify the inputs listed on each component. Archive hashes appear on the accompanying distribution references. [Package license decisions](dependency-licenses.md)

## Application assets

| Input | Provenance and terms |
| --- | --- |
| `x64/WebView2LoaderStatic.lib` | `webview2-com-sys` 0.39.1 selects this library for Windows x64 MSVC. Its bytes match `build/native/x64/WebView2LoaderStatic.lib` in Microsoft.Web.WebView2 1.0.3800.47, SHA-256 `89c6b872783b8f6c3cedbff618adb42082d455c615453ae10cfc753f1e8f25d8`. The NuGet archive SHA-256 is `56c9f26bdd07916a2d1949fb58a5c7e434dfa1173577dca879206050c4e718db`. The release includes the BSD-3-Clause loader terms from SDK `LICENSE.txt` and the SDK `NOTICE.txt`. [Microsoft.Web.WebView2 1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47) |
| `generated/syntaxes-onig-newlines.bin` | Order's Markdown renderer uses `two-face` 0.5.3+bat-0.27.0's `syntax::extra_newlines()` with the `syntect-onig` feature, SHA-256 `640d377bdf3467e8c7f9bab944f334a974c3962d3aea513471d173f02620a658`. The generated syntax data includes definitions curated by bat. The notice file preserves the upstream Syntaxes section, including its license texts and attributions. [Upstream acknowledgements](https://codeberg.org/CosmicHarper/two-face/raw/tag/v0.5.3+bat-0.27.0/generated/acknowledgements_full.md) |
| `src-tauri/icons/order.ico`, `order.png`, `warning.png` | Original first-party Order artwork distributed under Order's MIT license. The `.ico` supplies the Windows app and installer icon, `order.png` is used in the Tauri bundle and on the tray/notice surfaces, and `warning.png` is used in warning notices. Their SHA-256 digests are pinned and recorded in the SBOM. [Order's MIT license](../LICENSE) |

The assembler verifies the Cargo archives against their locked checksums, then compares the used loader and syntax inputs against the unpacked sources that Cargo builds. It checks that `syntect` uses Oniguruma with no default themes or syntaxes and that Order selects the reviewed `two-face` syntax dump. The acknowledgements comparison checks all 70 entries in the pinned `acknowledgements_full.bin` against their upstream path and text. The syntax section also contains four entries outside that binary listing. It carries the Sublime Packages permission text, the GLSL and Kotlin Unlicense texts and the GraphQL WTFPL v2 text. The SBOM records each of the 74 notice paths, its license, and the hash of the included text. [Checked-in syntax notices](../tools/release/asset-notices/two-face-syntaxes.md)

The installed WebView2 Runtime and the Visual C++ runtime components resolved by Windows are machine prerequisites. Tauri uses `webviewInstallMode: skip`, `staticVCRuntime: false`, and `bundleVCRuntime: false`. The loader attribution applies to the static library inside Order. [Tauri bundle configuration](../src-tauri/tauri.conf.json)

## Installer assets

The locked Tauri CLI 2.13.0 supplies the installer template. The NSIS compiler wraps the x64 application in an x86 Unicode installer with `/SOLID zlib` compression in current-user mode. The installer tool archive also contains other compression code. The release reviews the selected Zlib stub and bundled NSIS code, including Modern UI 2 and the installer plug-in. [Tauri's NSIS source and published download checksums](https://raw.githubusercontent.com/tauri-apps/tauri/tauri-cli-v2.13.0/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs)

| Installer input | Evidence and terms |
| --- | --- |
| NSIS 3.13 installer and uninstaller | The official archive used by Tauri has SHA-256 `ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8`. `Stubs/zlib_solid-x86-unicode`, `Stubs/uninst`, and the reviewed x86 Unicode built-in plug-ins are pinned individually. The notice reproduces the applicable general and zlib sections from `COPYING`. [Official Tauri NSIS archive](https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip) |
| NSIS Modern UI 2 | The NSIS archive supplies the scripts and graphics. `Docs/Modern UI 2/License.txt` accompanies their Zlib-licensed output and is included alongside the NSIS notice. [Modern UI 2 notice](../tools/release/asset-notices/nsis-modern-ui.txt) |
| `nsis_tauri_utils.dll` | Tauri's version 0.6.1 archive has SHA-256 `83aede92017ac290a7f2bd606b01950cab2c0e88093d5f2dc9d2ae83bd94db96`. `Plugins/x86-unicode/nsis_tauri_utils.dll` has SHA-256 `fc918620b9b0cf5166bf2d341e961c60a10b27161f668225e6bff41e5371a8b9`. The plug-in offers `Apache-2.0 OR MIT`. The release uses MIT and includes `LICENSE_MIT` from the archive. [Official plug-in archive](https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.6.1/nsis_tauri_utils.zip) |

The plug-in's tagged source also uses `nsis-plugin`, `semver`, and `windows-sys`. The release includes `nsis-plugin` 0.1.2's MIT text from its registry archive. The installer supplement identifies the source dependency requirements for `semver`, `windows-sys`, and its dependency `windows-link` and cites their texts in the package notices. The tagged source provides the Cargo requirements and the upstream plug-in archive provides the binary hash. [Plug-in manifest](https://raw.githubusercontent.com/tauri-apps/nsis-tauri-utils/nsis_tauri_utils-v0.6.1/crates/nsis-tauri-utils/Cargo.toml) · [Workspace manifest](https://raw.githubusercontent.com/tauri-apps/nsis-tauri-utils/nsis_tauri_utils-v0.6.1/Cargo.toml) · [nsis-plugin 0.1.2 archive](https://static.crates.io/crates/nsis-plugin/nsis-plugin-0.1.2.crate)

## Release verification

The package evidence comes from `tools/release/components.mjs`. The release build runs the assembler with that directory and a staging directory for the three distribution files.

```powershell
node tools/release/artifacts.mjs --components <package-evidence-dir> --out-dir <release-evidence-dir>
```

The assembler checks the package notice index and each reproduced notice against its SHA-256 digest. The reviewed asset texts are stored as UTF-8 with LF endings. The Microsoft and NSIS notice copies preserve the upstream wording with normalized text encoding and line endings. The NSIS `COPYING` excerpt includes the sections that apply to the reviewed distribution. The checksum for the full upstream two-face acknowledgements Markdown at the pinned tag is `2fdf7c91b526dd7381562c5cd1df6256d801a08302620cace44cfe94ef051834`. The distributed excerpt ends before the Themes heading. [Asset texts](../tools/release/asset-notices)

The installer build verifies the compiler, stubs, plug-ins, and reviewed UI files against the same cache manifest used for installer asset evidence. The Tauri release tag publishes a SHA-1 check for the NSIS archive and SHA-256 checks for the plug-in archive and binaries. Update the pinned asset inputs, source references, and associated notice texts together when changing versions, compression, format, or enabled features. [NSIS pins](../tools/release/nsis-pins.json)
