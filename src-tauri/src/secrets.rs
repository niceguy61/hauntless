//! 선택한 폴더의 텍스트 파일에서 노출된 비밀키를 찾는다.
//! 모든 처리는 이 PC 안에서만 하며, 찾은 값 자체는 결과에 담지 않고 앞 몇 글자만 남긴다.

use crate::scanner::walk::par_walk_dir;
use regex::bytes::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024;
/// `~/.claude.json`처럼 기록이 쌓여 커지는 설정 파일도 읽는다.
const MAX_AI_CONFIG_SIZE: u64 = 32 * 1024 * 1024;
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

/// AI 도구 설정(JSON, TOML, YAML)에서 이름으로 판단하는 값. `"API_KEY": "..."`, `"--token", "..."`, `Bearer ...`.
const AI_PATTERN: &str = r#"(?i)["']?([\w-]*(?:secret|token|password|passwd|api[_-]?key|private[_-]?key|access[_-]?key))["']?[ \t]*[:=,][ \t]*(?:["']([^"'\r\n]{8,})["']|([^\s"',{}\[\]]{8,}))|["']?(authorization)["']?[ \t]*[:=][ \t]*["']?(?:bearer|basic|token)[ \t]+([^\s"']{8,})"#;

/// 프로젝트 폴더에 두는 MCP 설정. 이름만으로 AI 도구 설정임을 알 수 있는 파일.
const AI_CONFIG_NAMES: &[&str] =
    &[".mcp.json", "mcp.json", "mcp_config.json", "claude_desktop_config.json"];

/// gitleaks에서 가져온 규칙. `scripts/update-secret-rules.py`로 만든다.
const GITLEAKS: &str = include_str!("../resources/gitleaks-rules.json");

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
    /// AI 도구의 설정 파일이면 도구 이름.
    pub ai_tool: Option<&'static str>,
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

#[derive(Deserialize)]
struct GitleaksFile {
    allow_paths: Vec<String>,
    allow: Vec<String>,
    stopwords: Vec<String>,
    rules: Vec<GitleaksRule>,
}

#[derive(Deserialize)]
struct GitleaksRule {
    label: String,
    regex: String,
    keywords: Vec<String>,
    /// 값 자체에는 고유한 형식이 없어 주변 이름으로 추정하는 규칙.
    context: bool,
    entropy: Option<f64>,
    group: Option<usize>,
    path: Option<String>,
    #[serde(default)]
    allow: Vec<String>,
    #[serde(default)]
    allow_match: Vec<String>,
    #[serde(skip)]
    compiled: OnceLock<CompiledRule>,
}

/// 실제로 쓰이는 규칙만 처음 쓸 때 컴파일한다.
struct CompiledRule {
    regex: Regex,
    path: Option<Regex>,
    allow: RegexSet,
    allow_match: RegexSet,
}

/// gitleaks는 Go 정규식이라 `\w` 등이 ASCII만 뜻한다.
fn ascii(pattern: &str) -> Regex {
    RegexBuilder::new(pattern).unicode(false).build().expect("gitleaks rule")
}

fn ascii_set(patterns: &[String]) -> RegexSet {
    RegexSetBuilder::new(patterns).unicode(false).build().expect("gitleaks allowlist")
}

impl GitleaksRule {
    fn compiled(&self) -> &CompiledRule {
        self.compiled.get_or_init(|| CompiledRule {
            regex: ascii(&self.regex),
            path: self.path.as_deref().map(ascii),
            allow: ascii_set(&self.allow),
            allow_match: ascii_set(&self.allow_match),
        })
    }
}

/// 규칙 전체를 돌리기 전에 파일에 들어 있는 단어로 볼 규칙만 고른다.
struct Gitleaks {
    rules: Vec<GitleaksRule>,
    keywords: RegexSet,
    /// `keywords`의 단어가 가리키는 규칙들.
    by_keyword: Vec<Vec<usize>>,
    allow_paths: RegexSet,
    allow: RegexSet,
    stopwords: Vec<String>,
}

impl Gitleaks {
    fn new() -> Self {
        let file: GitleaksFile = serde_json::from_str(GITLEAKS).expect("gitleaks rules");
        let mut words: Vec<&str> = Vec::new();
        let mut by_keyword: Vec<Vec<usize>> = Vec::new();
        for (i, rule) in file.rules.iter().enumerate() {
            for k in &rule.keywords {
                match words.iter().position(|w| w == k) {
                    Some(at) => by_keyword[at].push(i),
                    None => {
                        words.push(k);
                        by_keyword.push(vec![i]);
                    }
                }
            }
        }
        let keywords = RegexSetBuilder::new(words.iter().map(|w| regex::escape(w)))
            .unicode(false)
            .case_insensitive(true)
            .build()
            .expect("gitleaks keywords");
        Self {
            keywords,
            by_keyword,
            allow_paths: ascii_set(&file.allow_paths),
            allow: ascii_set(&file.allow),
            stopwords: file.stopwords,
            rules: file.rules,
        }
    }

