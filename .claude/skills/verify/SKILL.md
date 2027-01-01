---
name: verify
description: Build and check Hauntless to confirm a change works. Run before committing or claiming a change is done.
---

Verify a change in this repo:

1. `npm run build` — runs `check:i18n` (translation parity), `tsc`, and the vite build.
   Fix every failure it reports; the i18n check prints `file:line` for each problem.
2. If anything under `src-tauri/` changed, also run `cargo check` there
   (`cd src-tauri && cargo check`).
3. Report what you ran and what it printed — the commands and their output are the evidence.
   "Should be fine" is not a result.

There is no test suite or linter in this repo. These two commands are the entire check.
