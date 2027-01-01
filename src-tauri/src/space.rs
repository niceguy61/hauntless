//! 폴더별 용량 지도. 선택한 폴더를 모두 훑어 크기를 더하고, 지난 결과와 비교한다.
//! 읽기만 하며 아무것도 지우지 않는다.

use rayon::prelude::*;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

/// 폴더마다 이름을 기억하는 큰 파일의 수. 나머지는 합계로만 보여 준다.
const FILES_PER_DIR: usize = 30;
const MIN_FILE: u64 = 1024 * 1024;
/// 이보다 작은 폴더는 기록하지 않는다. 비교할 때는 0으로 본다.
const MIN_SAVED: u64 = 1024 * 1024;
/// 이보다 작은 변화는 목록에 넣지 않는다.
const MIN_CHANGE: u64 = 10 * 1024 * 1024;
const KEEP_SNAPSHOTS: i64 = 5;
const MAX_CHILDREN: usize = 200;
const MAX_CHANGES: usize = 100;

#[derive(Debug, Default, Clone)]
pub struct Node {
    name: String,
    size: u64,
    files: u64,
    dirs: Vec<Node>,
    /// 이 폴더 바로 아래의 큰 파일 (이름, 크기).
    big: Vec<(String, u64)>,
}

/// 마지막 검사 결과와 비교 대상. 화면이 폴더를 열 때마다 여기서 잘라 보낸다.
#[derive(Default)]
pub struct SpaceMap {
    root: Node,
    key: String,
    base: HashMap<String, u64>,
    base_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SpaceReport {
    pub size: u64,
    pub files: u64,
    /// 권한 등으로 열지 못한 폴더 수.
    pub unreadable: u64,
    pub cancelled: bool,
    pub duration_ms: u64,
    /// 비교할 수 있는 지난 검사 시각 (최신순).
    pub snapshots: Vec<i64>,
    pub compared_to: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SpaceItem {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
    /// 지난 검사보다 늘거나 준 크기. 비교 대상이 없거나 파일이면 None.
    pub delta: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SpaceView {
    pub path: String,
    pub size: u64,
    pub files: u64,
    pub delta: Option<i64>,
    pub items: Vec<SpaceItem>,
    /// `items`에 없는 작은 파일과 폴더의 합계.
    pub rest: u64,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SpaceChange {
    pub path: String,
    pub delta: i64,
    /// 지난 검사에는 있었지만 지금은 없는 폴더.
    pub gone: bool,
}

struct Walk<'a, F: Fn(u64, u64, &str) + Sync> {
    cancel: &'a AtomicBool,
    excluded: crate::settings::ExclusionSet,
    files: AtomicU64,
    bytes: AtomicU64,
    unreadable: AtomicU64,
    on_progress: F,
}

impl<F: Fn(u64, u64, &str) + Sync> Walk<'_, F> {
    fn dir(&self, path: &Path, name: String) -> Node {
        let mut node = Node { name, ..Default::default() };
        if self.cancel.load(Ordering::Relaxed) {
            return node;
        }
        let Ok(rd) = std::fs::read_dir(path) else {
            self.unreadable.fetch_add(1, Ordering::Relaxed);
            return node;
        };
        let mut subdirs: Vec<(PathBuf, String)> = Vec::new();
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let name = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                let p = e.path();
                if !self.excluded.contains(&p) {
                    subdirs.push((p, name));
                }
            } else if ft.is_file() {
                let Ok(size) = e.metadata().map(|m| m.len()) else { continue };
                node.size += size;
                node.files += 1;
                let bytes = self.bytes.fetch_add(size, Ordering::Relaxed) + size;
                let n = self.files.fetch_add(1, Ordering::Relaxed) + 1;
                if n % 5000 == 0 {
                    (self.on_progress)(n, bytes, &path.to_string_lossy());
                }
                if size >= MIN_FILE {
                    node.big.push((name, size));
                }
            }
        }
        node.big.sort_by(|a, b| b.1.cmp(&a.1));
        node.big.truncate(FILES_PER_DIR);
        node.dirs = subdirs.into_par_iter().map(|(p, n)| self.dir(&p, n)).collect();
        node.dirs.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        node.size += node.dirs.iter().map(|d| d.size).sum::<u64>();
        node.files += node.dirs.iter().map(|d| d.files).sum::<u64>();
        node
    }
}

