@AGENTS.md

## Claude Code

- Before claiming a change is done, run the check: `npm run build` (this includes the i18n
  check). After any `src-tauri/` change, also run
  `cd src-tauri && cargo check && cargo test`. Report the command output as evidence, not just a claim.
- Plan mode first for changes to `src-tauri/src/safety.rs`, quarantine semantics, or anything
  that changes what the app deletes or where it deletes.
- Ask before adding dependencies (npm or crates) or touching the updater/signing flow.
- Personal, uncommitted notes go in `CLAUDE.local.md` (gitignored).
