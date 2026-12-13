## Summary

<!-- Describe what changed and why. Link any related issue (`Closes #123`). -->

## Verification

- [ ] `npm run types` (if Rust wire/settings types changed, updated `ui/src/types.ts` is committed)
- [ ] `npm run check` (`svelte-check` passes with 0 errors/warnings)
- [ ] `npm test` (UI & release-tooling tests pass)
- [ ] `npm run check:commands` (Tauri command manifest & capability scopes verified)
- [ ] `npm run check:licenses` (all Cargo & npm dependencies remain strictly permissive)
- [ ] `cargo clippy --locked --workspace --lib --tests -- -D warnings`
- [ ] `cargo test --locked --workspace`
- [ ] Updated docs (`README.md`, `docs/spec.md`, `docs/DESIGN.md`, `CHANGELOG.md`) if behavior changed

## Screenshots / Notes

<!-- Attach before/after screenshots for GUI changes, or describe manual Windows verification performed. -->
