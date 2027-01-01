//! 개발 프로젝트 안에서 다시 만들 수 있는 폴더(의존성, 빌드 결과)를 찾는다.
//! 이름만으로 판단하지 않고, 그 폴더를 만드는 프로젝트 파일이 옆에 있을 때만 대상으로 삼는다.

use crate::models::{Ghost, GhostKind, RiskLevel};
use crate::scanner::pace;
use crate::scanner::walk::{dir_stats, par_walk_dir};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// 이 기간 넘게 손대지 않은 프로젝트만 미리 선택한다.
const IDLE_DAYS: i64 = 30;
/// 마지막 사용일을 알아보려고 프로젝트마다 읽는 파일 수의 상한.
const MAX_ACTIVITY_FILES: usize = 20_000;

/// 프로그램이 설치된 곳. 여기 있는 node_modules 등은 프로젝트가 아니라 프로그램의 일부다.
/// 점으로 시작하는 폴더(.vscode, .nvm 등)도 같은 이유로 들어가지 않는다.
const SKIP_DIRS: &[&str] = &[
    "appdata", "program files", "program files (x86)", "programdata", "windows", "windows.old",
    "$recycle.bin", "system volume information", "recovery", "library", "applications", "scoop",
    "site-packages", "app.asar.unpacked", "node_modules",
];

#[derive(Debug, Clone, Serialize)]
pub struct ProjectArtifact {
    #[serde(flatten)]
    pub ghost: Ghost,
    pub tool: &'static str,
    pub project: String,
    /// 프로젝트 파일이나 Git 기록이 마지막으로 바뀐 때.
    pub last_used: Option<i64>,
    /// 폴더 안의 파일이 Git에 올라가 있는지. 저장소가 아니거나 확인하지 못하면 None.
    pub tracked: Option<bool>,
    /// 미리 선택해도 되는지.
    pub preselect: bool,
}

#[derive(Debug, Default, Serialize)]
pub struct ProjectReport {
    pub items: Vec<ProjectArtifact>,
    pub cancelled: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Class {
    pub tool: &'static str,
    /// 이름이 흔하거나 되살릴 근거가 부족해 사람이 확인해야 하는 폴더.
    pub review: bool,
}

fn lower_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// 다시 만들 수 있는 폴더인지. 삭제 직전에도 같은 함수로 다시 확인한다.
pub fn classify(dir: &Path) -> Option<Class> {
    let parent = dir.parent()?;
    let has = |names: &[&str]| names.iter().any(|n| parent.join(n).is_file());
    let has_ext = |exts: &[&str]| {
        std::fs::read_dir(parent).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let p = e.path();
                p.extension().is_some_and(|x| exts.iter().any(|w| x.eq_ignore_ascii_case(w)))
                    && p.is_file()
            })
        })
    };
    let node = || has(&["package.json"]);
    let gradle = || {
        has(&["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"])
    };
    let sure = |tool| Some(Class { tool, review: false });
    let review = |tool| Some(Class { tool, review: true });
    match lower_name(dir).as_str() {
        "node_modules" if node() => sure("Node.js"),
        ".next" | ".nuxt" | ".svelte-kit" | ".turbo" | ".parcel-cache" | ".angular" if node() => {
            sure("Node.js")
        }
        "target" if has(&["Cargo.toml"]) => sure("Rust"),
        "target" if has(&["pom.xml"]) => sure("Java"),
        ".venv" | "venv" if dir.join("pyvenv.cfg").is_file() => {
            let listed = has(&[
                "requirements.txt", "pyproject.toml", "Pipfile.lock", "poetry.lock", "uv.lock",
                "environment.yml", "setup.py",
            ]);
            Some(Class { tool: "Python", review: !listed })
        }
        ".tox" if has(&["tox.ini", "pyproject.toml", "setup.cfg"]) => sure("Python"),
        ".gradle" if gradle() => sure("Java"),
        ".terraform" if has(&[".terraform.lock.hcl"]) => sure("Terraform"),
        "pods" if has(&["Podfile.lock"]) => sure("CocoaPods"),
        "obj" if dir.join("project.assets.json").is_file()
            && has_ext(&["csproj", "fsproj", "vbproj"]) => sure(".NET"),
        "build" if gradle() => review("Java"),
        "build" | "dist" if node() => review("Node.js"),
        _ => None,
    }
}