/// 폴더 이름을 이어 붙인다. 최상위(빈 문자열) 아래에는 선택한 폴더의 전체 경로가 온다.
fn join(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_string()
    } else {
        Path::new(parent).join(name).to_string_lossy().to_string()
    }
}

/// 지난 검사와 비교할 때 쓰는 키. 범위나 예외 폴더가 다르면 비교하지 않는다.
fn scope_key(roots: &[PathBuf], exclusions: &[String]) -> String {
    let sorted = |mut v: Vec<String>| {
        v.sort();
        v.dedup();
        v.join("|")
    };
    let roots = roots.iter().map(|r| crate::settings::normalize(&r.to_string_lossy())).collect();
    let ex = exclusions.iter().map(|e| crate::settings::normalize(e)).collect();
    format!("{}\n{}", sorted(roots), sorted(ex))
}

pub fn scan<F: Fn(u64, u64, &str) + Sync>(
    roots: &[PathBuf],
    exclusions: &[String],
    cancel: &AtomicBool,
    db: &Path,
    on_progress: F,
) -> (SpaceMap, SpaceReport) {
    let start = Instant::now();
    let walk = Walk {
        cancel,
        excluded: crate::settings::ExclusionSet::new(exclusions),
        files: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        unreadable: AtomicU64::new(0),
        on_progress,
    };
    let roots = crate::settings::dedupe_roots(roots);
    let mut root = Node::default();
    for r in &roots {
        let n = crate::scanner::pace::run(std::slice::from_ref(r), || {
            walk.dir(r, r.to_string_lossy().to_string())
        });
        root.size += n.size;
        root.files += n.files;
        root.dirs.push(n);
    }
    root.dirs.sort_by(|a, b| b.size.cmp(&a.size));

    let cancelled = cancel.load(Ordering::Relaxed);
    let mut map = SpaceMap { root, key: scope_key(&roots, exclusions), ..Default::default() };
    let snapshots = snapshots(db, &map.key);
    // 중간에 멈춘 결과는 비교하면 모두 줄어든 것처럼 보이므로 비교도 기록도 하지 않는다.
    if !cancelled {
        if let Some(at) = snapshots.first() {
            map.compare(db, *at);
        }
        let _ = save(db, &map);
    }
    let report = SpaceReport {
        size: map.root.size,
        files: map.root.files,
        unreadable: walk.unreadable.into_inner(),
        cancelled,
        duration_ms: start.elapsed().as_millis() as u64,
        snapshots: if cancelled { Vec::new() } else { snapshots },
        compared_to: map.base_at,
    };
    (map, report)
}

impl SpaceMap {
    /// 비교 대상을 `at`에 저장한 결과로 바꾼다.
    pub fn compare(&mut self, db: &Path, at: i64) {
        if let Some(base) = load(db, &self.key, at) {
            self.base = base;
            self.base_at = Some(at);
        }
    }

    fn find(&self, path: &str) -> Option<&Node> {
        if path.is_empty() {
            return Some(&self.root);
        }
        let mut node = &self.root;
        let mut here = String::new();
        while here != path {
            node = node.dirs.iter().find(|d| {
                let p = join(&here, &d.name);
                p == path || Path::new(path).starts_with(&p)
            })?;
            here = join(&here, &node.name);
        }
        Some(node)
    }

    fn delta(&self, path: &str, size: u64) -> Option<i64> {
        self.base_at?;
        let before = self.base.get(path).copied().unwrap_or(0);
        // 기록하지 않는 작은 폴더가 새로 생긴 것처럼 보이지 않게 한다.
        if before == 0 && size < MIN_SAVED {
            return Some(0);
        }
        Some(size as i64 - before as i64)
    }

    pub fn view(&self, path: &str) -> Option<SpaceView> {
        let node = self.find(path)?;
        let mut items: Vec<SpaceItem> = node
            .dirs
            .iter()
            .filter(|d| d.size > 0)
            .map(|d| {
                let p = join(path, &d.name);
                SpaceItem {
                    delta: self.delta(&p, d.size),
                    name: d.name.clone(),
                    path: p,
                    size: d.size,
                    files: d.files,
                    is_dir: true,
                }
            })
            .chain(node.big.iter().map(|(name, size)| SpaceItem {
                name: name.clone(),
                path: join(path, name),
                size: *size,
                files: 1,
                is_dir: false,
                delta: None,
            }))
            .collect();
        items.sort_by(|a, b| b.size.cmp(&a.size));
        items.truncate(MAX_CHILDREN);
        let shown: u64 = items.iter().map(|i| i.size).sum();
        Some(SpaceView {
            path: path.to_string(),
            size: node.size,
            files: node.files,
            delta: self.delta(path, node.size),
            rest: node.size - shown,
            items,
        })
    }

