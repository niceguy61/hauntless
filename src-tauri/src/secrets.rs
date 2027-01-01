//! 선택한 폴더의 텍스트 파일에서 노출된 비밀키를 찾는다.
//! 모든 처리는 이 PC 안에서만 하며, 찾은 값 자체는 결과에 담지 않고 앞 몇 글자만 남긴다.

use crate::scanner::walk::par_walk_dir;
use regex::bytes::{Regex, RegexSet};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024;
const MAX_FINDINGS: usize = 2000;

/// 내려받은 라이브러리나 도구 캐시. 화면 설명(`secret.skips`)과 함께 바꿀 것.
/// dist·build·windows처럼 프로젝트 안에서도 쓰는 이름은 넣지 않는다. 배포 번들에 박힌 키를 놓치게 된다.
const SKIP_DIRS: &[&str] = &[
    "node_modules", ".git", "target", ".idea", ".venv", "venv", "site-packages", "__pycache__",
    ".next", ".nuxt", ".cache", ".turbo", ".gradle", ".terraform", ".pytest_cache", ".pnpm-store",
    ".pnpm", "hf-cache", "uv-cache", "appdata", "program files", "program files (x86)",
    "$recycle.bin", "system volume information",
];

const BINARY_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "mp3", "mp4", "wav", "ogg", "flac", "mov",
    "avi", "mkv", "webm", "zip", "gz", "7z", "rar", "tar", "xz", "bz2", "zst", "exe", "dll", "so",
    "dylib", "lib", "pdb", "obj", "o", "a", "class", "jar", "wasm", "pdf", "docx", "xlsx", "pptx",
    "ttf", "otf", "woff", "woff2", "bin", "dat", "db", "sqlite", "pyc", "onnx", "gguf",
    "safetensors", "npy", "npz", "parquet", "msi", "iso",
];

struct Rule {
    label: &'static str,
    /// 캡처 그룹 1이 비밀값.
    pattern: &'static str,
}