fn unix(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn repo_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// 프로젝트 파일이 마지막으로 바뀐 때와, 상한 안에서 모두 확인했는지.
fn last_used(project: &Path, repo: Option<&Path>, cancel: &AtomicBool) -> (Option<i64>, bool) {
    let mut newest: Option<i64> = None;
    let mut note = |t: std::io::Result<SystemTime>| {
        if let Ok(t) = t {
            newest = newest.max(Some(unix(t)));
        }
    };
    if let Some(repo) = repo {
        for f in ["logs/HEAD", "index"] {
            if let Ok(m) = std::fs::metadata(repo.join(".git").join(f)) {
                note(m.modified());
            }
        }
    }
    let mut left = MAX_ACTIVITY_FILES;
    let mut stack = vec![project.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            if left == 0 || cancel.load(Ordering::Relaxed) {
                return (newest, false);
            }
            left -= 1;
            let Ok(ft) = e.file_type() else { continue };
            let path = e.path();
            if ft.is_dir() {
                let name = lower_name(&path);
                if name != ".git" && name != "node_modules" && classify(&path).is_none() {
                    stack.push(path);
                }
            } else if ft.is_file() {
                note(e.metadata().and_then(|m| m.modified()));
            }
        }
    }
    (newest, true)
}

/// 폴더 안에 Git이 추적하는 파일이 있는지 (읽기 전용).
fn is_tracked(dir: &Path) -> Option<bool> {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir.parent()?)
        .args(["-c", "core.fsmonitor=false", "--literal-pathspecs", "ls-files", "-z", "--"])
        .arg(dir.file_name()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::shell::CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    out.status.success().then_some(!out.stdout.is_empty())
}

