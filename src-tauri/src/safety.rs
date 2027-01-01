use crate::models::{DeleteOutcome, DeleteReport, Ghost, GhostKind};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// 격리함과 다른 드라이브에 있는 빌드 폴더를 옮겨 두는 곳. 각 드라이브의 최상위에 만든다.
pub const VOLUME_QUARANTINE: &str = ".hauntless-quarantine";
/// 통째로 이름만 바꿔 옮기고, 되돌릴 때 덮어쓰지 않는 종류. `ManifestEntry::kind`에 적히는 이름이다.
const WHOLE_KINDS: &[&str] = &["ProjectArtifact", "AppLeftover", "DuplicateFile"];

const PROTECTED_PREFIXES: &[&str] = &[
    r"c:\windows",
    r"c:\program files",
    r"c:\program files (x86)",
    r"c:\programdata\microsoft",
    r"c:\$recycle.bin",
    r"c:\system volume information",
    r"c:\users\default",
    r"c:\users\public",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub original_path: String,
    pub quarantine_path: String,
    pub size: u64,
    pub is_dir: bool,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub scan_id: String,
    pub created: i64,
    pub entries: Vec<ManifestEntry>,
}

pub fn quarantine_root() -> PathBuf {
    crate::settings::settings_dir().join("Quarantine")
}

fn normalize(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .to_lowercase()
        .trim_end_matches('\\')
        .to_string()
}

pub fn is_protected(path: &Path) -> bool {
    let norm = normalize(path);
    if norm.len() <= 3 {
        return true;
    }
    if !norm.contains('\\') {
        return true;
    }
    let comps: Vec<&str> = norm.split('\\').filter(|s| !s.is_empty()).collect();
    if comps.len() < 2 {
        return true;
    }
    if PROTECTED_PREFIXES.iter().any(|p| norm == *p || norm.starts_with(&format!("{p}\\"))) {
        return true;
    }
    if comps.contains(&VOLUME_QUARANTINE) {
        return true;
    }
    let qroot = normalize(&quarantine_root());
    if norm == qroot || norm.starts_with(&format!("{qroot}\\")) {
        return true;
    }
    false
}

fn move_path(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(src, dst) {
        Ok(_) => Ok(()),
        Err(_) => {
            if src.is_dir() {
                copy_dir_recursive(src, dst)?;
                fs::remove_dir_all(src)?;
            } else {
                fs::copy(src, dst)?;
                fs::remove_file(src)?;
            }
            Ok(())
        }
    }
}

/// `path`가 있는 드라이브(볼륨)의 최상위 폴더.
#[cfg(windows)]
fn volume_root(path: &Path) -> Option<PathBuf> {
    path.ancestors().last().filter(|r| r.has_root()).map(Path::to_path_buf)
}

#[cfg(unix)]
fn volume_root(path: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let dev = fs::symlink_metadata(path).ok()?.dev();
    path.ancestors()
        .take_while(|p| fs::metadata(p).is_ok_and(|m| m.dev() == dev))
        .last()
        .map(Path::to_path_buf)
}

/// 빌드 폴더는 파일이 수만 개라 복사하지 않고 이름만 바꿔 옮긴다.
/// 앱이 남긴 폴더와 중복 파일도 같다. 사용 중인 파일이 있으면 일부만 지우지 않고 그대로 실패한다.
/// 격리함(`dst`)이 다른 드라이브에 있으면 같은 드라이브의 격리 폴더로 옮기고 그 위치를 돌려준다.
fn quarantine_whole(
    src: &Path,
    dst: &Path,
    scan_id: &str,
    volume: Option<PathBuf>,
) -> std::io::Result<PathBuf> {
    let qdir = dst.parent().unwrap_or(dst);
    fs::create_dir_all(qdir)?;
    let volume = match volume {
        Some(v) if volume_root(qdir).as_ref() != Some(&v) => v,
        _ => return fs::rename(src, dst).map(|_| dst.to_path_buf()),
    };
    let root = volume.join(VOLUME_QUARANTINE);
    let created = !root.exists();
    let dir = root.join(scan_id);
    fs::create_dir_all(&dir)?;
    #[cfg(windows)]
    if created {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("attrib")
            .arg("+h")
            .arg(&root)
            .creation_flags(crate::shell::CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(windows))]
    let _ = created;
    let to = dir.join(dst.file_name().unwrap_or_default());
    let moved = fs::rename(src, &to);
    if moved.is_err() {
        remove_empty_volume_dir(&dir);
    }
    moved.map(|_| to)
}

