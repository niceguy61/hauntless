# Building Hauntless on macOS

Build from `main`. The Windows-only features are `#[cfg]`-gated so the app compiles
and runs on macOS.

If you cloned the repository under its old name, point it at the new address:

```bash
git remote set-url origin https://github.com/niceguy61/hauntless.git
git switch main && git pull
```

## Requirements

- macOS 10.15+ (tested target: Intel / `x86_64-apple-darwin`; Apple Silicon also works)
- **Xcode Command Line Tools** — `xcode-select --install`
- **Rust** (stable) — https://rustup.rs
- **Node.js 22+**

## Build

```bash
git clone https://github.com/niceguy61/hauntless.git
cd hauntless
npm install
npm run tauri build
# → src-tauri/target/release/bundle/dmg/Hauntless_*.dmg
#   (+ bundle/macos/Hauntless.app)
```

The DMG is built for your host architecture automatically. To build both:

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri build -- --target universal-apple-darwin
```

## Notes / limitations on macOS

- **Un-signed DMG**: the app is not notarized, so macOS blocks the first launch.
  Try to open it once, then use System Settings → Privacy & Security → Open Anyway, or:
  `xattr -dr com.apple.quarantine /Applications/Hauntless.app`
  For distribution, sign & notarize with an Apple Developer ID (Tauri `bundle.macOS`).
- **No automatic updates** yet: download new versions from the Releases page.
- **No registry** on macOS → registry-based "orphan app data" detection is disabled
  (icons/shortcuts/temp/large-file scans still work), and so is uninstalling apps.
- **Windows Defender (MpCmdRun)** and **WSL** features are skipped.
- **GPU/VRAM** uses `nvidia-smi` (N/A on Mac) → shown as "N/A".
- **Docker** works if Docker Desktop for Mac is running.
- Dev-cache paths follow the macOS defaults (`~/Library/Caches`, `~/.npm`, `~/Library/pnpm`) but have not been run on a Mac yet.
- AI connections use the same settings (Settings → AI connection) but have not been run on a Mac
  yet; only the CLI and key-storage code was type-checked. API keys go to the login keychain;
  an un-signed build may ask for keychain access again after each rebuild.
- Apps opened from Finder don't inherit the terminal's `PATH`, so the app asks your login shell
  for it once to find `claude`, `codex` and `grok`. To check them for real (uses your plan):
  `cd src-tauri && cargo test real_cli -- --ignored --nocapture`

## Windows-only modules (gated)

`scanner::inventory` (winreg), `defender` (MpCmdRun), `docker::wsl`, and all
`cmd /C` shells (`shell::shell` → `sh -c` on macOS).
