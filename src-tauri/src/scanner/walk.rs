use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// 병렬 디렉터리 순회 유틸리티.
///
/// - 디렉터리 열거(readdir)를 서브트리 단위로 rayon에 분산한다.
/// - Windows에서 `DirEntry::metadata()`는 FindFirstFile 데이터를 재사용하므로
///   파일별 추가 stat 호출이 없다 (walkdir 수집 + 재stat 2중 작업 제거).
/// - 심볼릭 링크는 따라가지 않는다 (DirEntry::file_type은 링크 자체를 가리킴).
/// - cancel 플래그가 세트되면 즉시 순회를 중단한다.
///
/// `visit_dir(dir_path, depth) -> bool` : false를 반환하면 해당 디렉터리는 건너뛴다.
/// `visit_file(file_path, depth, &Metadata)` : 각 파일마다 호출된다. depth는 루트=0 기준.
pub fn par_walk_dir<FDir, FFile>(
    root: &Path,
    cancel: &AtomicBool,
    visit_dir: FDir,
    visit_file: FFile,
) where
    FDir: Fn(&Path, usize) -> bool + Sync,
    FFile: Fn(&Path, usize, &std::fs::Metadata) + Sync,
{
    // 루트 자체가 파일인 경우도 처리 (예: 단일 매니페스트 경로)
    match std::fs::metadata(root) {
        Ok(m) if m.is_file() => visit_file(root, 0, &m),
        _ => super::pace::run(&[root.to_path_buf()], || {
            walk_one(root, 0, cancel, &visit_dir, &visit_file)
        }),
    }
}

fn walk_one<FDir, FFile>(
    dir: &Path,
    depth: usize,
    cancel: &AtomicBool,
    visit_dir: &FDir,
    visit_file: &FFile,
) where
    FDir: Fn(&Path, usize) -> bool + Sync,
    FFile: Fn(&Path, usize, &std::fs::Metadata) + Sync,
{
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut subdirs: Vec<std::path::PathBuf> = Vec::new();
    for entry in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            // 앱이 격리해 둔 폴더는 어떤 검사에서도 다시 찾지 않는다.
            if entry.file_name() == crate::safety::VOLUME_QUARANTINE {
                continue;
            }
            if !visit_dir(&path, depth + 1) {
                continue;
            }
            subdirs.push(path);
        } else if ft.is_file() {
            if let Ok(meta) = entry.metadata() {
                visit_file(&path, depth + 1, &meta);
            }
        }
    }
    subdirs.par_iter().for_each(|d| {
        walk_one(d, depth + 1, cancel, visit_dir, visit_file);
    });
}

/// 폴더 전체 크기와 파일 수를 병렬로 합산한다.
pub fn dir_stats(path: &Path) -> (u64, u64) {
    let size = AtomicU64::new(0);
    let count = AtomicU64::new(0);
    par_walk_dir(path, &AtomicBool::new(false), |_, _| true, |_, _, meta| {
        size.fetch_add(meta.len(), Ordering::Relaxed);
        count.fetch_add(1, Ordering::Relaxed);
    });
    (size.into_inner(), count.into_inner())
}

/// 파일 카운터: 진행률 표시용.
#[derive(Default)]
pub struct WalkCounter(pub AtomicU64);

impl WalkCounter {
    pub fn bump(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed)
    }
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn touch(p: &Path) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"x").unwrap();
    }

    #[test]
    fn parallel_walk_visits_and_respects_depth() {
        let base = std::env::temp_dir().join(format!("gb_walk_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let d1 = base.join("a");
        let d2 = base.join("a").join("b");
        let d3 = base.join("skipme");
        touch(&d1.join("f1.txt"));
        touch(&d2.join("f2.txt"));
        touch(&d2.join("deep").join("f3.txt"));
        touch(&d3.join("f4.txt"));
        touch(&base.join("root.txt"));

        let cancel = AtomicBool::new(false);
        let files = Mutex::new(Vec::new());
        par_walk_dir(
            &base,
            &cancel,
            |dir, depth| {
                // deps.rs와 동일한 depth 게이트 (max_depth = 3):
                // depth 3 이하의 파일만 방문되므로, depth >= 3인 폴더는 건너뜀
                if depth >= 3 {
                    return false;
                }
                !dir.file_name().unwrap().to_string_lossy().contains("skipme")
            },
            |f, depth, _m| {
                files.lock().unwrap().push((f.to_string_lossy().to_string(), depth));
            },
        );
        let files = files.into_inner().unwrap();

        let names: Vec<&str> = files
            .iter()
            .map(|(p, _)| p.rsplit(['\\', '/']).next().unwrap())
            .collect();
        assert!(names.contains(&"root.txt"), "depth 1");
        assert!(names.contains(&"f1.txt"), "depth 2");
        assert!(names.contains(&"f2.txt"), "depth 3 (boundary)");
        // depth 4 파일(deep/f3.txt)은 max_depth 초과, skipme는 프루닝
        assert!(!names.contains(&"f3.txt"));
        assert!(!names.contains(&"f4.txt"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_root_is_visited_directly() {
        let base = std::env::temp_dir().join(format!("gb_walk_file_{}", std::process::id()));
        let f = base.join("package-lock.json");
        touch(&f);
        let cancel = AtomicBool::new(false);
        let visited = AtomicBool::new(false);
        par_walk_dir(
            &f,
            &cancel,
            |_, _| true,
            |p, depth, m| {
                assert_eq!(depth, 0);
                assert!(m.is_file());
                assert!(p.ends_with("package-lock.json"));
                visited.store(true, Ordering::Relaxed);
            },
        );
        assert!(visited.load(Ordering::Relaxed));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cancel_stops_walk() {
        let base = std::env::temp_dir().join(format!("gb_walk_cancel_{}", std::process::id()));
        touch(&base.join("x").join("y").join("z").join("file.txt"));
        let cancel = AtomicBool::new(true);
        let count = AtomicU64::new(0);
        par_walk_dir(&base, &cancel, |_, _| true, |_, _, _| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        assert_eq!(count.load(Ordering::Relaxed), 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
