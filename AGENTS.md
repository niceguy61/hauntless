# AGENTS.md

Shared instructions for AI coding agents working on this repo (Claude Code reads this via
`CLAUDE.md`, Codex / opencode / Cursor and friends read it directly).

## What this is

Hauntless — a Tauri 2 desktop app (Windows-first, early macOS) that finds leftover files from
uninstalled apps, checks projects for vulnerable dependencies and exposed secrets, and cleans
dev caches. React 19 + TypeScript + Tailwind CSS 4 + Vite 8 in `src/`, Rust (edition 2024) in
`src-tauri/`.

## Commands

- Frontend dev server: `npm run dev`
- Full desktop app: `npm run tauri dev`
- **The check** (no linter and no frontend tests): `npm run build`
  (runs `check:i18n` → `tsc` → vite build)
- Translation check alone: `npm run check:i18n`
- Rust check: `cd src-tauri && cargo check`
- Rust tests: `cd src-tauri && cargo test` (run after any `src-tauri/` change)
- Signed release build: `npm run release` (procedure: `.claude/skills/release/SKILL.md`)

## Non-negotiables

- **The build fails on untranslated strings** (`scripts/check-i18n.mjs`). All UI copy lives in
  the `ko` / `en` dictionaries in `src/i18n.tsx` — never hardcode user-facing text anywhere else.
  Rust user-facing strings travel in `msg!("한국어", "English")` / `tr(lang, ...)` pairs.
  Details: `.claude/rules/i18n.md`
- **This app deletes user files.** Every destructive operation must go through the guards in
  `src-tauri/src/safety.rs` (quarantine-first, protected Windows system folders). Never weaken,
  bypass, or special-case those checks.
- **Versions must match** in `src-tauri/tauri.conf.json`, `package.json` and
  `src-tauri/Cargo.toml` — `release.mjs` fails otherwise. Bump all three together.
- **Secrets never enter the repo.** `.env` is gitignored. The updater signing key comes from AWS
  Parameter Store (`/ghostbuster/updater`) or `TAURI_SIGNING_PRIVATE_KEY` — never from a file.

## Layout

- `src/components/` — one file per panel/widget; `src/i18n.tsx` — all UI strings + `t()` hook
- `src/lib/api.ts` — the Tauri bridge (invoke wrappers, event listeners, a `changes()` counter
  that stops the app from exiting mid-operation); shared types in `src/types.ts`
- `src-tauri/src/commands.rs` — Tauri command handlers, registered in `lib.rs` `generate_handler!`
- `src-tauri/src/` domain modules — `scanner/`, `ai/`, `osv.rs`, `secrets.rs`, `defender.rs`,
  `dev_env.rs`, `docker.rs`, `safety.rs`, `lang.rs` (i18n macro), …
- macOS build steps and known limits: `MACOS.md`

## Conventions

- No ESLint/Prettier configured — match the style of the surrounding code.
- Ask before adding a dependency (npm package or crate) or changing the updater/signing flow.
- UI supports English and Korean (ko-KR / en-US), switchable in Settings.
- Commits: short imperative subject lines (see `git log` for tone).
