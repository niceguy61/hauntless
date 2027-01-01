<p align="center">
  <img src="docs/banner.png" width="920" alt="Hauntless" />
</p>

<h1 align="center">Hauntless</h1>

<p align="center"><a href="README.md">English</a> · <b>한국어</b></p>

<p align="center">
  앱을 지운 뒤에도 PC에 남은 파일을 찾아 정리하고,<br/>
  프로젝트에 숨은 보안 위험까지 점검하는 데스크톱 앱
</p>

<p align="center">
  <a href="https://github.com/niceguy61/hauntless/releases/latest"><img alt="최신 버전" src="https://img.shields.io/github/v/release/niceguy61/hauntless?label=%EC%B5%9C%EC%8B%A0%20%EB%B2%84%EC%A0%84&color=38bdf8" /></a>
  <img alt="Windows 10/11" src="https://img.shields.io/badge/Windows-10%2F11-0078D6" />
  <img alt="macOS 10.15 이상(초기 버전)" src="https://img.shields.io/badge/macOS-10.15%2B%20%EC%B4%88%EA%B8%B0%20%EB%B2%84%EC%A0%84-555?logo=apple" />
  <img alt="Tauri 2" src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white" />
  <img alt="Rust" src="https://img.shields.io/badge/Rust-000?logo=rust" />
  <img alt="React 19" src="https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black" />
</p>

<p align="center">
  <a href="https://github.com/niceguy61/hauntless/releases/latest"><b>내려받기</b></a> ·
  <a href="#주요-기능">주요 기능</a> ·
  <a href="#외부로-보내는-정보">외부로 보내는 정보</a> ·
  <a href="#개발">개발</a>
</p>

<p align="center">
  <img src="docs/screenshots/01-dashboard.png" width="860" alt="정리할 수 있는 용량과 시스템 상태를 보여 주는 대시보드" />
</p>

## 무엇을 하나요

- **남은 파일 정리:** 지운 앱의 데이터 폴더, 깨진 바로가기, 오래된 임시 파일, 잊고 있던 대용량 파일을 찾습니다.
- **중복 파일:** 내용이 완전히 같은 파일을 묶어 보여 주고, 하나는 반드시 남깁니다.
- **앱 제거:** 앱의 공식 제거 프로그램을 열고, 끝나면 남은 폴더를 보여 줍니다(Windows).
- **보안 점검:** 알려진 취약점, 악성 패키지, 파일에 그대로 적힌 비밀키를 찾습니다.
- **용량 지도:** 폴더마다 차지하는 크기와 지난 검사보다 늘어난 곳을 보여 줍니다.
- **개발 환경 정리:** npm, pip, Cargo 등의 캐시, 오래 쓰지 않은 프로젝트의 빌드 폴더, 쓰지 않는 Docker 데이터를 비웁니다.

찾은 파일은 왜 남았는지 이유와 위험도를 함께 보여 줍니다. 지울 때는 기본으로 격리함에 옮기므로 언제든 되돌릴 수 있습니다.

## 설치

### Windows