    /// 크게 바뀐 폴더. 상위 폴더와 하위 폴더에 같은 변화를 겹쳐 적지 않는다.
    pub fn changes(&self) -> Vec<SpaceChange> {
        let mut out = Vec::new();
        if self.base_at.is_none() {
            return out;
        }
        // 지난 기록을 상위 폴더별로 묶어 사라진 하위 폴더를 찾는다.
        let mut before: HashMap<&str, Vec<&str>> = HashMap::new();
        for p in self.base.keys().filter(|p| !p.is_empty()) {
            let parent = Path::new(p)
                .parent()
                .and_then(Path::to_str)
                .filter(|d| self.base.contains_key(*d))
                .unwrap_or("");
            before.entry(parent).or_default().push(p);
        }
        self.collect(&self.root, "", &before, &mut out);
        out.sort_by(|a, b| {
            b.delta.unsigned_abs().cmp(&a.delta.unsigned_abs()).then_with(|| a.path.cmp(&b.path))
        });
        out.truncate(MAX_CHANGES);
        out
    }

    /// 하위 폴더에서 적은 변화의 합을 돌려준다. 늘어난 곳과 준 곳이 서로 상쇄돼도 놓치지 않도록
    /// 이 폴더의 합계가 그대로여도 안까지 들어가 본다.
    fn collect(
        &self,
        node: &Node,
        path: &str,
        before: &HashMap<&str, Vec<&str>>,
        out: &mut Vec<SpaceChange>,
    ) -> i64 {
        let mut listed = 0;
        let mut here = std::collections::HashSet::new();
        for d in &node.dirs {
            let p = join(path, &d.name);
            if d.size.max(self.base.get(&p).copied().unwrap_or(0)) >= MIN_CHANGE {
                listed += self.collect(d, &p, before, out);
            }
            here.insert(p);
        }
        for gone in before.get(path).into_iter().flatten().filter(|p| !here.contains(**p)) {
            let size = self.base[*gone];
            if size >= MIN_CHANGE {
                listed -= size as i64;
                out.push(SpaceChange { path: gone.to_string(), delta: -(size as i64), gone: true });
            }
        }
        let own = self.delta(path, node.size).unwrap_or(0) - listed;
        if own.unsigned_abs() >= MIN_CHANGE && !path.is_empty() {
            out.push(SpaceChange { path: path.to_string(), delta: own, gone: false });
            listed += own;
        }
        listed
    }
}

pub fn db_path() -> PathBuf {
    let dir = crate::settings::settings_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("space.db")
}

fn open(db: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(db)?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS snapshots (
            scope TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            sizes TEXT NOT NULL,
            PRIMARY KEY (scope, created_at)
        );",
    )?;
    Ok(c)
}

fn snapshots(db: &Path, key: &str) -> Vec<i64> {
    let read = || -> rusqlite::Result<Vec<i64>> {
        open(db)?
            .prepare("SELECT created_at FROM snapshots WHERE scope = ?1 ORDER BY created_at DESC")?
            .query_map(params![key], |r| r.get(0))?
            .collect()
    };
    read().unwrap_or_default()
}

fn load(db: &Path, key: &str, at: i64) -> Option<HashMap<String, u64>> {
    let text: String = open(db)
        .ok()?
        .query_row(
            "SELECT sizes FROM snapshots WHERE scope = ?1 AND created_at = ?2",
            params![key, at],
            |r| r.get(0),
        )
        .ok()?;
    serde_json::from_str(&text).ok()
}

