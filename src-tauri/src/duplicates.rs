//! 내용이 완전히 같은 파일을 찾는다. 크기, 앞뒤 일부, 전체 내용 순으로 좁혀 읽는 양을 줄인다.

use crate::models::{Ghost, GhostKind, RiskLevel};
use crate::safety::is_protected;
use crate::scanner::{pace, walk::par_walk_dir};
use crate::settings::{is_within, ExclusionSet};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs::{File, Metadata};
use std::hash::Hasher;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, UNIX_EPOCH};

pub const MIN_SIZE: u64 = 1024 * 1024;
/// 화면에 보여 줄 묶음 수. 아낄 수 있는 용량이 큰 순서로 고른다.
const MAX_GROUPS: usize = 300;
const EDGE: u64 = 64 * 1024;
const BUFFER: usize = 1024 * 1024;
/// 이만큼 읽을 때마다 진행 상황을 알린다.
pub const REPORT_EVERY: u64 = 16 * 1024 * 1024;

/// 프로그램이나 시스템이 각자 쓰는 파일이 있는 폴더.
const SKIP_DIRS: &[&str] = &[
    "appdata", "programdata", "windows", "windows.old", "program files", "program files (x86)",
    "$recycle.bin", "system volume information", "node_modules", "bower_components", "site-packages",
    "__pycache__", "steamapps", "windowsapps", "scoop",
];

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub size: u64,
    pub files: Vec<Ghost>,
}