pub fn scan<F: Fn(u64, u64, &str) + Sync>(
    roots: &[PathBuf],
    exclusions: &[String],
    cancel: &AtomicBool,
    on_progress: F,
) -> ProjectReport {
    let start = Instant::now();
    let excluded = crate::settings::ExclusionSet::new(exclusions);
    let found: Mutex<Vec<(PathBuf, Class)>> = Mutex::new(Vec::new());
    let (dirs, hits) = (AtomicU64::new(0), AtomicU64::new(0));

    for root in crate::settings::dedupe_roots(roots) {
        par_walk_dir(
            &root,
            cancel,
            |dir, _| {
                let n = dirs.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 500 == 0 {
                    on_progress(n, hits.load(Ordering::Relaxed), &dir.to_string_lossy());
                }
                if excluded.contains(dir) {
                    return false;
                }
                if let Some(class) = classify(dir) {
                    if !crate::safety::is_protected(dir) {
                        hits.fetch_add(1, Ordering::Relaxed);
                        found
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push((dir.to_path_buf(), class));
                    }
                    return false;
                }
                let name = lower_name(dir);
                !name.starts_with('.')
                    && !name.ends_with(".app")
                    && !SKIP_DIRS.contains(&name.as_str())
            },
            |_, _, _| {},
        );
    }

    let found = found.into_inner().unwrap_or_default();
    let mut projects: Vec<PathBuf> =
        found.iter().filter_map(|(p, _)| p.parent().map(Path::to_path_buf)).collect();
    projects.sort();
    projects.dedup();
    let paths = projects.clone();
    let activity: HashMap<PathBuf, (bool, Option<i64>, bool)> = pace::run(&paths, || projects
        .into_par_iter()
        .map(|p| {
            let repo = repo_root(&p);
            let (last, complete) = last_used(&p, repo.as_deref(), cancel);
            (p, (repo.is_some(), last, complete))
        })
        .collect());

    let now = unix(SystemTime::now());
    let measured = AtomicU64::new(0);
    let total = found.len() as u64;
    let mut items: Vec<ProjectArtifact> = pace::run(&paths, || found
        .into_par_iter()
        .filter_map(|(path, class)| {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            on_progress(
                dirs.load(Ordering::Relaxed),
                total,
                &format!("{}/{total} {}", measured.fetch_add(1, Ordering::Relaxed) + 1, path.display()),
            );
            let project = path.parent()?;
            let (in_repo, last_used, complete) = activity.get(project).copied()?;
            let tracked = if in_repo { is_tracked(&path) } else { None };
            let (size, file_count) = dir_stats(&path);
            let idle = last_used.is_some_and(|t| now - t >= IDLE_DAYS * 86_400);
            // Git에 없는 폴더라고 확인된 것만. 저장소가 아니면 설치된 프로그램일 수도 있다.
            let preselect = !class.review && complete && idle && tracked == Some(false);
            let careful = class.review || tracked != Some(false);
            Some(ProjectArtifact {
                ghost: Ghost {
                    id: uuid::Uuid::new_v4().to_string(),
                    kind: GhostKind::ProjectArtifact,
                    name: format!(
                        "{}/{}",
                        project.file_name().unwrap_or_default().to_string_lossy(),
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    path: path.to_string_lossy().to_string(),
                    size,
                    file_count,
                    is_dir: true,
                    risk: if careful { RiskLevel::Caution } else { RiskLevel::Safe },
                    confidence: if careful { 60 } else { 90 },
                    reason: msg!(
                        "프로젝트 파일로 다시 만들 수 있는 폴더입니다.",
                        "This folder can be rebuilt from the project files."
                    ),
                    modified: last_used,
                },
                tool: class.tool,
                project: project.to_string_lossy().to_string(),
                last_used,
                tracked,
                preselect,
            })
        })
        .collect());
    items.sort_by(|a, b| b.ghost.size.cmp(&a.ghost.size).then_with(|| a.ghost.path.cmp(&b.ghost.path)));
    ProjectReport {
        items,
        cancelled: cancel.load(Ordering::Relaxed),
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

/// 검사한 뒤 바뀐 폴더를 지우지 않도록 삭제 직전에 다시 확인한다.
pub fn still_removable(path: &Path, exclusions: &[String]) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
        && classify(path).is_some()
        && !crate::settings::is_excluded(path, exclusions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: PathBuf) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hauntless-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(r: &ProjectReport) -> Vec<&str> {
        let mut v: Vec<_> = r.items.iter().map(|i| i.ghost.name.as_str()).collect();
        v.sort();
        v
    }

    #[test]
    fn only_folders_next_to_their_project_file_are_found() {
        let b = temp("projects");
        for f in [
            "web/package.json", "web/node_modules/a/package.json",
            "web/node_modules/a/node_modules/b/x.js", "web/dist/app.js",
            "rs/Cargo.toml", "rs/target/debug/x",
            "py/requirements.txt", "py/.venv/pyvenv.cfg", "py2/venv/pyvenv.cfg",
            // 아래는 대상이 아니다.
            "photos/target/a.jpg", "docs/build/a.txt", "x/node_modules/a.js", "fake/venv/a.txt",
            ".vscode/extensions/e/package.json", ".vscode/extensions/e/node_modules/a.js",
            "AppData/t/package.json", "AppData/t/node_modules/a.js",
        ] {
            write(b.join(f));
        }
        let r = scan(&[b.clone()], &[], &AtomicBool::new(false), |_, _, _| {});
        assert_eq!(
            names(&r),
            ["py/.venv", "py2/venv", "rs/target", "web/dist", "web/node_modules"]
        );
        // 방금 만든 데다 Git 저장소도 아니므로 미리 선택하지 않는다.
        assert!(r.items.iter().all(|i| !i.preselect && i.tracked.is_none()));
        let nm = r.items.iter().find(|i| i.ghost.name == "web/node_modules").unwrap();
        assert_eq!((nm.ghost.file_count, nm.ghost.size), (2, 2));

        let ex = [b.join("web").to_string_lossy().to_string()];
        let r = scan(&[b.clone()], &ex, &AtomicBool::new(false), |_, _, _| {});
        assert_eq!(names(&r), ["py/.venv", "py2/venv", "rs/target"]);
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn idle_untracked_projects_are_preselected() {
        let b = temp("projects-idle");
        let git = |args: &[&str]| {
            assert!(Command::new("git").arg("-C").arg(&b).args(args).output().unwrap().status.success())
        };
        for f in ["a/package.json", "a/node_modules/x.js", "b/package.json", "b/node_modules/x.js"] {
            write(b.join(f));
        }
        git(&["init", "-q"]);
        git(&["add", "-f", "a/package.json", "b"]);
        let items = || scan(&[b.clone()], &[], &AtomicBool::new(false), |_, _, _| {}).items;
        assert!(items().iter().all(|i| !i.preselect), "recent");

        let old = SystemTime::now() - std::time::Duration::from_secs(60 * 86_400);
        for f in ["a/package.json", "b/package.json", ".git/index"] {
            std::fs::File::options().append(true).open(b.join(f)).unwrap().set_modified(old).unwrap();
        }
        let got = items();
        let by = |n: &str| got.iter().find(|i| i.ghost.name == n).unwrap();
        let (a, t) = (by("a/node_modules"), by("b/node_modules"));
        assert_eq!((a.tracked, a.preselect), (Some(false), true));
        assert_eq!((t.tracked, t.preselect), (Some(true), false));
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn rechecks_before_removing() {
        let b = temp("projects-recheck");
        write(b.join("package.json"));
        write(b.join("node_modules/x.js"));
        let nm = b.join("node_modules");
        assert!(still_removable(&nm, &[]));
        assert!(!still_removable(&nm, &[b.to_string_lossy().to_string()]));
        std::fs::remove_file(b.join("package.json")).unwrap();
        assert!(!still_removable(&nm, &[]));
        std::fs::remove_dir_all(b).unwrap();
    }
}
