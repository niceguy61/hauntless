use regex::Regex;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::scanner::walk::par_walk_dir;

#[derive(Debug, Clone, Serialize, PartialEq, Eq, Hash)]
pub struct Dependency {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
    pub manifest: String,
}

#[derive(Debug, Default, Serialize)]
pub struct DepScan {
    pub manifests: Vec<String>,
    pub deps: Vec<Dependency>,
}

/// 매니페스트가 절대 없는 패키지 스토어·도구 캐시·시스템 폴더.
/// 이름이 정확히 일치하면(대소문자 무시) 그 하위는 아예 내려가지 않는다.
const SKIP_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    "target",
    "dist",
    "build",
    "out",
    ".venv",
    "venv",
    "site-packages",
    "__pycache__",
    ".next",
    ".nuxt",
    ".cache",
    ".turbo",
    ".pnpm-store",
    ".pnpm",
    "hf-cache",
    "uv-cache",
    ".pytest_cache",
    ".terraform",
    "vendor",
    "coverage",
    ".idea",
    ".gradle",
    "appdata",
    "windows",
    "recovery",
    "program files",
    "program files (x86)",
    "$recycle.bin",
    "system volume information",
];

fn is_skip_dir(name: &str) -> bool {
    let n = name.to_lowercase();
    SKIP_DIRS.iter().any(|s| *s == n)
}

/// `on_progress(확인한 폴더 수, 찾은 의존성 파일 수, 현재 경로)`
pub fn discover_and_parse<F: Fn(u64, u64, &str) + Sync>(
    roots: &[PathBuf],
    exclusions: &[String],
    max_depth: usize,
    cancel: &AtomicBool,
    on_progress: F,
) -> DepScan {
    let (dirs, found) = (AtomicU64::new(0), AtomicU64::new(0));
    let out: Mutex<DepScan> = Mutex::new(DepScan::default());
    let excluded = crate::settings::ExclusionSet::new(exclusions);

    for root in crate::settings::dedupe_roots(roots) {
        par_walk_dir(
            &root,
            cancel,
            |dir, depth| {
                let n = dirs.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 200 == 0 {
                    on_progress(n, found.load(Ordering::Relaxed), &dir.to_string_lossy());
                }
                // dir 안의 파일/하위 폴더는 depth+1에 위치. WalkDir max_depth와
                // 동등하게: depth >= max_depth인 폴더는 더 볼 것이 없으므로 건너뜀.
                if depth >= max_depth {
                    return false;
                }
                let name = dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                if is_skip_dir(&name) {
                    return false;
                }
                !excluded.contains(dir)
            },
            |file, depth, _meta| {
                if depth > max_depth {
                    return;
                }
                let fname = file
                    .file_name()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if !MANIFESTS.contains(&fname.as_str()) || excluded.contains(file) {
                    return;
                }
                let deps = parse_file(file, &fname);
                if !deps.is_empty() {
                    found.fetch_add(1, Ordering::Relaxed);
                    let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                    o.manifests.push(file.to_string_lossy().to_string());
                    o.deps.extend(deps);
                }
            },
        );
    }

    let mut out = out.into_inner().unwrap_or_default();
    let mut seen = HashSet::new();
    out.deps.retain(|d| seen.insert(d.clone()));
    out.manifests.sort();
    out.manifests.dedup();
    out
}

const MANIFESTS: &[&str] = &[
    "package-lock.json",
    "yarn.lock",
    "requirements.txt",
    "poetry.lock",
    "cargo.lock",
    "go.mod",
    "pom.xml",
    "packages.config",
];

fn parse_file(path: &Path, fname: &str) -> Vec<Dependency> {
    match fname {
        "package-lock.json" => parse_package_lock(path),
        "yarn.lock" => parse_yarn_lock(path),
        "requirements.txt" => parse_requirements(path),
        "poetry.lock" => parse_toml_lock(path, "PyPI"),
        "cargo.lock" => parse_toml_lock(path, "crates.io"),
        "go.mod" => parse_go_mod(path),
        "pom.xml" => parse_pom(path),
        "packages.config" => parse_packages_config(path),
        _ => Vec::new(),
    }
}