    /// (규칙, 비밀값의 위치)
    fn find(&self, path: &Path, data: &[u8]) -> Vec<(&GitleaksRule, std::ops::Range<usize>)> {
        let mut out = Vec::new();
        let words = self.keywords.matches(data);
        if !words.matched_any() {
            return out;
        }
        let path = path.to_string_lossy().replace('\\', "/");
        if self.allow_paths.is_match(path.as_bytes()) {
            return out;
        }
        let mut ids: Vec<usize> =
            words.iter().flat_map(|w| self.by_keyword[w].iter().copied()).collect();
        ids.sort_unstable();
        ids.dedup();
        for id in ids {
            let rule = &self.rules[id];
            let c = rule.compiled();
            if c.path.as_ref().is_some_and(|p| !p.is_match(path.as_bytes())) {
                continue;
            }
            for cap in c.regex.captures_iter(data) {
                let whole = cap.get(0).expect("group 0");
                let secret = match rule.group {
                    Some(g) => cap.get(g),
                    None => cap.iter().skip(1).flatten().find(|m| !m.is_empty()),
                }
                .unwrap_or(whole);
                let value = secret.as_bytes();
                let text = String::from_utf8_lossy(value).to_lowercase();
                if rule.entropy.is_some_and(|min| entropy(value) <= min)
                    || self.allow.is_match(value)
                    || c.allow.is_match(value)
                    || c.allow_match.is_match(whole.as_bytes())
                    || self.stopwords.iter().any(|w| text.contains(w))
                {
                    continue;
                }
                out.push((rule, secret.range()));
            }
        }
        out
    }
}

/// 섀넌 엔트로피(비트/글자). 반복이 많은 값은 낮게 나온다.
fn entropy(value: &[u8]) -> f64 {
    let mut counts = [0usize; 256];
    value.iter().for_each(|b| counts[*b as usize] += 1);
    let n = value.len() as f64;
    counts
        .iter()
        .filter(|c| **c > 0)
        .map(|c| *c as f64 / n)
        .map(|p| -p * p.log2())
        .sum()
}

pub struct Matcher {
    set: RegexSet,
    rules: Vec<Regex>,
    gitleaks: Gitleaks,
    env: Regex,
    ai: Regex,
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

fn is_ai_config_name(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|n| AI_CONFIG_NAMES.contains(&n.to_string_lossy().to_lowercase().as_str()))
}

/// 값이 아니라 환경 변수 이름이나 숫자인지.
fn is_reference(value: &[u8]) -> bool {
    value.starts_with(b"$")
        || value.iter().all(|b| b.is_ascii_uppercase() || *b == b'_')
        || value.iter().all(|b| b.is_ascii_digit() || *b == b'.')
}

