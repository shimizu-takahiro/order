# Release package evidence

Run from a Windows x64 release checkout after a locked Cargo build and `npm ci`. Set `ORDER_RELEASE_UI_EVIDENCE` to an absolute path outside the UI output before the normal Vite build, then run:

```powershell
node tools/release/components.mjs --out-dir target/order-release/components --ui-evidence target/order-release/ui-modules.json
```

The generator checks the Vite output file set and hashes against the report. Use `--ui-dir` if the build saves the files somewhere other than `ui/dist`. Cargo runs offline against the package cache from the release build.

`sbom.cdx.json` records Cargo's Windows MSVC graph for the Order build with `custom-protocol`. It distinguishes normal runtime edges from build and procedural macro edges. This graph establishes which inputs Cargo selects. Link-time pruning and generated code can affect what the PE contains. The SBOM also records npm modules rendered into the Vite output and separately inventories the other npm lock entries. The CycloneDX dependency graph contains Cargo edges and links from Order to the rendered npm packages. Platform prerequisites, build toolchains, application assets and installer payloads need their own artifact evidence.

`THIRD-PARTY-PACKAGES.txt` contains the full upstream license texts and applicable attribution for the Cargo runtime packages, rendered npm packages and local patches. Cargo sources are matched to verified registry archive hashes. The npm archive digests are taken from the lockfile, and the text comes from the installed packages. Where a crate omits its license text, the generator checks the registry archive's VCS metadata and uses the pinned text from that upstream commit in `license-sources/`. Oniguruma, the Unicode data shipped with `regex-syntax`, and Tauri's embedded tslib retain their own attribution. The Vite notice covers the core helpers emitted into the UI.

Review notices, upstream revisions and rendered module identities after dependency upgrades. The package audit remains `npm run check:licenses`, which covers all locked package declarations. A release can only proceed after both the package evidence and the accompanying asset and installer inventory are complete.