fn version_gt(a: &str, b: &str) -> bool {
    let tok = |v: &str| -> Vec<String> {
        v.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_lowercase())
            .collect()
    };
    let ta = tok(a);
    let tb = tok(b);
    for i in 0..ta.len().max(tb.len()) {
        let (x, y) = (ta.get(i), tb.get(i));
        let ord = match (x, y) {
            (Some(x), Some(y)) => match (x.parse::<u64>(), y.parse::<u64>()) {
                (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                (Ok(_), Err(_)) => std::cmp::Ordering::Greater,
                (Err(_), Ok(_)) => std::cmp::Ordering::Less,
                (Err(_), Err(_)) => x.cmp(y),
            },
            (Some(_), None) => std::cmp::Ordering::Greater,
            (None, Some(_)) => std::cmp::Ordering::Less,
            (None, None) => std::cmp::Ordering::Equal,
        };
        if ord != std::cmp::Ordering::Equal {
            return ord == std::cmp::Ordering::Greater;
        }
    }
    false
}

pub fn versions_from(path: &Path) -> std::collections::HashMap<String, String> {
    let fname = path
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for d in parse_file(path, &fname) {
        match map.get(&d.name) {
            Some(cur) if !version_gt(&d.version, cur) => {}
            _ => {
                map.insert(d.name, d.version);
            }
        }
    }
    map
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn parse_package_lock(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let v: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let mut deps = Vec::new();

    if let Some(pkgs) = v.get("packages").and_then(|p| p.as_object()) {
        for (k, info) in pkgs {
            if k.is_empty() {
                continue;
            }
            let name = match k.rfind("node_modules/") {
                Some(i) => k[i + "node_modules/".len()..].to_string(),
                None => k.clone(),
            };
            if let Some(ver) = info.get("version").and_then(|x| x.as_str()) {
                deps.push(Dependency {
                    ecosystem: "npm".into(),
                    name,
                    version: ver.into(),
                    manifest: manifest.clone(),
                });
            }
        }
    } else if let Some(d) = v.get("dependencies").and_then(|d| d.as_object()) {
        for (name, info) in d {
            if let Some(ver) = info.get("version").and_then(|x| x.as_str()) {
                deps.push(Dependency {
                    ecosystem: "npm".into(),
                    name: name.clone(),
                    version: ver.into(),
                    manifest: manifest.clone(),
                });
            }
        }
    }
    deps
}

fn parse_yarn_lock(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let mut deps = Vec::new();
    let mut current: Option<String> = None;

    for line in text.lines() {
        if !line.starts_with(' ') && !line.starts_with('\t') && line.trim_end().ends_with(':') {
            let header = line.trim_end().trim_end_matches(':');
            let first = header.split(',').next().unwrap_or(header).trim();
            let name = match first.rfind('@') {
                Some(i) if i > 0 => first[..i].to_string(),
                _ => first.to_string(),
            };
            current = Some(name.trim_matches('"').to_string());
        } else if let Some(ref name) = current {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("version ") {
                let ver = rest.trim().trim_matches('"').to_string();
                if !ver.is_empty() {
                    deps.push(Dependency {
                        ecosystem: "npm".into(),
                        name: name.clone(),
                        version: ver,
                        manifest: manifest.clone(),
                    });
                }
                current = None;
            }
        }
    }
    deps
}

fn parse_requirements(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let re = Regex::new(r"^([A-Za-z0-9_.\-]+)\s*==\s*([0-9][A-Za-z0-9_.\-+]*)").unwrap();
    let mut deps = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('-') {
            continue;
        }
        if let Some(c) = re.captures(line) {
            deps.push(Dependency {
                ecosystem: "PyPI".into(),
                name: c[1].to_string(),
                version: c[2].to_string(),
                manifest: manifest.clone(),
            });
        }
    }
    deps
}

fn parse_toml_lock(path: &Path, ecosystem: &str) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let mut deps = Vec::new();
    let mut name: Option<String> = None;

    for line in text.lines() {
        let t = line.trim();
        if t == "[[package]]" {
            name = None;
            continue;
        }
        if let Some(v) = t.strip_prefix("name = ") {
            name = Some(v.trim().trim_matches('"').to_string());
        } else if let Some(v) = t.strip_prefix("version = ") {
            if let Some(n) = name.take() {
                let ver = v.trim().trim_matches('"').to_string();
                if !ver.is_empty() {
                    deps.push(Dependency {
                        ecosystem: ecosystem.into(),
                        name: n,
                        version: ver,
                        manifest: manifest.clone(),
                    });
                }
            }
        }
    }
    deps
}