/// 비어 있을 때만 지워진다.
fn remove_empty_volume_dir(dir: &Path) {
    if fs::remove_dir(dir).is_ok() {
        if let Some(root) = dir.parent() {
            let _ = fs::remove_dir(root);
        }
    }
}

/// manifest의 경로가 이 앱이 만든 드라이브별 격리 폴더 바로 아래인지.
/// `<드라이브>/.hauntless-quarantine/<scan_id>/<이름>` 꼴이 아니면 지우지 않는다.
fn is_volume_entry(path: &Path, scan_id: &str) -> bool {
    let named = |p: Option<&Path>, name: &str| {
        p.and_then(Path::file_name).is_some_and(|n| n == std::ffi::OsStr::new(name))
    };
    let plain = path.is_absolute()
        && !path.components().any(|c| matches!(c, std::path::Component::ParentDir));
    let dir = path.parent();
    plain
        && !scan_id.is_empty()
        && path.file_name().is_some()
        && named(dir, scan_id)
        && named(dir.and_then(Path::parent), VOLUME_QUARANTINE)
}

fn write_manifest(qdir: &Path, scan_id: &str, entries: &[ManifestEntry]) -> std::io::Result<()> {
    let manifest = Manifest {
        scan_id: scan_id.to_string(),
        created: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0),
        entries: entries.to_vec(),
    };
    fs::create_dir_all(qdir)?;
    fs::write(qdir.join("manifest.json"), serde_json::to_string_pretty(&manifest)?)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

pub fn process(
    ghosts: &[Ghost],
    scan_id: &str,
    quarantine: bool,
) -> DeleteReport {
    let mut outcomes: Vec<DeleteOutcome> = Vec::new();
    let mut reclaimed = 0u64;
    let mut failed = 0u64;
    let mut manifest_entries: Vec<ManifestEntry> = Vec::new();

    let qdir = quarantine_root().join(scan_id);

    for (i, ghost) in ghosts.iter().enumerate() {
        let src = PathBuf::from(&ghost.path);
        if is_protected(&src) {
            failed += 1;
            outcomes.push(DeleteOutcome {
                id: ghost.id.clone(),
                path: ghost.path.clone(),
                size: ghost.size,
                ok: false,
                message: msg!("보호된 시스템 경로입니다. 건너뜁니다.", "Protected system path. Skipped."),
            });
            continue;
        }
        if !src.exists() {
            outcomes.push(DeleteOutcome {
                id: ghost.id.clone(),
                path: ghost.path.clone(),
                size: 0,
                ok: true,
                message: msg!("이미 사라졌습니다.", "Already gone."),
            });
            continue;
        }

        let result = if quarantine {
            let file_name = src
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("item_{i}"));
            let dst = qdir.join(format!("{i:04}_{file_name}"));
            let whole = matches!(
                ghost.kind,
                GhostKind::ProjectArtifact | GhostKind::AppLeftover | GhostKind::DuplicateFile
            );
            let moved = if whole {
                quarantine_whole(&src, &dst, scan_id, volume_root(&src))
            } else {
                move_path(&src, &dst).map(|_| dst)
            };
            match moved {
                Ok(dst) => {
                    manifest_entries.push(ManifestEntry {
                        original_path: ghost.path.clone(),
                        quarantine_path: dst.to_string_lossy().to_string(),
                        size: ghost.size,
                        is_dir: ghost.is_dir,
                        kind: format!("{:?}", ghost.kind),
                    });
                    // 다른 드라이브에 둔 폴더는 기록이 없으면 찾을 수 없으므로 옮길 때마다 적는다.
                    if whole {
                        let _ = write_manifest(&qdir, scan_id, &manifest_entries);
                    }
                    Ok(msg!("격리함으로 이동했습니다.", "Moved to Quarantine."))
                }
                Err(e) => Err(e.to_string()),
            }
        } else {
            remove_path(&src)
                .map(|_| msg!("영구 삭제했습니다.", "Permanently deleted."))
                .map_err(|e| e.to_string())
        };

        match result {
            Ok(msg) => {
                reclaimed += ghost.size;
                outcomes.push(DeleteOutcome {
                    id: ghost.id.clone(),
                    path: ghost.path.clone(),
                    size: ghost.size,
                    ok: true,
                    message: msg,
                });
            }
            Err(msg) => {
                failed += 1;
                outcomes.push(DeleteOutcome {
                    id: ghost.id.clone(),
                    path: ghost.path.clone(),
                    size: ghost.size,
                    ok: false,
                    message: msg!("실패: {msg}", "Failed: {msg}"),
                });
            }
        }
    }

    if quarantine && !manifest_entries.is_empty() {
        let _ = write_manifest(&qdir, scan_id, &manifest_entries);
    }

    DeleteReport {
        scan_id: scan_id.to_string(),
        quarantined: quarantine,
        items: outcomes,
        reclaimed,
        failed,
    }
}

