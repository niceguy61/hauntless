---
name: release
description: Cut a signed Hauntless release build or publish a GitHub release. Use when the user asks to release, publish a version, build the installer, or make latest.json.
disable-model-invocation: true
---

Release flow — Windows only (`scripts/release.mjs` refuses other platforms). Never publish
unless the user explicitly asked for `--publish`.

1. Confirm versions match across `src-tauri/tauri.conf.json`, `package.json` and
   `src-tauri/Cargo.toml`. `release.mjs` fails when they differ — bump all three together.
2. Confirm `npm run build` passes (it runs the i18n check, tsc and vite build).
3. Signing key: run `aws sso login --profile <profile>` first, or export
   `TAURI_SIGNING_PRIVATE_KEY`. The key is read from AWS Parameter Store `/ghostbuster/updater`
   (region from `GHOSTBUSTER_AWS_REGION`, default `ap-northeast-2`). Never print, store, or
   paste the key anywhere.
4. Build only: `npm run release`. Output lands in `src-tauri/target/release/bundle/`
   (NSIS setup + `latest.json` for the updater).
5. Publish: commit everything, create a tag `v<version>` on HEAD, push the tag, then
   `npm run release -- --publish --notes <release-notes.md>`. The script refuses to publish
   with a dirty tree or when the tag is not on the current commit.

The same signing key must keep being used — older installs receive updates through it.
