use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct CacheTarget {
    pub id: String,
    pub label: String,
    pub tool: String,
    pub path: String,
    pub size: u64,
    pub exists: bool,
    pub cleanable: bool,
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DevEnvScan {
    pub targets: Vec<CacheTarget>,
    pub total: u64,
}

struct Spec {
    id: &'static str,
    label: String,
    tool: &'static str,
    path: PathBuf,
    command: Option<&'static str>,
}

fn local() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir)
}

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("C:\\"))
}

/// 환경 변수로 옮긴 위치. 없으면 None.
fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn specs() -> Vec<Spec> {
    // Windows는 %LOCALAPPDATA%, macOS는 ~/Library/Caches
    let c = dirs::cache_dir().unwrap_or_else(local);
    let h = home();
    let win = cfg!(windows);
    // npm과 uv는 macOS에서도 홈 폴더 아래를 쓴다.
    let npm = if win { c.join("npm-cache") } else { h.join(".npm") };
    let uv = env_dir("UV_CACHE_DIR")
        .unwrap_or_else(|| if win { c.join("uv").join("cache") } else { h.join(".cache").join("uv") });
    let pnpm_home = if cfg!(target_os = "macos") { h.join("Library").join("pnpm") } else { local().join("pnpm") };
    let huggingface = env_dir("HF_HUB_CACHE").unwrap_or_else(|| {
        env_dir("HF_HOME").unwrap_or_else(|| h.join(".cache").join("huggingface")).join("hub")
    });
    let mut v = vec![
        Spec {
            id: "npm-cache",
            label: msg!("npm 캐시", "npm cache"),
            tool: "Node.js",
            path: npm,
            command: Some("npm cache clean --force"),
        },
        Spec {
            id: "yarn-cache",
            label: msg!("Yarn 캐시", "Yarn cache"),
            tool: "Node.js",
            path: if win { c.join("Yarn").join("Cache") } else { c.join("Yarn") },
            command: Some("yarn cache clean"),
        },
        Spec {
            id: "pnpm-store",
            label: msg!("pnpm 스토어", "pnpm store"),
            tool: "Node.js",
            path: pnpm_home.join("store"),
            command: Some("pnpm store prune"),
        },
        Spec {
            id: "pip-cache",
            label: msg!("pip 캐시", "pip cache"),
            tool: "Python",
            path: if win { c.join("pip").join("Cache") } else { c.join("pip") },
            command: Some("pip cache purge"),
        },
        Spec {
            id: "uv-cache",
            label: msg!("uv 캐시", "uv cache"),
            tool: "Python",
            path: uv,
            command: Some("uv cache clean"),
        },
        Spec {
            id: "huggingface",
            label: msg!("Hugging Face 모델", "Hugging Face models"),
            tool: "Python",
            path: huggingface,
            command: None,
        },
        Spec {
            id: "playwright",
            label: msg!("Playwright 브라우저", "Playwright browsers"),
            tool: "Node.js",
            path: c.join("ms-playwright"),
            command: None,
        },
        Spec {
            id: "go-build",
            label: msg!("Go 빌드 캐시", "Go build cache"),
            tool: "Go",
            path: c.join("go-build"),
            command: Some("go clean -cache"),
        },
        Spec {
            id: "go-mod",
            label: msg!("Go 모듈 캐시", "Go module cache"),
            tool: "Go",
            path: h.join("go").join("pkg").join("mod"),
            command: Some("go clean -modcache"),
        },
        Spec {
            id: "cargo-registry",
            label: msg!("Cargo 레지스트리 캐시", "Cargo registry cache"),
            tool: "Rust",
            path: h.join(".cargo").join("registry"),
            command: None,
        },
        Spec {
            id: "cargo-git",
            label: msg!("Cargo git 캐시", "Cargo git cache"),
            tool: "Rust",
            path: h.join(".cargo").join("git"),
            command: None,
        },
        Spec {
            id: "gradle-caches",
            label: msg!("Gradle 캐시", "Gradle caches"),
            tool: "Java",
            path: h.join(".gradle").join("caches"),
            command: None,
        },
        Spec {
            id: "nuget-packages",
            label: msg!("NuGet 패키지", "NuGet packages"),
            tool: ".NET",
            path: h.join(".nuget").join("packages"),
            command: Some("dotnet nuget locals all --clear"),
        },
        Spec {
            id: "maven-repo",
            label: msg!("Maven 저장소", "Maven repository"),
            tool: "Java",
            path: h.join(".m2").join("repository"),
            command: None,
        },
    ];
    if cfg!(target_os = "macos") {
        v.push(Spec {
            id: "xcode-derived",
            label: msg!("Xcode 빌드 데이터", "Xcode derived data"),
            tool: "Xcode",
            path: h.join("Library").join("Developer").join("Xcode").join("DerivedData"),
            command: None,
        });
    }
    v.retain(|s| s.path.exists());
    v
}