fn parse_go_mod(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let mut deps = Vec::new();
    let mut in_block = false;

    let push = |line: &str, deps: &mut Vec<Dependency>| {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 {
            let ver = parts[1].trim_start_matches('v');
            if !ver.is_empty() {
                deps.push(Dependency {
                    ecosystem: "Go".into(),
                    name: parts[0].to_string(),
                    version: ver.to_string(),
                    manifest: manifest.clone(),
                });
            }
        }
    };

    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("require (") {
            in_block = true;
            continue;
        }
        if in_block && t == ")" {
            in_block = false;
            continue;
        }
        if in_block {
            push(t, &mut deps);
        } else if let Some(rest) = t.strip_prefix("require ") {
            push(rest, &mut deps);
        }
    }
    deps
}

fn parse_pom(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let block_re = Regex::new(r"(?s)<dependency>(.*?)</dependency>").unwrap();
    let g_re = Regex::new(r"<groupId>\s*([^<\s]+)\s*</groupId>").unwrap();
    let a_re = Regex::new(r"<artifactId>\s*([^<\s]+)\s*</artifactId>").unwrap();
    let v_re = Regex::new(r"<version>\s*([^<\s]+)\s*</version>").unwrap();
    let mut deps = Vec::new();

    for cap in block_re.captures_iter(&text) {
        let block = &cap[1];
        let g = g_re.captures(block).map(|c| c[1].to_string());
        let a = a_re.captures(block).map(|c| c[1].to_string());
        let v = v_re.captures(block).map(|c| c[1].to_string());
        if let (Some(g), Some(a), Some(v)) = (g, a, v) {
            if v.contains('$') {
                continue;
            }
            deps.push(Dependency {
                ecosystem: "Maven".into(),
                name: format!("{g}:{a}"),
                version: v,
                manifest: manifest.clone(),
            });
        }
    }
    deps
}

fn parse_packages_config(path: &Path) -> Vec<Dependency> {
    let text = match read(path) {
        Some(t) => t,
        None => return Vec::new(),
    };
    let manifest = path.to_string_lossy().to_string();
    let pkg_re = Regex::new(r#"<package\b([^>]*)>"#).unwrap();
    let id_re = Regex::new(r#"id\s*=\s*"([^"]+)""#).unwrap();
    let ver_re = Regex::new(r#"version\s*=\s*"([^"]+)""#).unwrap();
    let mut deps = Vec::new();

    for cap in pkg_re.captures_iter(&text) {
        let attrs = &cap[1];
        let id = id_re.captures(attrs).map(|c| c[1].to_string());
        let ver = ver_re.captures(attrs).map(|c| c[1].to_string());
        if let (Some(id), Some(ver)) = (id, ver) {
            deps.push(Dependency {
                ecosystem: "NuGet".into(),
                name: id,
                version: ver,
                manifest: manifest.clone(),
            });
        }
    }
    deps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skip_dirs_ignore_case_and_match_whole_name() {
        assert!(is_skip_dir(".pnpm-store"));
        assert!(is_skip_dir(".PNPM-Store"));
        assert!(is_skip_dir(".pnpm"));
        assert!(is_skip_dir("hf-cache"));
        assert!(is_skip_dir("uv-cache"));
        assert!(is_skip_dir(".pytest_cache"));
        assert!(is_skip_dir("recovery"));
        assert!(!is_skip_dir("src"));
    }

    #[test]
    fn pnpm_store_is_not_scanned() {
        let base = std::env::temp_dir().join(format!("hauntless-deps-{}", uuid::Uuid::new_v4()));
        let lock = r#"{"packages":{"node_modules/foo":{"version":"1.0.0"}}}"#;
        let proj = base.join("proj");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(proj.join("package-lock.json"), lock).unwrap();
        let store = base.join(".pnpm-store").join("v11").join("files").join("ab");
        std::fs::create_dir_all(&store).unwrap();
        std::fs::write(store.join("package-lock.json"), lock).unwrap();

        let scan = discover_and_parse(&[base.clone()], &[], 6, &AtomicBool::new(false), |_, _, _| {});
        let stopped = discover_and_parse(&[base.clone()], &[], 6, &AtomicBool::new(true), |_, _, _| {});
        assert!(stopped.manifests.is_empty(), "cancelled scan must not read anything");
        assert_eq!(scan.manifests.len(), 1, "{:?}", scan.manifests);
        assert!(
            scan.manifests[0].replace('\\', "/").contains("proj/package-lock.json"),
            "{:?}",
            scan.manifests
        );

        std::fs::remove_dir_all(base).unwrap();
    }
}