#[derive(Debug, Default, Serialize)]
pub struct DuplicateReport {
    pub groups: Vec<Group>,
    /// 너무 많아 화면에 싣지 않은 묶음 수.
    pub hidden: usize,
    pub unreadable: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Progress {
    /// 크기를 확인한 파일 수.
    pub files: u64,
    pub bytes: u64,
    /// 내용을 읽기 시작하기 전에는 0.
    pub total: u64,
    pub current_path: String,
}

/// 설치된 프로그램의 폴더들. 그 안의 파일은 프로그램이 쓰므로 찾지 않는다.
pub fn program_folders() -> Vec<PathBuf> {
    crate::scanner::inventory::installed_apps()
        .iter()
        .filter_map(crate::uninstall::location)
        .filter(|p| p.components().count() > 2)
        .collect()
}

pub fn scan<F: Fn(Progress) + Sync>(
    roots: &[PathBuf],
    exclusions: &[String],
    programs: &[PathBuf],
    cancel: &AtomicBool,
    on_progress: F,
) -> DuplicateReport {
    let start = Instant::now();
    let roots = crate::settings::dedupe_roots(roots);
    let excluded = ExclusionSet::new(exclusions);
    // 프로그램 폴더를 직접 고른 경우에는 그 폴더를 검사한다.
    let programs = ExclusionSet::new(
        &programs
            .iter()
            .filter(|p| !roots.iter().any(|r| is_within(r, p)))
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>(),
    );
    let found: Mutex<Vec<(u64, PathBuf)>> = Mutex::new(Vec::new());
    let seen = AtomicU64::new(0);
    for root in &roots {
        par_walk_dir(
            root,
            cancel,
            |dir, _| !skip_dir(dir) && !excluded.contains(dir) && !programs.contains(dir),
            |path, _, meta| {
                let n = seen.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 2000 == 0 {
                    let current_path = path.to_string_lossy().to_string();
                    on_progress(Progress { files: n, bytes: 0, total: 0, current_path });
                }
                if meta.len() >= MIN_SIZE && is_local(meta) && !excluded.contains(path) && !is_protected(path) {
                    found.lock().unwrap_or_else(|e| e.into_inner()).push((meta.len(), path.to_path_buf()));
                }
            },
        );
    }

    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for (size, path) in found.into_inner().unwrap_or_default() {
        by_size.entry(size).or_default().push(path);
    }
    let unreadable = AtomicU64::new(0);
    let digest = |list: Vec<(u64, PathBuf)>, whole: bool| {
        let total: u64 = if whole { list.iter().map(|(s, _)| s).sum() } else { 0 };
        let bytes = AtomicU64::new(0);
        let keys: Vec<_> = pace::run(&roots, || {
            list.into_par_iter()
                .filter_map(|(size, path)| {
                    let note = |n: u64| {
                        let done = bytes.fetch_add(n, Ordering::Relaxed) + n;
                        if done / REPORT_EVERY == (done - n) / REPORT_EVERY {
                            return;
                        }
                        on_progress(Progress {
                            files: seen.load(Ordering::Relaxed),
                            bytes: done,
                            total,
                            current_path: path.to_string_lossy().to_string(),
                        });
                    };
                    match fingerprint(&path, size, whole, cancel, note) {
                        Ok(key) => key.map(|k| ((size, k), path)),
                        Err(_) => {
                            unreadable.fetch_add(1, Ordering::Relaxed);
                            None
                        }
                    }
                })
                .collect()
        });
        let mut groups: HashMap<(u64, (u64, u64)), Vec<PathBuf>> = HashMap::new();
        for (k, p) in keys {
            groups.entry(k).or_default().push(p);
        }
        groups.retain(|_, v| v.len() > 1);
        groups
    };

    let same_size: Vec<(u64, PathBuf)> = by_size
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        .flat_map(|(s, v)| unlinked(v).into_iter().map(move |p| (s, p)))
        .collect();
    let similar = digest(same_size, false);
    let similar = similar.into_iter().flat_map(|((s, _), v)| v.into_iter().map(move |p| (s, p))).collect();
    let mut groups: Vec<Group> = digest(similar, true)
        .into_iter()
        .map(|((size, _), mut paths)| {
            paths.sort();
            Group { size, files: paths.iter().map(|p| ghost(p, size)).collect() }
        })
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.size * (g.files.len() as u64 - 1)));
    let hidden = groups.len().saturating_sub(MAX_GROUPS);
    groups.truncate(MAX_GROUPS);
    DuplicateReport {
        groups,
        hidden,
        unreadable: unreadable.into_inner(),
        cancelled: cancel.load(Ordering::Relaxed),
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

fn skip_dir(dir: &Path) -> bool {
    let name = dir.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    name.starts_with('.')
        || SKIP_DIRS.contains(&name.as_str())
        || [".app", ".photoslibrary", ".bundle"].iter().any(|e| name.ends_with(e))
        || (cfg!(target_os = "macos") && ["library", "system", "applications"].contains(&name.as_str()))
        || is_protected(dir)
        || crate::projects::classify(dir).is_some()
}

/// 클라우드에만 있는 파일을 읽으면 내려받게 되므로 건너뛴다.
#[cfg(windows)]
fn is_local(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const OFFLINE: u32 = 0x1000;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    const RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
    meta.file_attributes() & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) == 0
}

#[cfg(unix)]
fn is_local(meta: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // 내려받지 않은 iCloud 파일은 차지하는 블록이 없다.
    !cfg!(target_os = "macos") || meta.blocks() > 0
}

/// 하드 링크는 이름만 여러 개인 한 파일이라 지워도 용량이 늘지 않는다. 하나만 남긴다.
fn unlinked(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    let mut seen = HashSet::new();
    paths.retain(|p| file_id(p).is_some_and(|id| seen.insert(id)));
    paths
}

#[cfg(unix)]
fn file_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::symlink_metadata(path).ok()?;
    Some((m.dev(), m.ino()))
}

#[cfg(windows)]
fn file_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    /// BY_HANDLE_FILE_INFORMATION. FILETIME은 u32 두 개다.
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        attributes: u32,
        times: [u32; 6],
        volume: u32,
        size: [u32; 2],
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(file: *mut std::ffi::c_void, info: *mut Info) -> i32;
    }
    let file = File::open(path).ok()?;
    let mut info = Info::default();
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) };
    (ok != 0).then(|| (info.volume as u64, (info.index_high as u64) << 32 | info.index_low as u64))
}

