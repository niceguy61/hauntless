use crate::models::{DeleteReport, Ghost, QuarantineEntry, ScanProgress, ScanResult};
use crate::scanner::inventory::InstalledApp;
use crate::scanner::{self, ScanConfig};
use crate::safety;
use futures_util::future::{abortable, AbortHandle};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

#[derive(Default)]
pub struct AppState {
    pub ghosts: Arc<Mutex<HashMap<String, Ghost>>>,
    pub cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub secret_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    pub projects: Arc<Mutex<HashMap<String, Ghost>>>,
    pub project_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    /// 제거를 시작한 앱. 제거한 뒤에는 목록에서 사라지므로 미리 읽어 둔다.
    pub removing: Arc<Mutex<Option<InstalledApp>>>,
    pub leftovers: Arc<Mutex<HashMap<String, Ghost>>>,
    pub duplicates: Arc<Mutex<Vec<crate::duplicates::Group>>>,
    pub duplicate_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    pub space: Arc<Mutex<crate::space::SpaceMap>>,
    pub space_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    pub cve_cancel: Arc<Mutex<Arc<AtomicBool>>>,
    /// OSV.dev 조회를 기다리는 중에도 바로 멈추기 위한 핸들.
    pub cve_abort: Arc<Mutex<Option<AbortHandle>>>,
}

impl AppState {
    /// 진행 중인 검사를 모두 멈춘다. 창을 닫은 뒤에도 디스크를 계속 읽지 않게 한다.
    pub fn cancel_all(&self) {
        if let Some(flag) = self.cancel.lock().ok().and_then(|s| s.clone()) {
            flag.store(true, Ordering::Relaxed);
        }
        for slot in [
            &self.secret_cancel,
            &self.project_cancel,
            &self.space_cancel,
            &self.cve_cancel,
            &self.duplicate_cancel,
        ] {
            stop(slot);
        }
        if let Some(h) = self.cve_abort.lock().ok().and_then(|mut s| s.take()) {
            h.abort();
        }
    }
}

fn stop(slot: &Mutex<Arc<AtomicBool>>) {
    if let Ok(flag) = slot.lock() {
        flag.store(true, Ordering::Relaxed);
    }
}

/// 새 검사의 중지 신호. 같은 검사가 아직 돌고 있으면 먼저 멈춰 겹쳐 돌지 않게 한다.
fn begin(slot: &Mutex<Arc<AtomicBool>>) -> Result<Arc<AtomicBool>, String> {
    let flag = Arc::new(AtomicBool::new(false));
    let old = std::mem::replace(&mut *slot.lock().map_err(|e| e.to_string())?, flag.clone());
    old.store(true, Ordering::Relaxed);
    Ok(flag)
}

fn resolve_profile(profile: Option<&str>) -> PathBuf {
    if let Some(p) = profile {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("C:\\"))
}

#[tauri::command]
pub fn get_profile() -> String {
    resolve_profile(None).to_string_lossy().to_string()
}

