use serde::{Deserialize, Serialize};
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DESKTOP_PATHS: &[&str] = &[r"C:\Program Files\Docker\Docker\Docker Desktop.exe"];

#[derive(Debug, Clone, Serialize)]
pub struct DockerStatus {
    pub cli: bool,
    pub desktop_installed: bool,
    pub running: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DfEntry {
    #[serde(rename = "Type")]
    pub kind: String,
    #[serde(default, rename = "TotalCount")]
    pub count: String,
    #[serde(default, rename = "Active")]
    pub active: String,
    #[serde(default, rename = "Size")]
    pub size: String,
    #[serde(default, rename = "Reclaimable")]
    pub reclaimable: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DockerImage {
    pub repo_tag: String,
    pub size: String,
    pub id: String,
}

pub fn desktop_exe() -> Option<String> {
    DESKTOP_PATHS
        .iter()
        .find(|p| std::path::Path::new(p).exists())
        .map(|s| s.to_string())
}

fn docker_cmd() -> Command {
    let mut c = Command::new("docker");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

fn run(args: &[&str]) -> Result<String, String> {
    match docker_cmd().args(args).output() {
        Ok(o) => {
            if o.status.success() {
                Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
            } else {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                Err(if err.is_empty() {
                    format!("exit {}", o.status.code().unwrap_or(-1))
                } else {
                    err
                })
            }
        }
        Err(e) => Err(e.to_string()),
    }
}

pub fn cli_available() -> bool {
    docker_cmd().arg("--version").output().is_ok()
}

fn info_ok() -> bool {
    docker_cmd()
        .args(["info", "--format", "{{.ServerVersion}}"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn status() -> DockerStatus {
    let cli = cli_available();
    let version = if cli {
        run(&["--version"]).ok()
    } else {
        None
    };
    DockerStatus {
        cli,
        desktop_installed: desktop_exe().is_some(),
        running: if cli { info_ok() } else { false },
        version,
    }
}

pub fn df() -> Result<Vec<DfEntry>, String> {
    let text = run(&["system", "df", "--format", "{{json .}}"])?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<DfEntry>(line) {
            out.push(entry);
        }
    }
    Ok(out)
}

pub fn images() -> Result<Vec<DockerImage>, String> {
    let text = run(&[
        "images",
        "--format",
        "{{.Repository}}:{{.Tag}}|{{.Size}}|{{.ID}}",
    ])?;
    let mut out = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('|').collect();
        if parts.len() >= 3 {
            out.push(DockerImage {
                repo_tag: parts[0].to_string(),
                size: parts[1].to_string(),
                id: parts[2].to_string(),
            });
        }
    }
    Ok(out)
}

pub fn start() -> Result<DockerStatus, String> {
    let exe = desktop_exe().ok_or_else(|| msg!("Docker Desktop이 설치되어 있지 않습니다.", "Docker Desktop is not installed."))?;
    let mut c = Command::new(&exe);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.spawn()
        .map_err(|e| msg!("Docker Desktop 실행 실패: {e}", "Could not start Docker Desktop: {e}"))?;

    let start = Instant::now();
    loop {
        if info_ok() {
            return Ok(status());
        }
        if start.elapsed() > Duration::from_secs(150) {
            return Err(msg!("Docker 데몬 시작 대기 시간 초과 (150초)", "Docker did not start within 150 seconds"));
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

pub fn prune(scope: &str) -> Result<String, String> {
    let mut messages = Vec::new();
    let commands: Vec<&[&str]> = match scope {
        "images" => vec![&["image", "prune", "-a", "-f"]],
        "containers" => vec![&["container", "prune", "-f"]],
        "builder" => vec![&["builder", "prune", "-f"]],
        "system" => vec![
            &["container", "prune", "-f"],
            &["image", "prune", "-f"],
            &["builder", "prune", "-f"],
        ],
        _ => return Err(msg!("알 수 없는 정리 범위: {scope}", "Unknown cleanup scope: {scope}")),
    };
    for args in commands {
        match run(args) {
            Ok(t) => messages.push(if t.is_empty() { msg!("완료", "Done") } else { t }),
            Err(e) => messages.push(msg!("실패: {e}", "Failed: {e}")),
        }
    }
    Ok(messages.join("\n"))
}

#[derive(Debug, Clone, Serialize)]
pub struct ScoutVuln {
    pub cve: String,
    pub severity: String,
    pub package: String,
    pub version: String,
    pub fixed_version: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScoutCounts {
    pub critical: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScoutResult {
    pub image: String,
    pub ok: bool,
    pub summary: String,
    pub counts: ScoutCounts,
    pub total: u32,
    pub vulns: Vec<ScoutVuln>,
    pub raw: String,
}

fn sev_rank(s: &str) -> u8 {
    match s {
        "critical" => 4,
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

pub fn scout(image: &str) -> ScoutResult {
    let fail = |summary: &str, raw: String| ScoutResult {
        image: image.to_string(),
        ok: false,
        summary: summary.to_string(),
        counts: ScoutCounts::default(),
        total: 0,
        vulns: Vec::new(),
        raw: truncate(&raw, 4000),
    };

    // --format json: 취약점별 CVE/심각도/패키지/수정 버전을 구조적으로 받는다
    let text = match run(&["scout", "cves", image, "--format", "json"]) {
        Ok(t) => t,
        Err(e) => return fail(&msg!("스캔 실패", "Scan failed"), e),
    };

    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => {
            // JSON 미지원(구버전 scout) → 텍스트 요약 폴백
            let summary = text
                .lines()
                .rev()
                .find(|l| l.contains("vulnerabilit"))
                .map(|l| l.trim().to_string())
                .unwrap_or_else(|| msg!("검사 완료", "Scan complete"));
            return ScoutResult {
                image: image.to_string(),
                ok: true,
                summary,
                counts: ScoutCounts::default(),
                total: 0,
                vulns: Vec::new(),
                raw: truncate(&text, 4000),
            };
        }
    };

    let mut vulns: Vec<ScoutVuln> = Vec::new();
    if let Some(arr) = v.get("vulnerabilities").and_then(|x| x.as_array()) {
        for item in arr {
            let cve = item
                .get("cve")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            if cve.is_empty() {
                continue;
            }
            let severity = item
                .get("severity")
                .and_then(|x| x.as_str())
                .unwrap_or("unknown")
                .to_lowercase();
            let (package, version) = item
                .get("coordinates")
                .and_then(|x| x.as_array())
                .and_then(|c| c.first())
                .and_then(|c| c.get("dependency"))
                .map(|d| {
                    (
                        d.get("name").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        d.get("version").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    )
                })
                .unwrap_or_default();
            let fixed_version = item
                .get("fixed_version")
                .and_then(|x| x.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let description = item
                .get("description")
                .and_then(|x| x.as_str())
                .map(|s| truncate(s, 200));
            vulns.push(ScoutVuln {
                cve,
                severity,
                package,
                version,
                fixed_version,
                description,
            });
        }
    }

    // 심각도별 카운트: scan_summary 우선, 없으면 목록에서 집계
    let mut counts = ScoutCounts::default();
    let from_summary = v.get("scan_summary").and_then(|s| {
        Some(ScoutCounts {
            critical: s.get("critical_count").and_then(|x| x.as_u64())? as u32,
            high: s.get("high_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            medium: s.get("medium_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            low: s.get("low_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        })
    });
    match from_summary {
        Some(c) => counts = c,
        None => {
            for vul in &vulns {
                match vul.severity.as_str() {
                    "critical" => counts.critical += 1,
                    "high" => counts.high += 1,
                    "medium" => counts.medium += 1,
                    "low" => counts.low += 1,
                    _ => {}
                }
            }
        }
    }

    vulns.sort_by(|a, b| {
        sev_rank(&b.severity)
            .cmp(&sev_rank(&a.severity))
            .then_with(|| a.cve.cmp(&b.cve))
    });

    let total = v
        .get("scan_summary")
        .and_then(|s| s.get("total"))
        .and_then(|x| x.as_u64())
        .unwrap_or(vulns.len() as u64) as u32;

    let no_vulns = vulns.is_empty() && counts.critical + counts.high + counts.medium + counts.low == 0;
    let summary = if no_vulns {
        msg!("취약점 없음", "No vulnerabilities")
    } else {
        msg!(
            "취약점 {}개 — critical {} · high {} · medium {} · low {}",
            "Vulnerabilities: {} — critical {} · high {} · medium {} · low {}",
            total, counts.critical, counts.high, counts.medium, counts.low
        )
    };

    ScoutResult {
        image: image.to_string(),
        ok: true,
        summary,
        counts,
        total,
        vulns,
        raw: String::new(),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        format!("{}...", &s[..max])
    }
}

#[derive(Serialize)]
pub struct WslDistro {
    pub name: String,
    pub state: String,
    pub version: String,
}

pub fn wsl_status() -> Vec<WslDistro> {
    let mut c = Command::new("wsl");
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    let out = match c.args(["-l", "-v"]).output() {
        Ok(o) => o,
        Err(_) => return Vec::new(),
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = decode_utf16_lossy(&out.stdout);
    let mut distros = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i == 0 {
            continue;
        }
        let cleaned = line.replace('\0', "");
        let trimmed = cleaned.trim().trim_start_matches('*').trim();
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() >= 3 {
            distros.push(WslDistro {
                name: parts[0].to_string(),
                state: parts[1].to_string(),
                version: parts[2].to_string(),
            });
        }
    }
    distros
}

fn decode_utf16_lossy(bytes: &[u8]) -> String {
    if bytes.len() % 2 == 0 && bytes.iter().any(|b| *b == 0) {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).to_string()
    }
}
