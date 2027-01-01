---
paths:
  - "src-tauri/**"
---

# Rust / Tauri backend

- Iterate with `cargo check` (fast); reserve `npm run tauri build` / `npm run release` for real
  verification. `cargo check` must pass before you claim done.
- Tauri commands are `#[tauri::command]` fns in `src-tauri/src/commands.rs` and must be
  registered in `lib.rs` `generate_handler!`. A new command needs all three layers: the Rust
  handler, its registration, and a typed wrapper in `src/lib/api.ts` (types in `src/types.ts`).
- The app deletes user files. Every destructive operation must go through the guards in
  `src-tauri/src/safety.rs`: quarantine first, restore/purge as explicit follow-ups, protected
  Windows system folders never deleted. Never weaken, bypass, or special-case these checks.
- Windows-only behavior (registry via `winreg`, Defender, NSIS installer) stays behind
  `#[cfg(windows)]` / `[target.'cfg(windows)'.dependencies]` so macOS builds keep compiling.
  macOS limits are documented in `MACOS.md`.
- Long-running operations (scan, secret scan, devenv clean) are cancellable and emit progress
  events; the frontend `changes()` counter in `src/lib/api.ts` blocks app exit while they run.
  New long operations must follow the same pattern.
- Updater: installs only after signature verification. The signing key comes from AWS Parameter
  Store or `TAURI_SIGNING_PRIVATE_KEY` — never hardcode, log, or commit anything key-like.
- Prefer the existing error/message style; user-facing Rust strings follow `.claude/rules/i18n.md`.
