<p align="center">
  <img src="docs/banner.en.png" width="920" alt="Hauntless" />
</p>

<h1 align="center">Hauntless</h1>

<p align="center"><b>English</b> · <a href="README.ko.md">한국어</a></p>

<p align="center">
  A desktop app that finds and cleans up the files uninstalled apps leave behind,<br/>
  and checks your projects for hidden security risks
</p>

<p align="center">
  <a href="https://github.com/niceguy61/hauntless/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/niceguy61/hauntless?label=latest&color=38bdf8" /></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%2F11-0078D6" />
  <img alt="macOS 10.15 or later (early version)" src="https://img.shields.io/badge/macOS-10.15%2B%20early%20version-555?logo=apple" />
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-000?logo=rust" />
  <img alt="React 19" src="https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black" />
</p>

<p align="center">
  <a href="https://github.com/niceguy61/hauntless/releases/latest"><b>Download</b></a> ·
  <a href="#features">Features</a> ·
  <a href="#what-leaves-your-pc">What leaves your PC</a> ·
  <a href="#development">Development</a>
</p>

<p align="center">
  <img src="docs/screenshots/en/01-dashboard.png" width="860" alt="Dashboard showing reclaimable space and system status" />
</p>

## What it does

- **Cleans up leftovers:** finds data folders of uninstalled apps, broken shortcuts, old temp files and large files you forgot about.
- **Finds duplicates:** groups files with exactly the same content and always keeps at least one copy.
- **Uninstalls apps:** opens an app's own uninstaller, then shows the folders it left behind (Windows).
- **Checks security:** finds known vulnerabilities, malicious packages and secrets written in plain text.
- **Maps disk space:** shows the size of every folder and what grew since an earlier scan. On Windows, whole NTFS drives can use a faster scan that asks for administrator access.
- **Tidies dev environments:** clears npm, pip, Cargo and other caches, build folders of projects you no longer touch, and unused Docker data.

Every file it finds comes with a risk level and the reason it was flagged. By default, files you remove go to quarantine first, so you can restore them anytime.

## Install

### Windows

