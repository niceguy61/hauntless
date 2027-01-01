pub mod inventory;
pub mod large_files;
pub mod orphans;
pub mod pace;
pub mod walk;

use crate::models::{Ghost, PhaseTime, ScanProgress, ScanResult};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub struct ScanConfig {
    pub large_file_threshold: u64,
    pub include_large_files: bool,
    pub exclusions: Vec<String>,
    pub roots: Vec<PathBuf>,
    pub lang: String,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            large_file_threshold: large_files::DEFAULT_LARGE_THRESHOLD,
            include_large_files: true,
            exclusions: Vec::new(),
            roots: Vec::new(),
            lang: "ko".to_string(),
        }
    }
}

pub fn run_scan<F: Fn(ScanProgress) + Sync>(
    profile: &Path,
    cfg: &ScanConfig,
    cancel: &AtomicBool,
    emit: F,
) -> ScanResult {
    let start = Instant::now();
    let mut phases = Vec::new();
    let ghosts = run_phases(profile, cfg, cancel, emit, &mut phases);
    ScanResult {
        ghosts,
        phases,
        duration_ms: start.elapsed().as_millis() as u64,
        cancelled: cancel.load(Ordering::Relaxed),
    }
}

fn run_phases<F: Fn(ScanProgress) + Sync>(
    profile: &Path,
    cfg: &ScanConfig,
    cancel: &AtomicBool,
    emit: F,
    phases: &mut Vec<PhaseTime>,
) -> Vec<Ghost> {
    let mut last = Instant::now();
    let mut done = |name: &'static str| {
        phases.push(PhaseTime { name, ms: last.elapsed().as_millis() as u64 });
        last = Instant::now();
    };
    let mut ghosts: Vec<Ghost> = Vec::new();

    let step = |phase: &str, pct: u8, found: usize, emit: &F| {
        emit(ScanProgress {
            phase: phase.to_string(),
            current_path: String::new(),
            scanned_files: 0,
            found: found as u64,
            percent: pct,
        });
    };

    // 프로필 기반 탐지(고아 앱·바로가기·임시파일·Windows.old)는
    // 스캔 범위에 프로필이 포함될 때만 수행한다.
    // (드라이브를 선택하면 그 드라이브에 프로필이 없으면 건너뜀)
    let profile_in_scope = cfg.roots.is_empty() || {
        cfg.roots
            .iter()
            .any(|r| crate::settings::is_within(profile, r))
    };

    let en = crate::lang::is_en(&cfg.lang);
    let lang = cfg.lang.clone();
    let ph = |ko: &str, e: &str| if en { e.to_string() } else { ko.to_string() };

    if profile_in_scope {
        step(&ph("설치된 프로그램 목록 대조 중...", "Comparing installed programs..."), 4, ghosts.len(), &emit);
        let known = orphans::collect_appdata_tokens();
        done("installed");
        if cancel.load(Ordering::Relaxed) {
            return ghosts;
        }

        step(&ph("고아 AppData 폴더 탐지 중...", "Detecting orphan AppData folders..."), 10, ghosts.len(), &emit);
        ghosts.extend(orphans::orphan_appdata(profile, &known, &cfg.exclusions, &lang));
        done("appdata");
        if cancel.load(Ordering::Relaxed) {
            return ghosts;
        }

        step(&ph("깨진 바로가기 탐지 중...", "Detecting broken shortcuts..."), 16, ghosts.len(), &emit);
        ghosts.extend(orphans::broken_shortcuts(profile, &cfg.exclusions, &lang));
        done("shortcuts");
        if cancel.load(Ordering::Relaxed) {
            return ghosts;
        }

        step(&ph("오래된 임시 파일 확인 중...", "Checking stale temp files..."), 22, ghosts.len(), &emit);
        ghosts.extend(orphans::old_temp_files(profile, &cfg.exclusions, &lang));
        done("temp");
        if cancel.load(Ordering::Relaxed) {
            return ghosts;
        }

        if let Some(wo) = orphans::windows_old(&cfg.exclusions, &lang) {
            ghosts.push(wo);
        }
    }

    if cfg.include_large_files {
        let roots: Vec<PathBuf> = if cfg.roots.is_empty() {
            vec![profile.to_path_buf()]
        } else {
            crate::settings::dedupe_roots(&cfg.roots)
        };
        let n = roots.len().max(1);
        for (i, root) in roots.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return ghosts;
            }
            let label = root.to_string_lossy();
            let phase = format!(
                "{} ({} / {}) — {}",
                ph("파일 검색 중", "Searching files"),
                i + 1,
                roots.len(),
                label
            );
            let pct = 30 + (60 * i as u8 / n as u8);
            step(&phase, pct, ghosts.len(), &emit);
            let found = ghosts.len() as u64;
            let phase_live = phase.clone();
            let hits = large_files::walk_large_files(
                root,
                cfg.large_file_threshold,
                cancel,
                &cfg.exclusions,
                |count, hits, path| {
                    emit(ScanProgress {
                        phase: phase_live.clone(),
                        current_path: path.to_string(),
                        scanned_files: count,
                        found: found + hits,
                        percent: pct,
                    });
                },
            );
            ghosts.extend(large_files::to_ghosts(hits, &lang));
        }
        done("files");
    }

    step(&ph("분석 완료", "Analysis complete"), 100, ghosts.len(), &emit);
    ghosts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_time_for_each_phase_that_ran() {
        let base = std::env::temp_dir().join(format!("hauntless-phase-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(base.join("data")).unwrap();
        let cfg = ScanConfig { roots: vec![base.join("data")], ..Default::default() };
        let run = |cancel: bool| {
            run_scan(&base.join("profile"), &cfg, &AtomicBool::new(cancel), |_| {})
        };
        let r = run(false);
        assert_eq!(r.phases.iter().map(|p| p.name).collect::<Vec<_>>(), ["files"]);
        assert!(!r.cancelled && r.phases[0].ms <= r.duration_ms);
        let r = run(true);
        assert!(r.cancelled && r.phases.is_empty());
        std::fs::remove_dir_all(base).unwrap();
    }
}