fn dir_size(path: &PathBuf) -> u64 {
    crate::scanner::walk::dir_stats(path).0
}

pub fn scan() -> DevEnvScan {
    let targets: Vec<CacheTarget> = specs()
        .into_iter()
        .map(|s| {
            let size = dir_size(&s.path);
            CacheTarget {
                id: s.id.to_string(),
                label: s.label,
                tool: s.tool.to_string(),
                path: s.path.to_string_lossy().to_string(),
                size,
                exists: true,
                cleanable: s.command.is_some(),
                command: s.command.map(|c| c.to_string()),
            }
        })
        .collect();
    // 화면에 '예상 절감량'으로 보이므로 앱이 정리할 수 있는 것만 더한다.
    let total = targets.iter().filter(|t| t.cleanable).map(|t| t.size).sum();
    DevEnvScan { targets, total }
}

pub fn clean(id: &str) -> Result<String, String> {
    let spec = specs().into_iter().find(|s| s.id == id);
    let command = match spec {
        Some(s) => s.command,
        None => return Err(msg!("알 수 없는 캐시 대상: {id}", "Unknown cache: {id}")),
    };
    let command = command.ok_or_else(|| msg!("이 캐시는 자동 정리를 지원하지 않습니다. 직접 삭제하세요.", "This cache can't be cleaned automatically. Delete it manually."))?;

    let output = crate::shell::shell(command)
        .output()
        .map_err(|e| msg!("실행 실패: {e}", "Could not run: {e}"))?;

    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    let text = text.trim().to_string();

    if output.status.success() {
        Ok(if text.is_empty() {
            msg!("정리 완료", "Cleaned")
        } else {
            text
        })
    } else {
        Err(msg!(
            "명령 실패 (exit {}): {}",
            "Command failed (exit {}): {}",
            output.status.code().unwrap_or(-1),
            text
        ))
    }
}

#[derive(Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub version: String,
}

pub fn toolchains() -> Vec<ToolInfo> {
    let tools = [
        ("Node.js", "node", "--version"),
        ("npm", "npm", "--version"),
        ("pnpm", "pnpm", "--version"),
        ("Yarn", "yarn", "--version"),
        ("Python", "python", "--version"),
        ("pip", "pip", "--version"),
        ("Rust", "rustc", "--version"),
        ("Cargo", "cargo", "--version"),
        ("Go", "go", "version"),
        ("Java", "java", "-version"),
        ("dotnet", "dotnet", "--version"),
        ("Git", "git", "--version"),
    ];
    let mut out = Vec::new();
    for (name, bin, arg) in tools {
        if let Ok(o) = std::process::Command::new(bin).arg(arg).output() {
            let mut text = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if text.is_empty() {
                text = String::from_utf8_lossy(&o.stderr).trim().to_string();
            }
            if text.is_empty() {
                continue;
            }
            let first = text.lines().next().unwrap_or("").to_string();
            out.push(ToolInfo {
                name: name.to_string(),
                version: first,
            });
        }
    }
    out
}