1. Download `Hauntless_<version>_x64-setup.exe` from the [latest release](https://github.com/niceguy61/hauntless/releases/latest).
2. Run it to install. No administrator rights are needed.

Windows may show a warning because the file isn't signed with a publicly trusted certificate.

On Windows, the app tells you when a new version is out. Press **Update now** to download and install it, and the app reopens by itself. Updates are installed only after their signature is verified.

<details>
<summary><b>If you were using GhostBuster</b></summary>

GhostBuster is the former name of Hauntless.

- **v0.1.6:** update from inside the app. Your settings, cleanup history and quarantine carry over, and the old app is removed automatically.
- **v0.1.5 or earlier (MSI):** run the new installer yourself, then remove GhostBuster from the app list in Windows Settings.

</details>

### macOS (early version)

1. Download `Hauntless_0.3.2_universal.dmg` from the [v0.3.2 release](https://github.com/niceguy61/hauntless/releases/tag/v0.3.2). The same file works on Intel and Apple Silicon Macs.
2. Open it and move Hauntless to the Applications folder.
3. The app isn't notarized by Apple, so macOS blocks the first launch. Try to open it once, then go to **System Settings > Privacy & Security** and click **Open Anyway**. ([Apple's guide](https://support.apple.com/en-us/102445))

This is an early version whose features haven't been fully tested. It doesn't update automatically, so you need to download new versions yourself. Windows-only features, such as finding data folders of uninstalled apps and scanning with Windows Defender, don't work. See [MACOS.md](MACOS.md) for build steps and limitations.

## Features

### Find leftover files

Pick just the folders you want for a quick scan, or scan your whole user profile or entire drives.

| List by risk | Treemap by size |
|---|---|
| ![Scan results as a list](docs/screenshots/en/02-scan.png) | ![Scan results as a treemap](docs/screenshots/en/03-treemap.png) |

- **Data folders of uninstalled apps:** compares AppData folders with the list of installed programs to find ones without an owner.
- **Broken shortcuts, old temp files and Windows.old**
- **Large files:** finds AI models, videos, disk images, archives and more above a size you set.
- **Search:** narrow results by name or extension, such as `*.gguf` or `ext:onnx`.
- **Virus scan:** check selected files with Windows Defender before removing them.

App data folders, shortcuts and temp files are only searched when your user profile is part of the scan.

### Vulnerabilities and malicious packages

<img src="docs/screenshots/en/04-vulnerabilities.png" width="860" alt="Scan results with a malicious package and a vulnerability exploited in real attacks at the top" />

Hauntless reads your projects' dependency files and looks up known vulnerabilities on [OSV.dev](https://osv.dev). The most urgent ones come first:

1. **Malicious packages:** warns you first if you use a version reported as malware.
2. **Vulnerabilities used in real attacks:** marks entries on the US agency CISA's [KEV catalog](https://www.cisa.gov/known-exploited-vulnerabilities-catalog).
3. **Everything else:** sorted by severity, with the fixed version when there is one.

**Trace origin** finds which direct npm dependency brought in the affected package. **Patch** shows what it will run before applying it. Vulnerability details are saved after the first lookup and only changes are downloaded again, so later scans are faster.

| Language | Files it reads |
|---|---|
| Node.js | `package-lock.json`, `yarn.lock` |
| Python | `requirements.txt`, `poetry.lock` |
| Rust | `Cargo.lock` |
| Go | `go.mod` |
| Java | `pom.xml` |
| .NET | `packages.config` |

### Exposed secrets

<img src="docs/screenshots/en/05-secrets.png" width="860" alt="Secrets found in each file and whether the file is in Git" />

Finds API keys, tokens and passwords written in plain text in `.env` files, source code and config files. The check runs entirely on your PC and values are masked. It also shows **whether each file is in Git**, so you can first replace the keys that may already have been shared. Past Git history isn't checked. Product-specific formats also use the [gitleaks](https://github.com/gitleaks/gitleaks) rules (MIT), and settings files of AI tools such as Claude, Cursor and Codex are checked whichever folders you choose.

### Dev cleanup and quarantine

| Caches and Docker | Quarantine you can restore from |
|---|---|
| ![Dev cleanup](docs/screenshots/en/06-dev-cleanup.png) | ![Quarantine](docs/screenshots/en/07-quarantine.png) |

- **Language caches:** shows the size and the command it will run first, and points out caches that would have to be downloaded again.
- **Project build folders:** finds `node_modules`, `target`, `.venv` and similar folders next to their project file. Only projects untouched for 30 days whose folder is not in Git are preselected, and cleaned folders go to Quarantine on the same drive.
- **Docker:** clears unused images, stopped containers and build cache, and checks images for vulnerabilities with Docker Scout.
- **Quarantine:** put files back where they were or delete them for good. Windows system folders are protected from deletion.

### And more

- **Dashboard:** reclaimable space, CPU, memory, GPU and disk status, and your cleanup history
- **AI explanations (optional):** explains what a file is and whether it's safe to remove. See [AI connection](#ai-connection) for setup.
- **English and Korean interface:** switch any time in Settings.

## AI connection

Choose one of three options in Settings → AI connection. Available from v0.3.0.

<img src="docs/screenshots/en/08-ai-connection.png" width="860" alt="AI connection settings with a CLI subscription, an API key or a custom endpoint" />

| Option | What you need | Cost |
|---|---|---|
| Your CLI subscription | Claude Code, Codex or Grok Build, installed and signed in on this PC | Counts toward your subscription usage |
| API key | A key from Anthropic, OpenAI, xAI (Grok) or NVIDIA | May be billed by usage |
| Custom endpoint | An OpenAI-compatible address, such as Ollama or LM Studio, and a model name | Depends on the server |

- The subscription option runs the CLI you already have. You sign in through the CLI itself, and Hauntless never reads or stores your login.
- So that instructions hidden in file names can't trick it, the CLI runs in an empty folder with file access and command execution turned off.
- API keys are kept in Windows Credential Manager or the macOS Keychain, not in the settings file.
- Hauntless is a separate app and isn't affiliated with Anthropic, OpenAI or xAI. Each service's own terms and usage limits apply.

## What leaves your PC

File contents and the secrets it finds are never sent anywhere. Depending on the feature, only the following is exchanged.

| Feature | Connects to | What is sent |
|---|---|---|
| Vulnerability scan | OSV.dev, CISA | Package names and versions (OSV.dev only) |
| Trace origin and patch | npm and other package registries | Package names and versions |
| Update check | GitHub | Nothing (downloads the latest version info) |
| AI explanations | The AI service you chose in Settings | The selected item's name, path, size, file count, modified time and why it was flagged |
| Docker image check | Docker Scout | Handled by the `docker scout` command |
| Service logos in the app | Google | The site address of each logo to download |

## Development

You need Node.js 22 or later, Rust (stable-msvc), the Visual Studio C++ build tools and WebView2.

```powershell
npm install
npm run tauri dev      # run in development
npm run tauri build    # build the installer
```

Defaults for the NVIDIA connection can also be set with `NVIDIA_API_KEY`, `NVIDIA_BASE_URL` and `NVIDIA_MODEL` in `.env`.

The interface is built with React and TypeScript, and the rest with Rust and Tauri 2.

```
src/                 interface (components, lib, i18n.tsx)
src-tauri/src/
  scanner/           finds leftover and large files
  deps.rs osv.rs     reads dependency files, looks up vulnerabilities
  origin.rs autofix.rs   traces origins, applies patches
  secrets.rs         finds exposed secrets
  space.rs           measures folders and compares scans
  mft.rs             fast whole-drive scan (reads the NTFS file list)
  install_guard.rs   checks for malicious-package blockers
  duplicates.rs      finds files with identical content
  uninstall.rs       runs uninstallers and finds leftover folders
  projects.rs        finds project build folders
  dev_env.rs docker.rs   cleans caches and Docker
  ai/                AI explanations (subscription CLI, API key, custom endpoint)
  safety.rs          quarantine, restore, protected paths
scripts/release.mjs  builds the signed installer and update info
```

<details>
<summary><b>Making a release</b></summary>

```powershell
aws sso login --profile sso
$env:AWS_PROFILE = "sso"
npm run release                                  # build the signed installer and latest.json
npm run release -- --publish --notes notes.md    # build, then publish as a GitHub release
```

- The updater signing key is read from `/ghostbuster/updater/*` in AWS Parameter Store. The path uses the old name, but it stays as is because installed apps only accept updates signed with the same key.
- Every public release must include `latest.json`. Without it, installed apps can't find the update.

</details>

<p align="center"><sub>This project started at the Kiro Hackathon. Screenshots use a sample folder and sample data.</sub></p>