fn save(db: &Path, map: &SpaceMap) -> Option<i64> {
    fn add(node: &Node, path: &str, out: &mut HashMap<String, u64>) {
        out.insert(path.to_string(), node.size);
        for d in node.dirs.iter().filter(|d| d.size >= MIN_SAVED) {
            add(d, &join(path, &d.name), out);
        }
    }
    let mut sizes = HashMap::new();
    add(&map.root, "", &mut sizes);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let c = open(db).ok()?;
    c.execute(
        "INSERT OR REPLACE INTO snapshots (scope, created_at, sizes) VALUES (?1, ?2, ?3)",
        params![map.key, now, serde_json::to_string(&sizes).ok()?],
    )
    .ok()?;
    let _ = c.execute(
        "DELETE FROM snapshots WHERE scope = ?1 AND created_at NOT IN
            (SELECT created_at FROM snapshots WHERE scope = ?1 ORDER BY created_at DESC LIMIT ?2)",
        params![map.key, KEEP_SNAPSHOTS],
    );
    Some(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    fn file(p: PathBuf, size: u64) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::File::create(p).unwrap().set_len(size).unwrap();
    }

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("hauntless-space-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn run(root: &Path, db: &Path, ex: &[String], cancel: bool) -> (SpaceMap, SpaceReport) {
        scan(&[root.to_path_buf()], ex, &AtomicBool::new(cancel), db, |_, _, _| {})
    }

    #[test]
    fn sizes_add_up_and_folders_open() {
        let b = temp();
        let (root, db) = (b.join("root"), b.join("s.db"));
        file(root.join("a/deep/x.bin"), 3 * MB);
        file(root.join("a/y.bin"), MB);
        file(root.join("small.txt"), 10);
        file(root.join("skip/z.bin"), 9 * MB);
        let ex = [root.join("skip").to_string_lossy().to_string()];
        let (map, rep) = run(&root, &db, &ex, false);
        assert_eq!((rep.size, rep.files, rep.compared_to), (4 * MB + 10, 3, None));

        let top = map.view("").unwrap();
        assert_eq!(top.items.len(), 1);
        let v = map.view(&top.items[0].path).unwrap();
        assert_eq!((v.size, v.rest, v.delta), (4 * MB + 10, 10, None));
        let a = map.view(&root.join("a").to_string_lossy()).unwrap();
        let got: Vec<_> = a.items.iter().map(|i| (i.name.as_str(), i.size, i.is_dir)).collect();
        assert_eq!(got, [("deep", 3 * MB, true), ("y.bin", MB, false)]);
        assert!(map.view(&root.join("nope").to_string_lossy()).is_none());
        assert!(map.changes().is_empty());
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn changes_are_listed_once_where_they_happened() {
        let b = temp();
        let (root, db) = (b.join("root"), b.join("s.db"));
        file(root.join("grow/in/x.bin"), 20 * MB);
        file(root.join("gone/y.bin"), 50 * MB);
        file(root.join("same/z.bin"), 30 * MB);
        run(&root, &db, &[], false);

        file(root.join("grow/in/x2.bin"), 40 * MB);
        file(root.join("new/w.bin"), 15 * MB);
        std::fs::remove_dir_all(root.join("gone")).unwrap();
        let (map, rep) = run(&root, &db, &[], false);
        assert!(rep.compared_to.is_some());
        // 앱이 만드는 경로처럼 운영체제의 구분자로 맞춘다.
        let p = |s: &str| {
            root.join(s).components().collect::<PathBuf>().to_string_lossy().to_string()
        };
        let want = |s: &str, d: i64, gone| SpaceChange { path: p(s), delta: d * MB as i64, gone };
        assert_eq!(
            map.changes(),
            [want("gone", -50, true), want("grow/in", 40, false), want("new", 15, false)]
        );
        assert_eq!(map.view(&p("same")).unwrap().delta, Some(0));
        assert_eq!(map.view(&p("grow")).unwrap().delta, Some(40 * MB as i64));
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn stopped_scans_are_not_saved_or_compared() {
        let b = temp();
        let (root, db) = (b.join("root"), b.join("s.db"));
        file(root.join("x.bin"), 20 * MB);
        let (_, rep) = run(&root, &db, &[], true);
        assert!(rep.cancelled && rep.snapshots.is_empty());
        let (_, rep) = run(&root, &db, &[], false);
        assert!(rep.snapshots.is_empty());
        // 예외 폴더가 바뀌면 지난 결과와 비교하지 않는다.
        let (_, rep) = run(&root, &db, &["/other".into()], false);
        assert_eq!(rep.compared_to, None);
        std::fs::remove_dir_all(b).unwrap();
    }

    #[test]
    fn keeps_only_recent_snapshots() {
        let b = temp();
        let db = b.join("s.db");
        let c = open(&db).unwrap();
        for at in 1..=8 {
            c.execute("INSERT INTO snapshots VALUES ('k', ?1, '{}')", params![at]).unwrap();
        }
        drop(c);
        let map = SpaceMap { key: "k".into(), ..Default::default() };
        let now = save(&db, &map).unwrap();
        assert_eq!(snapshots(&db, "k"), [now, 8, 7, 6, 5]);
        std::fs::remove_dir_all(b).unwrap();
    }
}
