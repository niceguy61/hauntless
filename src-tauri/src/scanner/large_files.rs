use crate::lang::tr;
use crate::models::{Ghost, GhostKind, RiskLevel};
use crate::scanner::walk::{par_walk_dir, WalkCounter};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::UNIX_EPOCH;
use uuid::Uuid;

pub const DEFAULT_LARGE_THRESHOLD: u64 = 100 * 1024 * 1024;

const MODEL_EXTS: &[&str] = &[
    "gguf", "ggml", "safetensors", "ckpt", "pt", "pth", "onnx", "h5", "pb", "tflite",
    "mlmodel", "npz", "npy", "bin", "model", "weights", "msgpack", "joblib",
];
const MEDIA_EXTS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "iso", "vmdk", "vdi", "img", "dmg",
    "vhd", "vhdx",
];
const ARCHIVE_EXTS: &[&str] = &["zip", "7z", "rar", "tar", "gz", "xz", "bz2", "cab"];

pub struct FileHit {
    pub path: String,
    pub size: u64,
    pub modified: Option<i64>,
}

fn classify(ext: &str) -> (&'static str, &'static str, RiskLevel) {
    let e = ext.to_ascii_lowercase();
    if MODEL_EXTS.contains(&e.as_str()) {
        ("AI/ML 모델 파일", "AI/ML model file", RiskLevel::Caution)
    } else if MEDIA_EXTS.contains(&e.as_str()) {
        ("대용량 미디어/이미지", "Large media/image", RiskLevel::Caution)
    } else if ARCHIVE_EXTS.contains(&e.as_str()) {
        ("대용량 압축 아카이브", "Large archive", RiskLevel::Safe)
    } else {
        ("대용량 파일", "Large file", RiskLevel::Caution)
    }
}

/// 병렬 순회 + 즉시 크기 필터.
///
/// 이전 구현은 (1) 모든 파일 경로를 Vec에 수집한 뒤 (2) 파일마다 std::fs::metadata를
/// 다시 호출했다. 드라이브 전체를 두 번 훑는 셈이라 D: 같은 대용량 드라이브에서 수 분이 걸렸다.
/// 이제 디렉터리 열거에서 얻은 메타데이터(FindFirstFile 캐시)를 그대로 사용해
/// 한 번의 순회로 끝내고, 서브트리를 rayon으로 병렬 처리한다.
/// 진행 콜백을 부르는 파일 수 간격.
const PROGRESS_EVERY: u64 = 5000;

/// `on_progress(검사한 파일 수, 지금까지 찾은 수, 현재 경로)`
pub fn walk_large_files<F: Fn(u64, u64, &str) + Sync>(
    root: &Path,
    min_size: u64,
    cancel: &AtomicBool,
    exclusions: &[String],
    on_progress: F,
) -> Vec<FileHit> {
    let hits: Mutex<Vec<FileHit>> = Mutex::new(Vec::new());
    let counter = WalkCounter::default();
    let found = WalkCounter::default();
    let excluded = crate::settings::ExclusionSet::new(exclusions);

    par_walk_dir(
        root,
        cancel,
        |dir, _depth| !excluded.contains(dir),
        |file, _depth, meta| {
            let n = counter.bump() + 1;
            if n % PROGRESS_EVERY == 0 {
                on_progress(n, found.get(), &file.to_string_lossy());
            }
            let size = meta.len();
            if size < min_size || excluded.contains(file) {
                return;
            }
            found.bump();
            let modified = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            hits.lock().unwrap_or_else(|e| e.into_inner()).push(FileHit {
                path: file.to_string_lossy().to_string(),
                size,
                modified,
            });
        },
    );

    on_progress(counter.get(), found.get(), "");
    hits.into_inner().unwrap_or_default()
}

pub fn to_ghosts(hits: Vec<FileHit>, lang: &str) -> Vec<Ghost> {
    let mut out: Vec<Ghost> = hits
        .into_iter()
        .map(|hit| {
            let path = Path::new(&hit.path);
            let name = path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| hit.path.clone());
            let ext = path
                .extension()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let (cat_ko, cat_en, risk) = classify(&ext);
            let mb = hit.size as f64 / (1024.0 * 1024.0);
            let reason = tr(
                lang,
                &format!(
                    "{} — {:.1} MB. 오래 방치된 대용량 파일일 수 있습니다.",
                    cat_ko, mb
                ),
                &format!(
                    "{} — {:.1} MB. May be a long-neglected large file.",
                    cat_en, mb
                ),
            );
            Ghost {
                id: Uuid::new_v4().to_string(),
                kind: GhostKind::LargeFile,
                name,
                path: hit.path,
                size: hit.size,
                file_count: 1,
                is_dir: false,
                risk,
                confidence: 100,
                reason,
                modified: hit.modified,
            }
        })
        .collect();
    out.sort_by(|a, b| b.size.cmp(&a.size));
    out
}