pub fn list_quarantine() -> Vec<crate::models::QuarantineEntry> {
    let root = quarantine_root();
    let mut out = Vec::new();
    let Ok(read) = fs::read_dir(&root) else {
        return out;
    };
    for entry in read.filter_map(Result::ok) {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("manifest.json");
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<Manifest>(&text) else {
            continue;
        };
        let total: u64 = manifest.entries.iter().map(|e| e.size).sum();
        out.push(crate::models::QuarantineEntry {
            scan_id: manifest.scan_id,
            created: manifest.created,
            item_count: manifest.entries.len() as u64,
            total_size: total,
            dir: dir.to_string_lossy().to_string(),
        });
    }
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

pub fn restore(scan_id: &str) -> Result<u64, String> {
    let dir = quarantine_root().join(scan_id);
    let text = fs::read_to_string(dir.join("manifest.json"))
        .map_err(|e| msg!("manifest를 읽을 수 없습니다: {e}", "Could not read the manifest: {e}"))?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|e| msg!("manifest 파싱 실패: {e}", "Could not parse the manifest: {e}"))?;

    let mut restored = 0u64;
    let mut failed = 0u64;
    for entry in &manifest.entries {
        let src = quarantined_file(&dir, &entry.quarantine_path);
        let dst = PathBuf::from(&entry.original_path);
        if !src.exists() {
            continue;
        }
        // 그사이 다시 설치하거나 빌드한 폴더가 있으면 섞거나 덮어쓰지 않는다.
        let whole = WHOLE_KINDS.contains(&entry.kind.as_str());
        if whole && dst.exists() {
            failed += 1;
            continue;
        }
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let moved = if whole { fs::rename(&src, &dst) } else { move_path(&src, &dst) };
        if moved.is_ok() {
            if is_volume_entry(&src, scan_id) {
                if let Some(dir) = src.parent() {
                    remove_empty_volume_dir(dir);
                }
            }
            restored += 1;
        } else {
            failed += 1;
        }
    }
    // 되돌리지 못한 파일이 남아 있으면 격리 폴더를 지우지 않는다.
    if failed > 0 {
        return Err(msg!("{failed}개 항목을 복구하지 못해 격리함에 남겨 두었습니다.", "Some items could not be restored and were kept in Quarantine: {failed}"));
    }
    let _ = fs::remove_dir_all(&dir);
    Ok(restored)
}

/// 격리된 파일의 현재 위치. manifest에는 격리 당시의 절대 경로가 있으므로,
/// 데이터 폴더가 옮겨진 뒤에는 지금 격리 폴더에서 같은 이름을 찾는다.
fn quarantined_file(dir: &Path, recorded: &str) -> PathBuf {
    let recorded = PathBuf::from(recorded);
    match recorded.file_name().map(|n| dir.join(n)) {
        Some(here) if here.exists() => here,
        _ => recorded,
    }
}