1. [최신 릴리스](https://github.com/niceguy61/hauntless/releases/latest)에서 `Hauntless_<버전>_x64-setup.exe`를 받습니다.
2. 실행해 설치합니다. 관리자 권한은 필요하지 않습니다.

공인 인증서로 서명한 파일이 아니어서 Windows가 경고를 띄울 수 있습니다.

Windows에서는 새 버전이 나오면 앱이 알려 주고, **지금 업데이트**를 누르면 내려받아 설치한 뒤 다시 열립니다. 업데이트 파일은 서명을 확인한 뒤에만 설치합니다.

<details>
<summary><b>GhostBuster를 쓰고 있었다면</b></summary>

Hauntless의 이전 이름이 GhostBuster입니다.

- **v0.1.6:** 앱 안에서 업데이트하면 설정, 정리 이력, 격리함을 그대로 이어받고 이전 앱은 자동으로 제거됩니다.
- **v0.1.5 이하(MSI):** 설치 파일을 직접 실행한 뒤, Windows 설정의 앱 목록에서 GhostBuster를 제거해 주세요.

</details>

### macOS (초기 버전)

1. [v0.4.0 릴리스](https://github.com/niceguy61/hauntless/releases/tag/v0.4.0)에서 `Hauntless_0.4.0_universal.dmg`를 받습니다. Intel과 Apple Silicon Mac에서 함께 쓰는 파일입니다.
2. 파일을 열고 Hauntless를 응용 프로그램 폴더로 옮깁니다.
3. Apple의 공증을 받지 않은 앱이라 처음 열 때 macOS가 막습니다. 한 번 열어 본 뒤 **시스템 설정 > 개인정보 보호 및 보안**에서 **그래도 열기**를 누르세요. ([Apple 안내](https://support.apple.com/ko-kr/102445))

아직 기능을 충분히 확인하지 못한 초기 버전입니다. 자동 업데이트를 지원하지 않으므로 새 버전은 직접 내려받아야 합니다. 지운 앱의 데이터 폴더 찾기와 Windows Defender 검사처럼 Windows에만 있는 기능은 동작하지 않습니다. 직접 빌드하는 방법과 제한 사항은 [MACOS.md](MACOS.md)에 있습니다.

## 주요 기능

### 남은 파일 찾기

원하는 폴더만 골라 빠르게 검사하거나, 사용자 프로필이나 드라이브 전체를 검사합니다.

| 위험도별 목록 | 용량을 면적으로 보는 트리맵 |
|---|---|
| ![스캔 결과 목록](docs/screenshots/02-scan.png) | ![스캔 결과 트리맵](docs/screenshots/03-treemap.png) |

- **지운 앱의 데이터 폴더:** 설치된 프로그램 목록과 대조해 주인이 없는 AppData 폴더를 찾습니다.
- **깨진 바로가기, 오래된 임시 파일, Windows.old**
- **대용량 파일:** AI 모델, 영상, 디스크 이미지, 압축 파일 등을 기준 용량에 따라 찾습니다.
- **검색:** `*.gguf`, `ext:onnx`처럼 이름이나 확장자로 좁힙니다.
- **바이러스 검사:** 지우기 전에 선택한 파일을 Windows Defender로 검사할 수 있습니다.

앱 데이터 폴더, 바로가기, 임시 파일은 사용자 프로필이 검사 범위에 들어 있을 때만 찾습니다.

### 취약점과 악성 패키지

<img src="docs/screenshots/04-vulnerabilities.png" width="860" alt="악성 패키지와 실제 공격에 사용된 취약점이 맨 위에 표시된 검사 결과" />

프로젝트의 의존성 파일을 읽어 [OSV.dev](https://osv.dev)에서 알려진 취약점을 조회합니다. 급한 것부터 볼 수 있도록 다음 순서로 보여 줍니다.

1. **악성 패키지:** 악성코드로 신고된 버전을 쓰고 있으면 가장 먼저 경고합니다.
2. **실제 공격에 사용된 취약점:** 미국 CISA의 [KEV 목록](https://www.cisa.gov/known-exploited-vulnerabilities-catalog)에 있는 항목을 표시합니다.
3. **그 밖의 취약점:** 심각도 순으로 보여 주고, 수정된 버전이 있으면 함께 알려 줍니다.

**원인 추적**은 npm에서 어떤 직접 의존성이 문제의 패키지를 가져왔는지 찾습니다. **패치**는 실행할 내용을 먼저 보여 준 뒤 적용합니다. 한 번 조회한 취약점 정보는 저장해 두고, 바뀐 것만 다시 받아 다음 검사가 빨라집니다.

| 언어 | 읽는 파일 |
|---|---|
| Node.js | `package-lock.json`, `yarn.lock` |
| Python | `requirements.txt`, `poetry.lock` |
| Rust | `Cargo.lock` |
| Go | `go.mod` |
| Java | `pom.xml` |
| .NET | `packages.config` |

### 비밀키 노출 검사

<img src="docs/screenshots/05-secrets.png" width="860" alt="파일별로 찾은 비밀키와 Git 포함 여부를 보여 주는 화면" />

`.env`, 소스 코드, 설정 파일에 그대로 적힌 API 키, 토큰, 비밀번호를 찾습니다. 검사는 PC 안에서만 하고 값은 가려서 보여 줍니다. **Git에 포함된 파일인지**도 표시하므로 이미 공유됐을 수 있는 키부터 교체할 수 있습니다. 지난 Git 기록은 검사하지 않습니다. 제품별 형식은 [gitleaks](https://github.com/gitleaks/gitleaks)(MIT)의 규칙도 함께 쓰며, Claude, Cursor, Codex 같은 AI 도구의 설정 파일은 선택한 폴더와 관계없이 검사합니다.

### 개발 환경 정리와 격리함

| 캐시와 Docker 정리 | 되돌릴 수 있는 격리함 |
|---|---|
| ![개발 환경 정리](docs/screenshots/06-dev-cleanup.png) | ![격리함](docs/screenshots/07-quarantine.png) |

- **언어별 캐시:** 크기와 실행할 명령을 먼저 보여 주고, 다시 내려받아야 하는 캐시는 따로 알립니다.
- **프로젝트 빌드 폴더:** 프로젝트 파일 옆에 있는 `node_modules`, `target`, `.venv` 등을 찾습니다. 30일 넘게 손대지 않았고 Git에 올라가지 않은 폴더만 미리 선택하며, 정리한 폴더는 같은 드라이브의 격리함으로 옮깁니다.
- **Docker:** 쓰지 않는 이미지, 멈춘 컨테이너, 빌드 캐시를 비우고 Docker Scout로 이미지의 취약점을 봅니다.
- **격리함:** 옮겨 둔 파일을 원래 자리로 되돌리거나 완전히 삭제합니다. Windows 시스템 폴더는 지울 수 없게 막아 둡니다.

### 그 밖에

- **대시보드:** 정리할 수 있는 용량, CPU·메모리·GPU·디스크 상태, 지금까지의 정리 이력
- **AI 해설(선택):** 파일이 무엇인지, 지워도 되는지 설명합니다. 연결 방법은 아래 [AI 연결](#ai-연결)에 있습니다.
- **한국어와 영어 화면**

## AI 연결

설정 → AI 연결에서 세 가지 중 하나를 고릅니다. v0.3.0부터 쓸 수 있습니다.

| 방식 | 필요한 것 | 요금 |
|---|---|---|
| 구독 중인 CLI | 이 PC에 설치하고 로그인한 Claude Code, Codex, Grok Build 중 하나 | 구독 사용량에서 차감 |
| API 키 | Anthropic, OpenAI, xAI(Grok), NVIDIA 중 한 곳의 키 | 사용한 만큼 과금될 수 있음 |
| 직접 입력 | Ollama, LM Studio 같은 OpenAI 호환 주소와 모델 이름 | 서버에 따라 다름 |

- 구독 방식은 설치된 CLI를 그대로 실행합니다. 로그인은 각 CLI에서 직접 하며, Hauntless는 로그인 정보를 읽거나 저장하지 않습니다.
- 파일 이름에 섞인 지시문에 속지 않도록, CLI의 파일 접근과 명령 실행 기능을 끄고 빈 폴더에서 실행합니다.
- API 키는 설정 파일이 아니라 Windows 자격 증명 관리자나 macOS 키체인에 보관합니다.
- Hauntless는 Anthropic, OpenAI, xAI와 관련이 없는 별개의 앱입니다. 각 서비스의 약관과 사용 한도가 적용됩니다.

## 외부로 보내는 정보

파일 내용과 찾은 비밀키는 외부로 보내지 않습니다. 기능에 따라 다음 정보만 주고받습니다.

| 기능 | 연결하는 곳 | 보내는 정보 |
|---|---|---|
| 취약점 검사 | OSV.dev, CISA | 패키지 이름과 버전(OSV.dev만) |
| 원인 추적과 패치 | npm 등 패키지 저장소 | 패키지 이름과 버전 |
| 업데이트 확인 | GitHub | 없음(최신 버전 정보를 내려받음) |
| AI 해설 | 설정에서 고른 AI 서비스 | 선택한 항목의 이름, 경로, 크기, 파일 수, 수정 시기, 찾은 이유 |
| Docker 이미지 검사 | Docker Scout | `docker scout` 명령이 처리 |
| 화면의 서비스 로고 | Google | 로고를 내려받을 사이트 주소 |

## 개발

Node.js 22 이상, Rust(stable-msvc), Visual Studio C++ 빌드 도구, WebView2가 필요합니다.

```powershell
npm install
npm run tauri dev      # 개발 실행
npm run tauri build    # 설치 파일 만들기
```

NVIDIA 연결의 기본값은 `.env`의 `NVIDIA_API_KEY`, `NVIDIA_BASE_URL`, `NVIDIA_MODEL`로도 넣을 수 있습니다.

화면은 React와 TypeScript, 나머지는 Rust와 Tauri 2로 만들었습니다.

```
src/                 화면 (components, lib, i18n.tsx)
src-tauri/src/
  scanner/           남은 파일과 대용량 파일 찾기
  deps.rs osv.rs     의존성 파일 읽기, 취약점 조회
  origin.rs autofix.rs   원인 추적, 패치
  secrets.rs         비밀키 검사
  space.rs           폴더 크기 측정과 비교
  mft.rs             드라이브 전체 빠른 스캔 (NTFS 파일 목록 읽기)
  install_guard.rs   악성 패키지 차단 도구 확인
  duplicates.rs      내용이 같은 파일 찾기
  uninstall.rs       제거 프로그램 실행과 남은 폴더 찾기
  projects.rs        프로젝트 빌드 폴더 찾기
  dev_env.rs docker.rs   캐시와 Docker 정리
  ai/                AI 해설 (구독 CLI, API 키, 직접 입력)
  safety.rs          격리, 복구, 보호 경로
scripts/release.mjs  서명된 설치 파일과 업데이트 정보 만들기
```

<details>
<summary><b>릴리스 만들기</b></summary>

```powershell
aws sso login --profile sso
$env:AWS_PROFILE = "sso"
npm run release                                  # 서명된 설치 파일과 latest.json 만들기
npm run release -- --publish --notes notes.md    # 빌드한 뒤 GitHub 릴리스로 공개
```

- 업데이터 서명 키는 AWS Parameter Store의 `/ghostbuster/updater/*`에서 읽습니다. 이전 이름의 경로지만, 같은 키를 계속 써야 설치된 앱이 업데이트를 받을 수 있으므로 바꾸지 않습니다.
- 모든 공개 릴리스에는 `latest.json`이 있어야 합니다. 빠지면 설치된 앱이 업데이트를 찾지 못합니다.

</details>

<p align="center"><sub>Kiro Hackathon에서 시작한 프로젝트입니다. 스크린샷은 예시 폴더와 예시 데이터로 찍었습니다.</sub></p>
