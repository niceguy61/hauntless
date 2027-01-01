#[macro_use]
mod lang;

mod ai;
mod autofix;
mod commands;
mod defender;
mod deps;
mod dev_env;
mod docker;
mod duplicates;
mod history;
mod install_guard;
mod last_used;
mod metrics;
mod mft;
mod models;
mod origin;
mod osv;
mod projects;
mod safety;
mod scanner;
mod secrets;
mod settings;
mod shell;
mod space;
mod system;
mod uninstall;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 관리자 권한으로 드라이브를 읽는 도우미로 실행된 경우. 창을 띄우지 않고 끝낸다.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == mft::HELPER_FLAG) {
        mft::helper(&args[1..]);
        return;
    }
    let _ = dotenvy::dotenv();
    lang::set(&settings::load().language);
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(commands::AppState::default())
        .manage(crate::metrics::SysState::new())
        .on_window_event(|window, event| {
            use tauri::Manager;
            if let tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed = event {
                window.state::<commands::AppState>().cancel_all();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_profile,
            commands::scan,
            commands::cancel_scan,
            commands::delete_ghosts,
            commands::list_quarantine,
            commands::restore_quarantine,
            commands::purge_quarantine,
            commands::reveal,
            commands::seed_demo,
            commands::explain_ghost,
            commands::list_drives,
            commands::trace_dep,
            commands::autofix,
            commands::get_settings,
            commands::add_exclusion,
            commands::remove_exclusion,
            commands::set_threshold,
            commands::set_scan_roots,
            commands::set_language,
            commands::set_ai,
            commands::ai_cli_status,
            commands::ai_key_status,
            commands::ai_test,
            commands::defender_available,
            commands::virus_scan,
            commands::cve_scan,
            commands::cancel_cve_scan,
            commands::secret_scan,
            commands::cancel_secret_scan,
            commands::space_scan,
            commands::cancel_space_scan,
            commands::space_view,
            commands::space_changes,
            commands::space_compare,
            commands::project_scan,
            commands::cancel_project_scan,
            commands::delete_projects,
            commands::duplicate_scan,
            commands::cancel_duplicate_scan,
            commands::delete_duplicates,
            commands::app_list,
            commands::app_uninstall,
            commands::app_installed,
            commands::app_leftovers,
            commands::delete_leftovers,
            commands::devenv_scan,
            commands::devenv_clean,
            commands::toolchains,
            commands::install_guard,
            commands::docker_status,
            commands::docker_df,
            commands::docker_start,
            commands::docker_prune,
            commands::docker_images,
            commands::docker_scout,
            commands::wsl_status,
            commands::system_stats,
            commands::history_list,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