pub fn purge(scan_id: &str) -> Result<(), String> {
    purge_dir(&quarantine_root().join(scan_id), scan_id)
}

fn purge_dir(dir: &Path, scan_id: &str) -> Result<(), String> {
    let manifest = fs::read_to_string(dir.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Manifest>(&t).ok());
    for entry in manifest.iter().flat_map(|m| &m.entries) {
        let path = PathBuf::from(&entry.quarantine_path);
        if !is_volume_entry(&path, scan_id) {
            continue;
        }
        // 드라이브를 뽑아 둔 동안 기록만 지우면 폴더가 남아도 알 수 없게 된다.
        if volume_of_entry(&path).is_none_or(|v| !v.exists()) {
            return Err(msg!(
                "드라이브가 연결되어 있지 않습니다: {}",
                "The drive is not connected: {}",
                path.display()
            ));
        }
        if fs::symlink_metadata(&path).is_ok() {
            remove_path(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        if let Some(parent) = path.parent() {
            remove_empty_volume_dir(parent);
        }
    }
    fs::remove_dir_all(dir).map_err(|e| e.to_string())
}

fn volume_of_entry(path: &Path) -> Option<&Path> {
    path.parent()?.parent()?.parent()
}

pub fn audit_log(report: &DeleteReport) -> PathBuf {
    let root = crate::settings::settings_dir().join("logs");
    let _ = fs::create_dir_all(&root);
    let path = root.join(format!("{}.log", report.scan_id));
    let mut lines = Vec::new();
    lines.push(format!(
        "== Hauntless cleanup {} (quarantine={}) ==",
        report.scan_id, report.quarantined
    ));
    for item in &report.items {
        lines.push(format!(
            "[{}] {} ({} bytes) - {}",
            if item.ok { "OK" } else { "FAIL" },
            item.path,
            item.size,
            item.message
        ));
    }
    let _ = fs::write(&path, lines.join("\n"));
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_quarantined_file_after_data_folder_moved() {
        let dir = std::env::temp_dir().join(format!("hauntless-quar-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("0000_a.txt"), "x").unwrap();

        let old = r"C:\Users\me\AppData\Local\GhostBusters\Quarantine\scan\0000_a.txt";
        assert_eq!(quarantined_file(&dir, old), dir.join("0000_a.txt"));
        let missing = r"C:\Users\me\AppData\Local\GhostBusters\Quarantine\scan\0001_b.txt";
        assert_eq!(quarantined_file(&dir, missing), PathBuf::from(missing));
        fs::remove_dir_all(dir).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("hauntless-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn entry(original: &Path, quarantined: &Path) -> ManifestEntry {
        ManifestEntry {
            original_path: original.to_string_lossy().to_string(),
            quarantine_path: quarantined.to_string_lossy().to_string(),
            size: 1,
            is_dir: true,
            kind: WHOLE_KINDS[0].to_string(),
        }
    }

    #[test]
    fn project_kind_matches_manifest() {
        for kind in [GhostKind::ProjectArtifact, GhostKind::AppLeftover, GhostKind::DuplicateFile] {
            assert!(WHOLE_KINDS.contains(&format!("{kind:?}").as_str()));
        }
    }

    #[test]
    fn project_on_another_drive_stays_on_it_and_is_purged() {
        let base = temp("volume");
        let (drive, qdir) = (base.join("drive"), base.join("main").join("scan1"));
        let src = drive.join("app").join("node_modules");
        fs::create_dir_all(src.join("x")).unwrap();
        fs::write(src.join("x/a.js"), "x").unwrap();

        let dst = qdir.join("0000_node_modules");
        let at = quarantine_whole(&src, &dst, "scan1", Some(drive.clone())).unwrap();
        assert_eq!(at, drive.join(VOLUME_QUARANTINE).join("scan1").join("0000_node_modules"));
        assert!(!src.exists() && at.join("x/a.js").exists() && !dst.exists());
        assert!(is_protected(&at), "quarantine must not be scanned or deleted");
        assert_eq!(crate::scanner::walk::dir_stats(&drive).1, 0);

        // 이 앱의 격리 폴더 밖을 가리키는 기록은 지우지 않는다.
        let outside = drive.join("keep");
        fs::create_dir_all(&outside).unwrap();
        write_manifest(&qdir, "scan1", &[entry(&src, &at), entry(&src, &outside)]).unwrap();
        purge_dir(&qdir, "scan1").unwrap();
        assert!(outside.exists() && !qdir.exists());
        assert!(!drive.join(VOLUME_QUARANTINE).exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn purge_keeps_the_record_while_the_drive_is_missing() {
        let base = temp("unplugged");
        let qdir = base.join("scan1");
        let gone = base.join("drive").join(VOLUME_QUARANTINE).join("scan1").join("0000_target");
        write_manifest(&qdir, "scan1", &[entry(&base.join("target"), &gone)]).unwrap();
        assert!(purge_dir(&qdir, "scan1").is_err());
        assert!(qdir.join("manifest.json").exists());
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn volume_entry_must_match_exact_shape() {
        let root = std::env::temp_dir();
        let q = root.join(VOLUME_QUARANTINE);
        assert!(is_volume_entry(&q.join("s").join("0000_a"), "s"));
        for bad in [
            q.join("other").join("0000_a"),
            q.join("s"),
            q.join("s").join("..").join("s").join("0000_a"),
            q.join("s").join("0000_a").join("deep"),
            root.join("s").join("0000_a"),
            PathBuf::from(VOLUME_QUARANTINE).join("s").join("0000_a"),
        ] {
            assert!(!is_volume_entry(&bad, "s"), "{}", bad.display());
        }
        assert!(!is_volume_entry(&q.join("0000_a"), ""));
    }

    /// 실제로 다른 드라이브에서 격리, 복구, 비우기를 확인한다.
    /// `HAUNTLESS_DATA_DIR=<temp folder> OTHER_DRIVE=<folder on another drive> cargo test other_drive -- --ignored`
    #[test]
    #[ignore]
    fn other_drive_round_trip() {
        let (Ok(_), Ok(other)) = (std::env::var("HAUNTLESS_DATA_DIR"), std::env::var("OTHER_DRIVE"))
        else {
            panic!("set HAUNTLESS_DATA_DIR and OTHER_DRIVE");
        };
        let app = PathBuf::from(other).join(format!("hauntless-{}", uuid::Uuid::new_v4()));
        let src = app.join("node_modules");
        let make = || {
            fs::create_dir_all(src.join("a")).unwrap();
            fs::write(src.join("a/x.js"), "x").unwrap();
        };
        let ghost = Ghost {
            id: "1".into(),
            kind: GhostKind::ProjectArtifact,
            name: "n".into(),
            path: src.to_string_lossy().to_string(),
            size: 1,
            file_count: 1,
            is_dir: true,
            risk: crate::models::RiskLevel::Safe,
            confidence: 90,
            reason: String::new(),
            modified: None,
        };
        let volume = volume_root(app.parent().unwrap()).unwrap();
        let held = |id: &str| volume.join(VOLUME_QUARANTINE).join(id).join("0000_node_modules");
        let (a, b) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());

        make();
        let r = process(&[ghost.clone()], &a, true);
        assert_eq!(r.failed, 0, "{:?}", r.items);
        assert!(!src.exists() && held(&a).join("a/x.js").exists());
        // 그사이 다시 설치했으면 덮어쓰지 않고 격리함에 남긴다.
        make();
        assert!(restore(&a).is_err() && held(&a).exists());
        fs::remove_dir_all(&src).unwrap();
        assert_eq!(restore(&a).unwrap(), 1);
        assert!(src.join("a/x.js").exists() && !held(&a).parent().unwrap().exists());

        assert_eq!(process(&[ghost], &b, true).failed, 0);
        purge(&b).unwrap();
        assert!(!held(&b).parent().unwrap().exists() && !src.exists());
        fs::remove_dir_all(app).unwrap();
    }
}