/// 내용의 지문. `whole`이 아니면 앞뒤 일부만 읽는다. 중간에 멈추거나 크기가 달라졌으면 None.
fn fingerprint(
    path: &Path,
    size: u64,
    whole: bool,
    cancel: &AtomicBool,
    note: impl Fn(u64),
) -> std::io::Result<Option<(u64, u64)>> {
    let mut file = File::open(path)?;
    let (mut a, mut b) = (DefaultHasher::new(), DefaultHasher::new());
    b.write_u8(1);
    let mut add = |data: &[u8]| {
        a.write(data);
        b.write(data);
    };
    if whole {
        let mut buf = vec![0u8; BUFFER];
        let mut read = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            add(&buf[..n]);
            read += n as u64;
            note(n as u64);
        }
        if read != size {
            return Ok(None);
        }
    } else {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut buf = vec![0u8; EDGE as usize];
        file.read_exact(&mut buf)?;
        add(&buf);
        file.seek(SeekFrom::End(-(EDGE as i64)))?;
        file.read_exact(&mut buf)?;
        add(&buf);
    }
    Ok(Some((a.finish(), b.finish())))
}

fn ghost(path: &Path, size: u64) -> Ghost {
    Ghost {
        id: uuid::Uuid::new_v4().to_string(),
        kind: GhostKind::DuplicateFile,
        name: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
        path: path.to_string_lossy().to_string(),
        size,
        file_count: 1,
        is_dir: false,
        risk: RiskLevel::Caution,
        confidence: 100,
        reason: msg!("내용이 같은 파일이 더 있습니다.", "There is another file with the same content."),
        modified: std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64),
    }
}

/// 고른 파일을 옮겨도 되는 것과 안 되는 것으로 나눈다. 고르지 않은 파일 중 지금도 내용이 같은 것이
/// 하나는 있어야 옮길 수 있다. 중간에 멈추면 None.
pub fn split_removable(
    groups: &[Group],
    ids: &HashSet<String>,
    cancel: &AtomicBool,
    note: impl Fn(u64, &str) + Sync,
) -> Option<(Vec<Ghost>, Vec<Ghost>)> {
    let (mut ok, mut kept) = (Vec::new(), Vec::new());
    for g in groups {
        let (chosen, rest): (Vec<&Ghost>, Vec<&Ghost>) = g.files.iter().partition(|f| ids.contains(&f.id));
        for c in chosen {
            let safe = rest.iter().any(|r| {
                let all = [PathBuf::from(&c.path), PathBuf::from(&r.path)];
                pace::run(&all, || same_content(&all[0], &all[1], cancel, |n| note(n, &c.path)))
                    .unwrap_or(false)
            });
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if safe { ok.push(c.clone()) } else { kept.push(c.clone()) }
        }
    }
    Some((ok, kept))
}