#[tauri::command]
pub async fn scan(
    app: AppHandle,
    state: State<'_, AppState>,
    profile: Option<String>,
    threshold_mb: Option<u64>,
    roots: Option<Vec<String>>,
    lang: Option<String>,
) -> Result<ScanResult, String> {
    let ghosts_store = state.ghosts.clone();
    let cancel_slot = state.cancel.clone();
    let app_handle = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let profile_path = resolve_profile(profile.as_deref());
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut slot) = cancel_slot.lock() {
            if let Some(old) = slot.replace(flag.clone()) {
                old.store(true, Ordering::Relaxed);
            }
        }

        let settings = crate::settings::load();
        let threshold = threshold_mb
            .map(|m| m.saturating_mul(1024 * 1024))
            .unwrap_or_else(|| settings.large_file_threshold_mb.saturating_mul(1024 * 1024));

        let root_paths: Vec<std::path::PathBuf> = match roots {
            Some(r) if !r.is_empty() => r.into_iter().map(std::path::PathBuf::from).collect(),
            _ => settings
                .scan_roots
                .iter()
                .map(std::path::PathBuf::from)
                .collect(),
        };

        crate::settings::check_roots(&root_paths)?;

        let lang = lang.unwrap_or_else(|| settings.language.clone());

        let cfg = ScanConfig {
            large_file_threshold: threshold,
            include_large_files: true,
            exclusions: settings.exclusions.clone(),
            roots: root_paths,
            lang,
        };

        let emitter = |p: ScanProgress| {
            let _ = app_handle.emit("scan-progress", p);
        };

        let result = scanner::run_scan(&profile_path, &cfg, &flag, emitter);

        if let Ok(mut store) = ghosts_store.lock() {
            store.clear();
            for g in &result.ghosts {
                store.insert(g.id.clone(), g.clone());
            }
        }
        Ok::<_, String>(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_scan(state: State<'_, AppState>) {
    if let Ok(slot) = state.cancel.lock() {
        if let Some(flag) = slot.as_ref() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

#[tauri::command]
pub fn delete_ghosts(
    state: State<'_, AppState>,
    ids: Vec<String>,
    permanent: bool,
) -> Result<DeleteReport, String> {
    let items: Vec<Ghost> = {
        let store = state.ghosts.lock().map_err(|e| e.to_string())?;
        ids.iter()
            .filter_map(|id| store.get(id).cloned())
            .collect()
    };

    if items.is_empty() {
        return Err(msg!("선택된 항목이 없습니다.", "Nothing is selected."));
    }

    let scan_id = Uuid::new_v4().to_string();
    let report = safety::process(&items, &scan_id, !permanent);
    safety::audit_log(&report);

    if let Ok(mut store) = state.ghosts.lock() {
        for item in &report.items {
            if item.ok {
                store.remove(&item.id);
            }
        }
    }

    let ok_count = report.items.iter().filter(|i| i.ok).count();
    crate::history::record(
        "ghost_cleanup",
        &crate::history::ghost_cleanup(ok_count, report.quarantined),
        report.reclaimed,
    );

    Ok(report)
}

#[tauri::command]
pub fn list_quarantine() -> Vec<QuarantineEntry> {
    safety::list_quarantine()
}

#[tauri::command]
pub fn restore_quarantine(scan_id: String) -> Result<u64, String> {
    safety::restore(&scan_id)
}

#[tauri::command]
pub fn purge_quarantine(scan_id: String) -> Result<(), String> {
    safety::purge(&scan_id)
}

#[tauri::command]
pub fn reveal(app: AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn explain_ghost(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let store = state.ghosts.clone();
    let ghost = {
        let guard = store.lock().map_err(|e| e.to_string())?;
        guard.get(&id).cloned()
    };
    let ghost = ghost.ok_or_else(|| msg!("고스트를 찾을 수 없습니다.", "Ghost not found."))?;
    crate::ai::explain(&ghost).await
}

#[tauri::command]
pub async fn autofix(
    manifest: String,
    ecosystem: String,
    package: String,
    fixed: Option<String>,
    parent: Option<String>,
    apply: bool,
    lang: Option<String>,
) -> Result<crate::autofix::FixReport, String> {
    let lang = lang.unwrap_or_else(|| "ko".to_string());
    let rep =
        crate::autofix::fix_dep(&manifest, &ecosystem, &package, fixed, parent, apply, &lang)
            .await;
    if apply && rep.ok {
        let target = rep
            .changes
            .first()
            .map(|c| c.to.clone())
            .unwrap_or_default();
        crate::history::record("cve_fix", &format!("{package} → {target}"), 0);
    }
    Ok(rep)
}

#[tauri::command]
pub async fn trace_dep(
    package: String,
    version: String,
    ecosystem: String,
    manifest: String,
    fixed: Option<String>,
    lang: Option<String>,
) -> Result<crate::origin::DepTrace, String> {
    let lang = lang.unwrap_or_else(|| "ko".to_string());
    Ok(crate::origin::trace(&package, &version, &ecosystem, &manifest, fixed, &lang).await)
}

#[tauri::command]
pub fn list_drives() -> Vec<crate::system::DriveInfo> {
    crate::system::list_drives()
}

#[tauri::command]
pub async fn devenv_scan() -> Result<crate::dev_env::DevEnvScan, String> {
    tauri::async_runtime::spawn_blocking(crate::dev_env::scan)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn devenv_clean(id: String) -> Result<String, String> {
    let id2 = id.clone();
    let r = tauri::async_runtime::spawn_blocking(move || crate::dev_env::clean(&id2))
        .await
        .map_err(|e| e.to_string())?;
    if r.is_ok() {
        crate::history::record("cache_cleanup", &crate::history::cache_cleanup(&id), 0);
    }
    r
}

#[tauri::command]
pub fn system_stats(state: State<'_, crate::metrics::SysState>) -> crate::metrics::SystemStats {
    crate::metrics::collect(&state.0)
}

#[tauri::command]
pub fn history_list(limit: Option<usize>) -> Vec<crate::history::HistoryEvent> {
    crate::history::list(limit.unwrap_or(60))
}

#[tauri::command]
pub async fn toolchains() -> Vec<crate::dev_env::ToolInfo> {
    tauri::async_runtime::spawn_blocking(crate::dev_env::toolchains)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub async fn install_guard() -> Result<crate::install_guard::GuardStatus, String> {
    tauri::async_runtime::spawn_blocking(crate::install_guard::status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn docker_status() -> crate::docker::DockerStatus {
    crate::docker::status()
}

#[tauri::command]
pub async fn docker_df() -> Result<Vec<crate::docker::DfEntry>, String> {
    tauri::async_runtime::spawn_blocking(crate::docker::df)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn docker_start() -> Result<crate::docker::DockerStatus, String> {
    tauri::async_runtime::spawn_blocking(crate::docker::start)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn docker_prune(scope: String) -> Result<String, String> {
    let scope2 = scope.clone();
    let r = tauri::async_runtime::spawn_blocking(move || crate::docker::prune(&scope2))
        .await
        .map_err(|e| e.to_string())?;
    if r.is_ok() {
        crate::history::record("docker_prune", &crate::history::docker_prune(&scope), 0);
    }
    r
}

#[tauri::command]
pub async fn docker_images() -> Result<Vec<crate::docker::DockerImage>, String> {
    tauri::async_runtime::spawn_blocking(crate::docker::images)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn docker_scout(image: String) -> crate::docker::ScoutResult {
    tauri::async_runtime::spawn_blocking(move || crate::docker::scout(&image))
        .await
        .unwrap_or_else(|e| crate::docker::ScoutResult {
            image: String::new(),
            ok: false,
            summary: msg!("실행 실패", "Could not run"),
            counts: Default::default(),
            total: 0,
            vulns: Vec::new(),
            raw: e.to_string(),
        })
}

#[tauri::command]
pub fn wsl_status() -> Vec<crate::docker::WslDistro> {
    crate::docker::wsl_status()
}

/// 중간에 멈추면 None.
#[tauri::command]
pub async fn cve_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Option<Vec<String>>,
    max_depth: Option<usize>,
) -> Result<Option<crate::osv::CveReport>, String> {
    let settings = crate::settings::load();
    let exclusions = settings.exclusions.clone();
    let profile = resolve_profile(None);
    let roots_vec: Vec<std::path::PathBuf> = match roots {
        Some(r) if !r.is_empty() => r.into_iter().map(std::path::PathBuf::from).collect(),
        _ => vec![profile],
    };
    crate::settings::check_roots(&roots_vec)?;
    let depth = max_depth.unwrap_or(6);

    let flag = begin(&state.cve_cancel)?;
    let walking = flag.clone();
    let parsed = tauri::async_runtime::spawn_blocking(move || {
        crate::deps::discover_and_parse(&roots_vec, &exclusions, depth, &walking, |files, found, path| {
            let _ = app.emit(
                "cve-progress",
                serde_json::json!({ "files": files, "found": found, "current_path": path }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?;

    if flag.load(Ordering::Relaxed) {
        return Ok(None);
    }
    if parsed.deps.is_empty() {
        return Ok(Some(crate::osv::CveReport {
            manifests: parsed.manifests,
            dependency_count: 0,
            unique_vulns: 0,
            findings: Vec::new(),
            errors: Vec::new(),
            duration_ms: 0,
        }));
    }

    let (job, handle) = abortable(crate::osv::scan(&parsed.deps, parsed.manifests));
    *state.cve_abort.lock().map_err(|e| e.to_string())? = Some(handle.clone());
    // 핸들을 넣기 직전에 중지를 눌렀을 수 있다.
    if flag.load(Ordering::Relaxed) {
        handle.abort();
    }
    Ok(job.await.ok())
}

#[tauri::command]
pub fn cancel_cve_scan(state: State<'_, AppState>) {
    stop(&state.cve_cancel);
    if let Some(h) = state.cve_abort.lock().ok().and_then(|mut s| s.take()) {
        h.abort();
    }
}

#[tauri::command]
pub async fn secret_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Option<Vec<String>>,
) -> Result<crate::secrets::SecretReport, String> {
    let roots: Vec<PathBuf> = match roots {
        Some(r) if !r.is_empty() => r.into_iter().map(PathBuf::from).collect(),
        _ => vec![resolve_profile(None)],
    };
    crate::settings::check_roots(&roots)?;
    let exclusions = crate::settings::load().exclusions;
    let flag = begin(&state.secret_cancel)?;

    tauri::async_runtime::spawn_blocking(move || {
        crate::secrets::scan(&roots, &exclusions, &flag, |files, found, path| {
            let _ = app.emit(
                "secret-progress",
                serde_json::json!({ "files": files, "found": found, "current_path": path }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_secret_scan(state: State<'_, AppState>) {
    stop(&state.secret_cancel);
}

#[tauri::command]
pub async fn space_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Option<Vec<String>>,
    fast: bool,
) -> Result<crate::space::SpaceReport, String> {
    let roots: Vec<PathBuf> = match roots {
        Some(r) if !r.is_empty() => r.into_iter().map(PathBuf::from).collect(),
        _ => vec![resolve_profile(None)],
    };
    crate::settings::check_roots(&roots)?;
    let exclusions = crate::settings::load().exclusions;
    let flag = begin(&state.space_cancel)?;

    let (map, report) = tauri::async_runtime::spawn_blocking(move || {
        let db = crate::space::db_path();
        let note = |files: u64, bytes: u64, path: &str| {
            let _ = app.emit(
                "space-progress",
                serde_json::json!({ "files": files, "bytes": bytes, "current_path": path }),
            );
        };
        if fast {
            crate::space::scan_drives(&roots, &exclusions, &flag, &db, note)
        } else {
            Ok(crate::space::scan(&roots, &exclusions, &flag, &db, note))
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.space.lock().map_err(|e| e.to_string())? = map;
    Ok(report)
}

#[tauri::command]
pub fn cancel_space_scan(state: State<'_, AppState>) {
    stop(&state.space_cancel);
}

#[tauri::command]
pub fn space_view(
    state: State<'_, AppState>,
    path: String,
) -> Result<crate::space::SpaceView, String> {
    let map = state.space.lock().map_err(|e| e.to_string())?;
    map.view(&path)
        .ok_or_else(|| msg!("검사 결과에 없는 폴더입니다.", "This folder is not in the scan result."))
}

#[tauri::command]
pub async fn space_changes(
    state: State<'_, AppState>,
) -> Result<Vec<crate::space::SpaceChange>, String> {
    let map = state.space.lock().map_err(|e| e.to_string())?;
    Ok(map.changes())
}

/// 비교할 지난 검사를 바꾼다.
#[tauri::command]
pub async fn space_compare(state: State<'_, AppState>, at: i64) -> Result<(), String> {
    let mut map = state.space.lock().map_err(|e| e.to_string())?;
    map.compare(&crate::space::db_path(), at);
    Ok(())
}

#[tauri::command]
pub async fn project_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Option<Vec<String>>,
) -> Result<crate::projects::ProjectReport, String> {
    let roots: Vec<PathBuf> = match roots {
        Some(r) if !r.is_empty() => r.into_iter().map(PathBuf::from).collect(),
        _ => vec![resolve_profile(None)],
    };
    crate::settings::check_roots(&roots)?;
    let exclusions = crate::settings::load().exclusions;
    let flag = begin(&state.project_cancel)?;

    let report = tauri::async_runtime::spawn_blocking(move || {
        crate::projects::scan(&roots, &exclusions, &flag, |folders, found, path| {
            let _ = app.emit(
                "project-progress",
                serde_json::json!({ "files": folders, "found": found, "current_path": path }),
            );
        })
    })
    .await
    .map_err(|e| e.to_string())?;

    let mut store = state.projects.lock().map_err(|e| e.to_string())?;
    *store = report.items.iter().map(|i| (i.ghost.id.clone(), i.ghost.clone())).collect();
    Ok(report)
}

#[tauri::command]
pub fn cancel_project_scan(state: State<'_, AppState>) {
    stop(&state.project_cancel);
}

#[tauri::command]
pub async fn delete_projects(
    state: State<'_, AppState>,
    ids: Vec<String>,
    permanent: bool,
) -> Result<DeleteReport, String> {
    let items: Vec<Ghost> = {
        let store = state.projects.lock().map_err(|e| e.to_string())?;
        ids.iter().filter_map(|id| store.get(id).cloned()).collect()
    };
    if items.is_empty() {
        return Err(msg!("선택된 항목이 없습니다.", "Nothing is selected."));
    }

    let report = tauri::async_runtime::spawn_blocking(move || {
        let exclusions = crate::settings::load().exclusions;
        let (ok, changed): (Vec<Ghost>, Vec<Ghost>) = items.into_iter().partition(|g| {
            crate::projects::still_removable(std::path::Path::new(&g.path), &exclusions)
        });
        let mut report = safety::process(&ok, &Uuid::new_v4().to_string(), !permanent);
        skip_changed(&mut report, changed);
        safety::audit_log(&report);
        report
    })
    .await
    .map_err(|e| e.to_string())?;

    let ok_count = report.items.iter().filter(|i| i.ok).count();
    if let Ok(mut store) = state.projects.lock() {
        for item in report.items.iter().filter(|i| i.ok) {
            store.remove(&item.id);
        }
    }
    if ok_count > 0 {
        crate::history::record(
            "ghost_cleanup",
            &crate::history::project_cleanup(ok_count, report.quarantined),
            report.reclaimed,
        );
    }
    Ok(report)
}

#[tauri::command]
pub async fn duplicate_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Option<Vec<String>>,
) -> Result<crate::duplicates::DuplicateReport, String> {
    let roots: Vec<PathBuf> = match roots {
        Some(r) if !r.is_empty() => r.into_iter().map(PathBuf::from).collect(),
        _ => vec![resolve_profile(None)],
    };
    crate::settings::check_roots(&roots)?;
    let exclusions = crate::settings::load().exclusions;
    let flag = begin(&state.duplicate_cancel)?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        let programs = crate::duplicates::program_folders();
        crate::duplicates::scan(&roots, &exclusions, &programs, &flag, |p| {
            let _ = app.emit("duplicate-progress", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    *state.duplicates.lock().map_err(|e| e.to_string())? = report.groups.clone();
    Ok(report)
}

/// 검사와, 옮기기 전에 내용을 다시 비교하는 일을 멈춘다.
#[tauri::command]
pub fn cancel_duplicate_scan(state: State<'_, AppState>) {
    stop(&state.duplicate_cancel);
}

/// 중복 파일은 되돌릴 수 있게 격리함으로만 옮긴다. 비교하는 중에 멈추면 아무것도 옮기지 않고 None.
#[tauri::command]
pub async fn delete_duplicates(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<Option<DeleteReport>, String> {
    let groups = state.duplicates.lock().map_err(|e| e.to_string())?.clone();
    let ids: std::collections::HashSet<String> = ids.into_iter().collect();
    let total: u64 =
        groups.iter().flat_map(|g| &g.files).filter(|f| ids.contains(&f.id)).map(|f| f.size).sum();
    if total == 0 {
        return Err(msg!("선택된 항목이 없습니다.", "Nothing is selected."));
    }
    let flag = begin(&state.duplicate_cancel)?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        let done = std::sync::atomic::AtomicU64::new(0);
        let (ok, kept) = crate::duplicates::split_removable(&groups, &ids, &flag, |n, path| {
            let bytes = done.fetch_add(n, Ordering::Relaxed) + n;
            let every = crate::duplicates::REPORT_EVERY;
            if bytes / every == (bytes - n) / every {
                return;
            }
            let _ = app.emit(
                "duplicate-progress",
                crate::duplicates::Progress { files: 0, bytes, total, current_path: path.into() },
            );
        })?;
        let mut report = safety::process(&ok, &Uuid::new_v4().to_string(), true);
        report.failed += kept.len() as u64;
        report.items.extend(kept.into_iter().map(|g| crate::models::DeleteOutcome {
            id: g.id,
            path: g.path,
            size: g.size,
            ok: false,
            message: msg!(
                "남길 파일이 없거나 내용이 달라져 옮기지 않았습니다.",
                "Not moved because no identical copy would remain."
            ),
        }));
        safety::audit_log(&report);
        Some(report)
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(report) = report else { return Ok(None) };

    let gone: Vec<&str> = report.items.iter().filter(|i| i.ok).map(|i| i.id.as_str()).collect();
    if let Ok(mut groups) = state.duplicates.lock() {
        for g in groups.iter_mut() {
            g.files.retain(|f| !gone.contains(&f.id.as_str()));
        }
    }
    if !gone.is_empty() {
        crate::history::record(
            "ghost_cleanup",
            &crate::history::duplicate_cleanup(gone.len()),
            report.reclaimed,
        );
    }
    Ok(Some(report))
}

#[tauri::command]
pub async fn app_list() -> Result<crate::uninstall::AppList, String> {
    tauri::async_runtime::spawn_blocking(crate::uninstall::list)
        .await
        .map_err(|e| e.to_string())
}

/// 앱이 등록한 공식 제거 프로그램을 연다.
#[tauri::command]
pub async fn app_uninstall(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let app = tauri::async_runtime::spawn_blocking(move || {
        let app = crate::uninstall::find_app(&id).ok_or_else(|| {
            msg!("이미 제거된 앱입니다. 목록을 새로 고치세요.", "This app is already gone. Refresh the list.")
        })?;
        crate::uninstall::launch(&app)?;
        Ok::<_, String>(app)
    })
    .await
    .map_err(|e| e.to_string())??;
    state.leftovers.lock().map_err(|e| e.to_string())?.clear();
    *state.removing.lock().map_err(|e| e.to_string())? = Some(app);
    Ok(())
}

#[tauri::command]
pub async fn app_installed(id: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || crate::uninstall::find_app(&id).is_some())
        .await
        .map_err(|e| e.to_string())
}

fn removed_app(state: &State<'_, AppState>) -> Result<InstalledApp, String> {
    let app = state.removing.lock().map_err(|e| e.to_string())?.clone();
    app.ok_or_else(|| msg!("먼저 앱을 제거하세요.", "Uninstall an app first."))
}

#[tauri::command]
pub async fn app_leftovers(
    state: State<'_, AppState>,
) -> Result<crate::uninstall::Leftovers, String> {
    let app = removed_app(&state)?;
    let found = tauri::async_runtime::spawn_blocking(move || {
        crate::uninstall::leftovers(&app, &crate::settings::load().exclusions)
    })
    .await
    .map_err(|e| e.to_string())??;
    *state.leftovers.lock().map_err(|e| e.to_string())? =
        found.items.iter().map(|g| (g.id.clone(), g.clone())).collect();
    Ok(found)
}

/// 남은 폴더는 되돌릴 수 있게 격리함으로만 옮긴다.
#[tauri::command]
pub async fn delete_leftovers(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<DeleteReport, String> {
    let app = removed_app(&state)?;
    let items: Vec<Ghost> = {
        let store = state.leftovers.lock().map_err(|e| e.to_string())?;
        ids.iter().filter_map(|id| store.get(id).cloned()).collect()
    };
    if items.is_empty() {
        return Err(msg!("선택된 항목이 없습니다.", "Nothing is selected."));
    }
    let report = tauri::async_runtime::spawn_blocking(move || {
        // 그사이 앱을 다시 설치했을 수 있다.
        let (now, _) = crate::uninstall::current(&app, &crate::settings::load().exclusions)?;
        let (ok, changed): (Vec<Ghost>, Vec<Ghost>) =
            items.into_iter().partition(|g| now.contains(&PathBuf::from(&g.path)));
        let mut report = safety::process(&ok, &Uuid::new_v4().to_string(), true);
        skip_changed(&mut report, changed);
        safety::audit_log(&report);
        Ok::<_, String>(report)
    })
    .await
    .map_err(|e| e.to_string())??;

    let ok_count = report.items.iter().filter(|i| i.ok).count();
    if let Ok(mut store) = state.leftovers.lock() {
        for item in report.items.iter().filter(|i| i.ok) {
            store.remove(&item.id);
        }
    }
    if ok_count > 0 {
        crate::history::record(
            "ghost_cleanup",
            &crate::history::leftover_cleanup(ok_count),
            report.reclaimed,
        );
    }
    Ok(report)
}

/// 검사한 뒤 바뀐 폴더를 실패로 적는다.
fn skip_changed(report: &mut DeleteReport, changed: Vec<Ghost>) {
    report.failed += changed.len() as u64;
    report.items.extend(changed.into_iter().map(|g| crate::models::DeleteOutcome {
        id: g.id,
        path: g.path,
        size: g.size,
        ok: false,
        message: msg!(
            "검사한 뒤 폴더가 바뀌어 건너뛰었습니다. 다시 검사하세요.",
            "The folder changed after the scan, so it was skipped. Scan again."
        ),
    }));
}

#[tauri::command]
pub fn get_settings() -> crate::settings::Settings {
    crate::settings::load()
}

#[tauri::command]
pub fn add_exclusion(path: String) -> Result<crate::settings::Settings, String> {
    let mut s = crate::settings::load();
    let norm = path.trim().to_string();
    if !norm.is_empty() && !s.exclusions.iter().any(|e| e.eq_ignore_ascii_case(&norm)) {
        s.exclusions.push(norm);
        crate::settings::save(&s)?;
    }
    Ok(s)
}

#[tauri::command]
pub fn remove_exclusion(path: String) -> Result<crate::settings::Settings, String> {
    let mut s = crate::settings::load();
    s.exclusions
        .retain(|e| !e.eq_ignore_ascii_case(path.trim()));
    crate::settings::save(&s)?;
    Ok(s)
}

#[tauri::command]
pub fn set_threshold(threshold_mb: u64) -> Result<crate::settings::Settings, String> {
    let mut s = crate::settings::load();
    s.large_file_threshold_mb = threshold_mb.max(1);
    crate::settings::save(&s)?;
    Ok(s)
}

#[tauri::command]
pub fn set_scan_roots(roots: Vec<String>) -> Result<crate::settings::Settings, String> {
    let mut s = crate::settings::load();
    s.scan_roots = roots;
    crate::settings::save(&s)?;
    Ok(s)
}

#[tauri::command]
pub fn set_ai(
    provider: String,
    model: String,
    base_url: Option<String>,
    api_key: Option<String>,
) -> Result<crate::settings::Settings, String> {
    crate::ai::configure(&provider, &model, base_url.as_deref(), api_key.as_deref())
}

#[tauri::command]
pub async fn ai_cli_status() -> Result<Vec<crate::ai::cli::CliStatus>, String> {
    tauri::async_runtime::spawn_blocking(crate::ai::cli::status_all)
        .await
        .map_err(|e| e.to_string())
}

/// 저장된 키가 있는 연결 방식의 이름만 돌려준다. 키 값은 화면으로 보내지 않는다.
#[tauri::command]
pub fn ai_key_status() -> Vec<&'static str> {
    crate::ai::providers_with_key()
}

#[tauri::command]
pub async fn ai_test() -> Result<String, String> {
    crate::ai::test().await
}

#[tauri::command]
pub fn set_language(language: String) -> Result<crate::settings::Settings, String> {
    let mut s = crate::settings::load();
    s.language = if language == "en" { "en".to_string() } else { "ko".to_string() };
    crate::settings::save(&s)?;
    crate::lang::set(&s.language);
    Ok(s)
}

#[tauri::command]
pub fn defender_available() -> bool {
    crate::defender::defender_exe().is_some()
}

#[tauri::command]
pub async fn virus_scan(
    state: State<'_, AppState>,
    ids: Vec<String>,
    use_defender: bool,
) -> Result<Vec<crate::defender::ThreatResult>, String> {
    let paths: Vec<String> = {
        let store = state.ghosts.lock().map_err(|e| e.to_string())?;
        ids.iter()
            .filter_map(|id| store.get(id).map(|g| g.path.clone()))
            .collect()
    };
    if paths.is_empty() {
        return Err(msg!("검사할 항목이 없습니다.", "Nothing to scan."));
    }
    let results = tauri::async_runtime::spawn_blocking(move || {
        crate::defender::scan_paths(&paths, use_defender, 20)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(results)
}

fn write_sized(path: &std::path::PathBuf, size: u64, age_days: u64) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    file.set_len(size).map_err(|e| e.to_string())?;
    if age_days > 0 {
        let when = std::time::SystemTime::now()
            - std::time::Duration::from_secs(age_days * 86400);
        let _ = file.set_modified(when);
    }
    Ok(())
}

#[tauri::command]
pub fn seed_demo() -> Result<Vec<String>, String> {
    let home = dirs::home_dir().ok_or_else(|| msg!("홈 디렉터리를 찾을 수 없습니다", "Home folder not found"))?;
    let mut created: Vec<String> = Vec::new();

    if let Some(local) = dirs::data_local_dir() {
        let orphan = local.join("GhostDemoApp").join("Cache");
        let files = [
            ("blob_001.dat", 28u64 * 1024 * 1024),
            ("blob_002.dat", 18u64 * 1024 * 1024),
            ("session.tmp", 9u64 * 1024 * 1024),
        ];
        for (name, size) in files {
            let p = orphan.join(name);
            write_sized(&p, size, 240)?;
            created.push(p.to_string_lossy().to_string());
        }
    }

    let demo_dir = home.join("Hauntless_Demo");
    let demos = [
        ("legacy_model_v3.gguf", 320u64 * 1024 * 1024),
        ("dataset_backup.zip", 180u64 * 1024 * 1024),
        ("old_screencast.mp4", 140u64 * 1024 * 1024),
    ];
    for (name, size) in demos {
        let p = demo_dir.join(name);
        write_sized(&p, size, 400)?;
        created.push(p.to_string_lossy().to_string());
    }

    let temp = std::env::temp_dir().join("ghost_demo_stale.tmp");
    write_sized(&temp, 12 * 1024 * 1024, 30)?;
    created.push(temp.to_string_lossy().to_string());

    Ok(created)
}