const RULES: &[Rule] = &[
    Rule { label: "AWS Access Key", pattern: r"\b((?:AKIA|ASIA)[A-Z2-7]{16})\b" },
    Rule { label: "GitHub Token", pattern: r"\b(gh[pousr]_[A-Za-z0-9]{36,}|github_pat_[A-Za-z0-9_]{80,})" },
    Rule { label: "GitLab Token", pattern: r"\b(glpat-[A-Za-z0-9_\-]{20,})" },
    Rule { label: "Slack Token", pattern: r"\b(xox[abeprs]-[A-Za-z0-9\-]{20,})" },
    Rule { label: "Slack Webhook", pattern: r"(https://hooks\.slack\.com/services/T[A-Z0-9]+/B[A-Z0-9]+/[A-Za-z0-9]{20,})" },
    Rule { label: "Google API Key", pattern: r"\b(AIza[A-Za-z0-9_\-]{35})" },
    Rule { label: "Anthropic API Key", pattern: r"\b(sk-ant-[A-Za-z0-9_\-]{40,})" },
    Rule { label: "OpenAI API Key", pattern: r"\b(sk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_\-]{16,}T3BlbkFJ[A-Za-z0-9_\-]{16,})" },
    Rule { label: "NVIDIA API Key", pattern: r"\b(nvapi-[A-Za-z0-9_\-]{40,})" },
    Rule { label: "Hugging Face Token", pattern: r"\b(hf_[A-Za-z0-9]{34,})" },
    Rule { label: "Stripe Live Key", pattern: r"\b([sr]k_live_[A-Za-z0-9]{20,})" },
    Rule { label: "npm Token", pattern: r"\b(npm_[A-Za-z0-9]{36})\b" },
    Rule { label: "PyPI Token", pattern: r"\b(pypi-AgEIcHlwaS5vcmc[A-Za-z0-9_\-]{40,})" },
    Rule { label: "Private Key", pattern: r"(-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----)(?:\\n|\s)+[A-Za-z0-9+/=:\-]{20,}" },
    Rule { label: "Database URL", pattern: r#"\b(?:postgres(?:ql)?|mysql|mariadb|mongodb(?:\+srv)?|rediss?|amqps?)(?:\+[a-z0-9]+)?://[^\s:/@"'<>]*:([^\s@/"'<>]{4,})@[^\s"'<>]+"# },
];

/// 제품별 형식이 없는 값은 오탐이 많아 `.env` 계열 파일에서만 변수 이름으로 판단한다.
const ENV_PATTERN: &str = r#"(?im)^[ \t]*(?:export[ \t]+)?([A-Z0-9_]*(?:SECRET|TOKEN|PASSWORD|PASSWD|API_?KEY|PRIVATE_KEY|ACCESS_KEY)(?:_[A-Z0-9]+)*)[ \t]*=[ \t]*["']?([^\s"'#]{8,})"#;

const PLACEHOLDERS: &[&str] = &[
    "example", "your", "changeme", "change-me", "change_me", "placeholder", "xxxx", "dummy",
    "replace", "insert", "sample", "****", "....", "${", "{{", "<", "%(",
];

#[derive(Debug, Clone, Serialize)]
pub struct SecretFinding {
    pub label: String,
    /// 형식이 확실한 키면 "high", 변수 이름으로 추정한 값이면 "medium".
    pub confidence: &'static str,
    pub file: String,
    pub line: usize,
    pub preview: String,
    /// Git이 추적 중인 파일인지. 저장소 밖이거나 git이 없으면 None.
    pub tracked: Option<bool>,
}

#[derive(Debug, Default, Serialize)]
pub struct SecretReport {
    pub findings: Vec<SecretFinding>,
    pub total: usize,
    pub files: u64,
    /// 너무 커서 읽지 않은 파일 수.
    pub skipped_large: u64,
    /// 권한 문제 등으로 읽지 못한 파일 수.
    pub unreadable: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
}

pub struct Matcher {
    set: RegexSet,
    rules: Vec<Regex>,
    env: Regex,
}

fn is_placeholder(value: &[u8]) -> bool {
    let v = String::from_utf8_lossy(value).to_lowercase();
    PLACEHOLDERS.iter().any(|p| v.contains(p)) || v.chars().collect::<HashSet<_>>().len() < 4
}

fn is_env_file(path: &Path) -> bool {
    let n = path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    n == ".env" || n.starts_with(".env.") || n.ends_with(".env")
}

/// (라벨, 신뢰도, 줄 번호, 가린 미리보기)
type Hit = (String, &'static str, usize, String);

impl Matcher {
    pub fn new() -> Self {
        Self {
            set: RegexSet::new(RULES.iter().map(|r| r.pattern)).expect("secret rules"),
            rules: RULES
                .iter()
                .map(|r| Regex::new(r.pattern).expect("secret rule"))
                .collect(),
            env: Regex::new(ENV_PATTERN).expect("env rule"),
        }
    }

    pub fn find(&self, path: &Path, data: &[u8]) -> Vec<Hit> {
        let line_of = |pos: usize| data[..pos].iter().filter(|b| **b == b'\n').count() + 1;
        let mut out: Vec<Hit> = Vec::new();
        let mut lines = HashSet::new();

        for i in self.set.matches(data).iter() {
            for cap in self.rules[i].captures_iter(data) {
                let Some(m) = cap.get(1) else { continue };
                if is_placeholder(m.as_bytes()) {
                    continue;
                }
                let label = RULES[i].label;
                let preview = match label {
                    "Private Key" => "-----BEGIN … PRIVATE KEY-----".to_string(),
                    "Database URL" => "••••••••".to_string(),
                    _ => format!("{}••••••••", String::from_utf8_lossy(&m.as_bytes()[..6])),
                };
                let line = line_of(m.start());
                lines.insert(line);
                out.push((label.to_string(), "high", line, preview));
            }
        }
        if is_env_file(path) {
            for cap in self.env.captures_iter(data) {
                let line = line_of(cap[1].as_ptr() as usize - data.as_ptr() as usize);
                if is_placeholder(&cap[2]) || lines.contains(&line) {
                    continue;
                }
                let name = String::from_utf8_lossy(&cap[1]).to_string();
                out.push((name.clone(), "medium", line, format!("{name}=••••••••")));
            }
        }
        out
    }
}

pub fn scan<F: Fn(u64, u64, &str) + Sync>(
    roots: &[PathBuf],
    exclusions: &[String],
    cancel: &AtomicBool,
    on_progress: F,
) -> SecretReport {
    let start = Instant::now();
    let matcher = Matcher::new();
    let excluded = crate::settings::ExclusionSet::new(exclusions);
    let (files, large, unreadable) = (AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let found = AtomicU64::new(0);
    let findings: Mutex<Vec<SecretFinding>> = Mutex::new(Vec::new());

    for root in crate::settings::dedupe_roots(roots) {
        par_walk_dir(
            &root,
            cancel,
            |dir, _| {
                let name = dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                !SKIP_DIRS.contains(&name.as_str()) && !excluded.contains(dir)
            },
            |file, _, meta| {
                let ext = file
                    .extension()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if meta.len() == 0 || BINARY_EXTS.contains(&ext.as_str()) || excluded.contains(file)
                {
                    return;
                }
                if meta.len() > MAX_FILE_SIZE {
                    large.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                let Ok(data) = std::fs::read(file) else {
                    unreadable.fetch_add(1, Ordering::Relaxed);
                    return;
                };
                let n = files.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 500 == 0 {
                    on_progress(n, found.load(Ordering::Relaxed), &file.to_string_lossy());
                }
                if data[..data.len().min(1024)].contains(&0) {
                    return;
                }
                let hits = matcher.find(file, &data);
                if hits.is_empty() {
                    return;
                }
                found.fetch_add(hits.len() as u64, Ordering::Relaxed);
                let path = file.to_string_lossy().to_string();
                let mut all = findings.lock().unwrap_or_else(|e| e.into_inner());
                all.extend(hits.into_iter().map(|(label, confidence, line, preview)| {
                    SecretFinding {
                        label,
                        confidence,
                        file: path.clone(),
                        line,
                        preview,
                        tracked: None,
                    }
                }));
            },
        );
    }

    let mut findings = findings.into_inner().unwrap_or_default();
    mark_tracked(&mut findings);
    findings.sort_by(|a, b| {
        let rank = |f: &SecretFinding| (f.tracked != Some(true), f.confidence != "high");
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.file.cmp(&b.file))
            .then_with(|| a.line.cmp(&b.line))
    });
    let total = findings.len();
    findings.truncate(MAX_FINDINGS);
    SecretReport {
        findings,
        total,
        files: files.into_inner(),
        skipped_large: large.into_inner(),
        unreadable: unreadable.into_inner(),
        cancelled: cancel.load(Ordering::Relaxed),
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

fn repo_root(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| d.join(".git").exists())
        .map(Path::to_path_buf)
}

/// 찾은 파일이 Git에 올라가 있는지 저장소별로 한꺼번에 확인한다 (읽기 전용).
fn mark_tracked(findings: &mut [SecretFinding]) {
    let mut by_repo: HashMap<PathBuf, HashSet<PathBuf>> = HashMap::new();
    for f in findings.iter() {
        let p = PathBuf::from(&f.file);
        if let Some(r) = repo_root(&p) {
            by_repo.entry(r).or_default().insert(p);
        }
    }
    let mut state: HashMap<String, bool> = HashMap::new();
    for (repo, files) in by_repo {
        let files: Vec<PathBuf> = files.into_iter().collect();
        for chunk in files.chunks(50) {
            let rel = |p: &PathBuf| {
                p.strip_prefix(&repo)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default()
            };
            let mut cmd = Command::new("git");
            cmd.arg("-C")
                .arg(&repo)
                .args(["-c", "core.fsmonitor=false", "--literal-pathspecs", "ls-files", "-z", "--"])
                .args(chunk.iter().map(rel));
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            }
            let Ok(out) = cmd.output() else { return apply(findings, &state) };
            if !out.status.success() {
                continue;
            }
            let listed: HashSet<String> = out
                .stdout
                .split(|b| *b == 0)
                .map(|s| String::from_utf8_lossy(s).to_string())
                .collect();
            for p in chunk {
                state.insert(p.to_string_lossy().to_string(), listed.contains(&rel(p)));
            }
        }
    }
    apply(findings, &state);
}

fn apply(findings: &mut [SecretFinding], state: &HashMap<String, bool>) {
    for f in findings {
        f.tracked = state.get(&f.file).copied();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 테스트용 가짜 키. 소스에 완성된 형태로 두지 않으려고 실행 중에 조립한다.
    fn fake(prefix: &str, n: usize) -> String {
        let body: String = "aB3dE5gH7jK9mN2pQ4sT6vW8yZ".chars().cycle().take(n).collect();
        format!("{prefix}{body}")
    }

    fn find(name: &str, text: &str) -> Vec<Hit> {
        Matcher::new().find(Path::new(name), text.as_bytes())
    }

    #[test]
    fn known_formats_are_found_with_line_and_masked() {
        let aws = format!("{}{}", "AKIA", "QWERTYUIOPASDFG2");
        for (label, key) in [
            ("AWS Access Key", aws),
            ("GitHub Token", fake("ghp_", 36)),
            ("Google API Key", fake("AIza", 35)),
            ("Anthropic API Key", fake("sk-ant-", 60)),
            ("NVIDIA API Key", fake("nvapi-", 64)),
            ("Hugging Face Token", fake("hf_", 34)),
            ("Stripe Live Key", fake("sk_live_", 24)),
        ] {
            let hits = find("app.ts", &format!("// a\nconst k = \"{key}\";\n"));
            assert_eq!(hits.len(), 1, "{label}");
            assert_eq!((hits[0].0.as_str(), hits[0].1, hits[0].2), (label, "high", 2));
            assert!(!hits[0].3.contains(&key[8..]), "{label} leaked");
        }
    }

    #[test]
    fn database_password_and_private_key() {
        let url = format!("url = postgres://admin:{}@db.local/x", "s3cr3tPw9");
        let hits = find("conf.py", &url);
        assert_eq!(hits[0].0, "Database URL");
        assert!(!hits[0].3.contains("s3cr"));
        let pem = format!("-----BEGIN {} KEY-----\n{}\n", "RSA PRIVATE", fake("MII", 60));
        assert_eq!(find("id.pem", &pem)[0].0, "Private Key");
    }

    #[test]
    fn env_values_only_in_env_files_and_not_placeholders() {
        let text = "PORT=3000\nDB_PASSWORD=hunter2hunter2\nAPI_KEY=your-api-key-here\nJWT_SECRET=${JWT}aaaa\n";
        let hits = find(".env.local", text);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].0.as_str(), hits[0].1, hits[0].2), ("DB_PASSWORD", "medium", 2));
        assert!(!hits[0].3.contains("hunter2"));
        assert!(find("notes.txt", text).is_empty());
        assert!(find("a.md", &format!("{}{}", "AKIA", "IOSFODNN7EXAMPLE")).is_empty());
    }

    #[test]
    fn scan_marks_git_tracked_files_and_skips_libraries() {
        let base = std::env::temp_dir().join(format!("gb_secret_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("node_modules")).unwrap();
        let line = "DB_PASSWORD=hunter2hunter2\n";
        for f in [".env", ".env.local", "node_modules/.env"] {
            std::fs::write(base.join(f), line).unwrap();
        }
        let git = |args: &[&str]| {
            Command::new("git").arg("-C").arg(&base).args(args).output().unwrap()
        };
        git(&["init", "-q"]);
        git(&["add", ".env"]);
        let r = scan(&[base.clone()], &[], &AtomicBool::new(false), |_, _, _| {});
        let got: Vec<_> = r
            .findings
            .iter()
            .map(|f| (f.file.rsplit(['\\', '/']).next().unwrap(), f.tracked))
            .collect();
        assert_eq!(got, [(".env", Some(true)), (".env.local", Some(false))]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn build_outputs_and_project_folders_are_scanned() {
        let base = std::env::temp_dir().join(format!("gb_secret_out_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dirs = ["build", "coverage", "dist", "out", "recovery", "vendor", "windows"];
        for d in dirs {
            std::fs::create_dir_all(base.join(d)).unwrap();
            std::fs::write(base.join(d).join("app.js"), fake("ghp_", 36)).unwrap();
        }
        let r = scan(&[base.clone()], &[], &AtomicBool::new(false), |_, _, _| {});
        let got: Vec<_> = r
            .findings
            .iter()
            .map(|f| f.file.rsplit(['\\', '/']).nth(1).unwrap())
            .collect();
        assert_eq!(got, dirs);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pnpm_store_is_not_scanned() {
        let base = std::env::temp_dir().join(format!("gb_secret_pnpm_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let line = "DB_PASSWORD=hunter2hunter2\n";
        let store = base.join(".pnpm-store").join("v11").join("files").join("ab");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join(".env"), line).unwrap();
        std::fs::write(base.join(".env"), line).unwrap();

        let r = scan(&[base.clone()], &[], &AtomicBool::new(false), |_, _, _| {});
        let env_files = r
            .findings
            .iter()
            .filter(|f| f.file.rsplit(['\\', '/']).next() == Some(".env"))
            .count();
        // 스토어 안의 .env는 건너뛰고 루트의 .env만 검사한다.
        assert_eq!(env_files, 1, "{:?}", r.findings);
        let _ = std::fs::remove_dir_all(&base);
    }
}