/// 서로 다른 두 파일의 내용이 모두 같은지 끝까지 견줘 본다.
fn same_content(a: &Path, b: &Path, cancel: &AtomicBool, note: impl Fn(u64)) -> std::io::Result<bool> {
    let plain = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file() && is_local(&m));
    if !plain(a) || !plain(b) || file_id(a).is_none() || file_id(a) == file_id(b) {
        return Ok(false);
    }
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (Vec::with_capacity(BUFFER), Vec::with_capacity(BUFFER));
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        x.clear();
        y.clear();
        (&mut fa).take(BUFFER as u64).read_to_end(&mut x)?;
        (&mut fb).take(BUFFER as u64).read_to_end(&mut y)?;
        if x != y {
            return Ok(false);
        }
        if x.is_empty() {
            return Ok(true);
        }
        note(x.len() as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: usize = 1024 * 1024;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let d = std::env::temp_dir().join(format!("hauntless-dup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        /// `mark` 위치의 바이트만 다른 파일.
        fn file(&self, name: &str, size: usize, mark: usize) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let mut data = vec![7u8; size];
            data[mark] = 9;
            std::fs::write(&p, data).unwrap();
            p
        }
        fn scan(&self, ex: &[String], programs: &[PathBuf]) -> Vec<Vec<String>> {
            self.report(ex, programs).groups.iter().map(|g| self.names(g)).collect()
        }
        fn report(&self, ex: &[String], programs: &[PathBuf]) -> DuplicateReport {
            scan(&[self.0.clone()], ex, programs, &AtomicBool::new(false), |_| {})
        }
        fn names(&self, g: &Group) -> Vec<String> {
            g.files
                .iter()
                .map(|f| Path::new(&f.path).strip_prefix(&self.0).unwrap().to_string_lossy().replace('\\', "/"))
                .collect()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn groups_only_identical_files() {
        let d = Dir::new();
        d.file("a.bin", 2 * MB, 0);
        d.file("sub/b.bin", 2 * MB, 0);
        // 크기와 앞뒤가 같고 가운데만 다르다.
        d.file("mid.bin", 2 * MB, MB);
        d.file("big1.bin", 3 * MB, 5);
        d.file("big2.bin", 3 * MB, 5);
        d.file("big3.bin", 3 * MB, 5);
        d.file("small1", 1000, 0);
        d.file("small2", 1000, 0);
        std::fs::hard_link(d.0.join("a.bin"), d.0.join("a-link.bin")).unwrap();
        let groups = d.scan(&[], &[]);
        assert_eq!(groups[0], ["big1.bin", "big2.bin", "big3.bin"]);
        assert_eq!(groups[1], ["a-link.bin", "sub/b.bin"]);
        assert_eq!(groups.len(), 2);
    }

    #[test]
    fn skips_program_and_build_folders() {
        let d = Dir::new();
        for p in ["keep/a", "AppData/a", ".git/a", "web/node_modules/a", "game/a", "ex/a", "rs/target/a"] {
            d.file(p, MB, 0);
        }
        std::fs::write(d.0.join("rs/Cargo.toml"), "").unwrap();
        let ex = [d.0.join("ex").to_string_lossy().to_string()];
        assert!(d.scan(&ex, &[d.0.join("game")]).is_empty());
        assert_eq!(d.scan(&[], &[]), [["ex/a", "game/a", "keep/a"]]);
    }

    #[test]
    fn one_identical_copy_must_remain() {
        let d = Dir::new();
        for p in ["a", "b", "c"] {
            d.file(p, 2 * MB, 0);
        }
        let groups = d.report(&[], &[]).groups;
        let id = |i: usize| groups[0].files[i].id.clone();
        let split = |ids: &[usize]| {
            let ids = ids.iter().map(|i| id(*i)).collect();
            let (ok, kept) =
                split_removable(&groups, &ids, &AtomicBool::new(false), |_, _| {}).unwrap();
            (ok.len(), kept.len())
        };
        assert_eq!(split(&[0, 1]), (2, 0));
        assert_eq!(split(&[0, 1, 2]), (0, 3));
        // 검사한 뒤 남길 파일이 바뀌거나 사라지면 옮기지 않는다.
        d.file("c", 2 * MB, MB);
        assert_eq!(split(&[0, 1]), (0, 2));
        assert_eq!(split(&[0]), (1, 0));
        std::fs::remove_file(d.0.join("b")).unwrap();
        std::fs::hard_link(d.0.join("a"), d.0.join("b")).unwrap();
        assert_eq!(split(&[0]), (0, 1));
        assert!(split_removable(&groups, &[id(0)].into(), &AtomicBool::new(true), |_, _| {}).is_none());
    }

    #[test]
    fn stops_when_cancelled() {
        let d = Dir::new();
        d.file("a", MB, 0);
        d.file("b", MB, 0);
        let r = scan(&[d.0.clone()], &[], &[], &AtomicBool::new(true), |_| {});
        assert!(r.cancelled && r.groups.is_empty());
    }
}