/// AI 도구가 키를 적어 두는 설정 파일의 고정 위치. 도구가 스스로 관리하는 로그인 저장소는 넣지 않는다.
fn ai_config_files(home: &Path, config: &Path) -> Vec<(&'static str, PathBuf)> {
    let code = config.join("Code").join("User");
    vec![
        ("Claude Desktop", config.join("Claude").join("claude_desktop_config.json")),
        ("Claude Code", home.join(".claude.json")),
        ("Claude Code", home.join(".claude").join("settings.json")),
        ("Cursor", home.join(".cursor").join("mcp.json")),
        ("Codex", home.join(".codex").join("config.toml")),
        ("Gemini CLI", home.join(".gemini").join("settings.json")),
        ("Windsurf", home.join(".codeium").join("windsurf").join("mcp_config.json")),
        ("VS Code", code.join("mcp.json")),
        ("VS Code", code.join("settings.json")),
        ("Continue", home.join(".continue").join("config.yaml")),
        ("Continue", home.join(".continue").join("config.json")),
        ("opencode", home.join(".config").join("opencode").join("opencode.json")),
    ]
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
            gitleaks: Gitleaks::new(),
            env: Regex::new(ENV_PATTERN).expect("env rule"),
            ai: Regex::new(AI_PATTERN).expect("ai rule"),
        }
    }

    /// `ai_config`: AI 도구 설정 파일이면 이름으로 판단하는 규칙도 쓴다.
    pub fn find(&self, path: &Path, data: &[u8], ai_config: bool) -> Vec<Hit> {
        let line_of = |pos: usize| data[..pos].iter().filter(|b| **b == b'\n').count() + 1;
        let mut out: Vec<Hit> = Vec::new();
        let mut lines = HashSet::new();
        // 같은 값을 여러 규칙이 찾으면 먼저 찾은 것만 남긴다.
        let mut spans: Vec<std::ops::Range<usize>> = Vec::new();

        for i in self.set.matches(data).iter() {
            for cap in self.rules[i].captures_iter(data) {
                let Some(m) = cap.get(1) else { continue };
                spans.push(m.range());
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
        for (rule, span) in self.gitleaks.find(path, data) {
            let value = &data[span.clone()];
            if spans.iter().any(|s| s.start < span.end && span.start < s.end) {
                continue;
            }
            spans.push(span.clone());
            if is_placeholder(value) {
                continue;
            }
            let line = line_of(span.start);
            lines.insert(line);
            // 추정 규칙의 값에는 제품 접두사가 없으므로 앞 글자도 남기지 않는다.
            let (confidence, shown) =
                if rule.context { ("medium", 0) } else { ("high", 6.min(value.len() / 4)) };
            let preview = format!("{}••••••••", String::from_utf8_lossy(&value[..shown]));
            out.push((rule.label.clone(), confidence, line, preview));
        }
        if ai_config {
            for cap in self.ai.captures_iter(data) {
                let Some(name) = cap.get(1).or(cap.get(4)) else { continue };
                let Some(value) = cap.get(2).or(cap.get(3)).or(cap.get(5)) else { continue };
                let range = value.range();
                if is_placeholder(value.as_bytes())
                    || is_reference(value.as_bytes())
                    || spans.iter().any(|s| s.start < range.end && range.start < s.end)
                {
                    continue;
                }
                spans.push(range);
                let name = String::from_utf8_lossy(name.as_bytes()).to_string();
                let line = line_of(value.start());
                out.push((name.clone(), "medium", line, format!("{name}=••••••••")));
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
    let home = dirs::home_dir().unwrap_or_default();
    let config = dirs::config_dir().unwrap_or_default();
    scan_with(roots, ai_config_files(&home, &config), exclusions, cancel, on_progress)
}

fn scan_with<F: Fn(u64, u64, &str) + Sync>(
    roots: &[PathBuf],
    ai_files: Vec<(&'static str, PathBuf)>,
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

    // 선택한 폴더와 관계없이 AI 도구 설정은 항상 본다. 대개 건너뛰는 AppData 안에 있다.
    let ai_files: Vec<(&'static str, PathBuf)> =
        ai_files.into_iter().filter(|(_, p)| p.is_file() && !excluded.contains(p)).collect();
    let check = |file: &Path, tool: Option<&'static str>| {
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
        let hits = matcher.find(file, &data, tool.is_some());
        if hits.is_empty() {
            return;
        }
        found.fetch_add(hits.len() as u64, Ordering::Relaxed);
        let path = file.to_string_lossy().to_string();
        let mut all = findings.lock().unwrap_or_else(|e| e.into_inner());
        all.extend(hits.into_iter().map(|(label, confidence, line, preview)| SecretFinding {
            label,
            confidence,
            file: path.clone(),
            line,
            preview,
            tracked: None,
            ai_tool: tool,
        }));
    };
    for (tool, file) in &ai_files {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if std::fs::metadata(file).is_ok_and(|m| m.len() > MAX_AI_CONFIG_SIZE) {
            large.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        check(file, Some(tool));
    }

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
                if ai_files.iter().any(|(_, p)| p == file) {
                    return;
                }
                if meta.len() > MAX_FILE_SIZE {
                    large.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                check(file, is_ai_config_name(file).then_some("MCP"));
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
        Matcher::new().find(Path::new(name), text.as_bytes(), false)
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
        let r = scan_with(&[base.clone()], vec![], &[], &AtomicBool::new(false), |_, _, _| {});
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
        let r = scan_with(&[base.clone()], vec![], &[], &AtomicBool::new(false), |_, _, _| {});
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

        let r = scan_with(&[base.clone()], vec![], &[], &AtomicBool::new(false), |_, _, _| {});
        let env_files = r
            .findings
            .iter()
            .filter(|f| f.file.rsplit(['\\', '/']).next() == Some(".env"))
            .count();
        // 스토어 안의 .env는 건너뛰고 루트의 .env만 검사한다.
        assert_eq!(env_files, 1, "{:?}", r.findings);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn gitleaks_rules_all_compile() {
        let g = Gitleaks::new();
        assert!(g.rules.len() > 200);
        for r in &g.rules {
            assert!(!r.keywords.is_empty(), "{}", r.label);
            r.compiled();
        }
    }

    #[test]
    fn gitleaks_rules_find_more_products_without_duplicates() {
        let hex = |n: usize| -> String { "9f3a1c7e5b2d8046".chars().cycle().take(n).collect() };
        for (label, key) in [
            ("DigitalOcean PAT", format!("{}{}", "dop_v1_", hex(64))),
            ("Shopify Access Token", format!("{}{}", "shpat_", hex(32))),
            ("Linear API Key", fake("lin_api_", 40)),
            ("GitHub Token", fake("ghp_", 36)),
        ] {
            let hits = find("app.ts", &format!("const k = \"{key}\";\n"));
            assert_eq!(hits.len(), 1, "{label}: {hits:?}");
            assert_eq!((hits[0].0.as_str(), hits[0].1), (label, "high"));
            assert!(!hits[0].3.contains(&key[8..]), "{label} leaked");
        }
        // 값에 접두사가 없는 규칙은 추정으로 표시하고 값은 한 글자도 보여 주지 않는다.
        let hits = find("app.ts", &format!("const datadogToken = \"{}\";\n", fake("", 40).to_lowercase()));
        assert_eq!((hits[0].1, hits[0].3.as_str()), ("medium", "••••••••"), "{hits:?}");
    }

    #[test]
    fn gitleaks_entropy_and_allowlists_drop_fake_values() {
        assert!(find("a.ts", &format!("k = \"{}{}\"", "dop_v1_", "ab".repeat(32))).is_empty());
        let lock = format!("x = \"{}{}\"", "lin_api_", fake("", 40));
        assert!(find("pnpm-lock.yaml", &lock).is_empty());
        assert!(entropy(b"aaaa") < 0.01 && (entropy(b"abcd") - 2.0).abs() < 0.01);
    }

    #[test]
    fn ai_tool_configs_are_checked_outside_selected_folders() {
        let base = std::env::temp_dir().join(format!("gb_secret_ai_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (home, project) = (base.join("home"), base.join("project"));
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let pw = "s3cr3tPw9xQ";
        std::fs::write(
            home.join(".cursor/mcp.json"),
            format!(r#"{{"env": {{"MY_API_KEY": "{pw}", "REF_TOKEN": "${{REF_TOKEN}}", "maxToken": 123456789}},
"args": ["--api-key", "{pw}2"], "headers": {{"Authorization": "Bearer {pw}3"}}}}"#),
        )
        .unwrap();
        std::fs::write(
            home.join(".codex/config.toml"),
            format!("env_key = \"OPENAI_API_KEY\"\nDB_PASSWORD = \"{pw}\"\n"),
        )
        .unwrap();
        std::fs::write(project.join(".mcp.json"), format!(r#"{{"SOME_TOKEN":"{pw}"}}"#)).unwrap();
        std::fs::write(project.join("other.json"), format!(r#"{{"SOME_TOKEN":"{pw}"}}"#)).unwrap();

        let files = ai_config_files(&home, &base.join("config"));
        let r = scan_with(&[project], files, &[], &AtomicBool::new(false), |_, _, _| {});
        let mut got: Vec<_> =
            r.findings.iter().map(|f| (f.ai_tool.unwrap(), f.label.as_str(), f.line)).collect();
        got.sort();
        assert_eq!(
            got,
            [
                ("Codex", "DB_PASSWORD", 2),
                ("Cursor", "--api-key", 2),
                ("Cursor", "Authorization", 2),
                ("Cursor", "MY_API_KEY", 1),
                ("MCP", "SOME_TOKEN", 1),
            ]
        );
        assert!(r.findings.iter().all(|f| !f.preview.contains("s3cr")));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 실제 폴더에서 속도와 검출 수를 잰다.
    /// `SECRET_BENCH=<folder> cargo test --release secret_bench -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn secret_bench() {
        let Ok(dir) = std::env::var("SECRET_BENCH") else { return };
        let r = scan_with(&[dir.into()], vec![], &[], &AtomicBool::new(false), |_, _, _| {});
        let mut by: HashMap<(String, &str), usize> = HashMap::new();
        for f in &r.findings {
            *by.entry((f.label.clone(), f.confidence)).or_default() += 1;
        }
        let mut by: Vec<_> = by.into_iter().collect();
        by.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!("files {} / {} ms / {} findings\n{by:#?}", r.files, r.duration_ms, r.total);
    }
}
