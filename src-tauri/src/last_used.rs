//! 앱을 마지막으로 쓴 때. Windows가 남기는 실행 기록(UserAssist)과 지금 실행 중인 프로그램을 읽는다.
//! 시작 메뉴, 작업 표시줄, 탐색기에서 연 기록만 남으므로 없다고 안 쓰는 앱이라고 볼 수는 없다.

use crate::scanner::inventory::{normalize, InstalledApp};
use crate::settings::is_within;
use crate::uninstall::{location, names};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// 실행한 프로그램의 경로나 이름과 마지막 실행 시각(유닉스 초).
type Run = (String, i64);

/// 1601년부터 1970년까지의 초.
const FILETIME_EPOCH: i64 = 11_644_473_600;
/// UserAssist 값에서 마지막 실행 시각의 위치.
const LAST_RUN: usize = 60;

/// 앱 id별 마지막 사용 시각. 기록이 없는 앱은 빠진다.
pub fn collect(apps: &[InstalledApp]) -> HashMap<String, i64> {
    let mut runs = history();
    runs.extend(running());
    assign(apps, &runs)
}

fn running() -> Vec<Run> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    if !cfg!(windows) {
        return Vec::new();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    sys.processes()
        .values()
        .filter_map(|p| Some((p.exe()?.to_string_lossy().to_string(), now)))
        .collect()
}

#[cfg(windows)]
fn history() -> Vec<Run> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    const BASE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    let Ok(base) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(BASE) else {
        return Vec::new();
    };
    base.enum_keys()
        .filter_map(Result::ok)
        .filter_map(|k| base.open_subkey(format!(r"{k}\Count")).ok())
        .flat_map(|k| {
            k.enum_values()
                .filter_map(Result::ok)
                .filter_map(|(name, value)| Some((known_folder(&rot13(&name)), last_run(&value.bytes)?)))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(not(windows))]
fn history() -> Vec<Run> {
    Vec::new()
}

/// 기록의 이름은 ROT13으로 적혀 있다.
#[cfg_attr(not(windows), allow(dead_code))]
fn rot13(s: &str) -> String {
    let turn = |c: char, a: u8| ((c as u8 - a + 13) % 26 + a) as char;
    s.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            _ => c,
        })
        .collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn last_run(data: &[u8]) -> Option<i64> {
    let raw = data.get(LAST_RUN..LAST_RUN + 8)?;
    let ticks = i64::from_le_bytes(raw.try_into().ok()?);
    Some(ticks / 10_000_000 - FILETIME_EPOCH).filter(|t| *t > 0)
}

/// `{폴더 GUID}\앱\a.exe`를 실제 경로로 바꾼다.
#[cfg_attr(not(windows), allow(dead_code))]
fn known_folder(s: &str) -> String {
    const FOLDERS: &[(&str, &str)] = &[
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", "ProgramW6432"),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", "ProgramFiles(x86)"),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", "SystemRoot"),
    ];
    FOLDERS
        .iter()
        .find_map(|(id, var)| Some(format!("{}{}", std::env::var(var).ok()?, s.strip_prefix(id)?)))
        .unwrap_or_else(|| s.to_string())
}

fn assign(apps: &[InstalledApp], runs: &[Run]) -> HashMap<String, i64> {
    let places: Vec<Option<PathBuf>> = apps
        .iter()
        .map(|a| location(a).filter(|p| p.components().count() > 2 && !is_shared(p)))
        .collect();
    let keys: Vec<_> = apps.iter().map(names).collect();
    let mut out: HashMap<String, i64> = HashMap::new();
    for (what, at) in runs {
        let file = what.rsplit(['\\', '/']).next().unwrap_or_default();
        let low = file.to_lowercase();
        // 설치하거나 제거한 것은 쓴 것이 아니다.
        if ["unins", "setup", "install", "update"].iter().any(|w| low.contains(w)) {
            continue;
        }
        // 설치 폴더가 겹치면 가장 안쪽 폴더의 앱이 쓴 것으로 본다.
        let depth = |i: usize| {
            places[i]
                .as_deref()
                .filter(|p| is_within(Path::new(what), p))
                .map(|p| p.components().count())
        };
        let best = (0..apps.len()).filter_map(depth).max();
        // 경로 대신 `com.squirrel.slack.slack` 같은 앱 id로 남기도 한다.
        let stem = low.strip_suffix(".exe").or(low.strip_suffix(".lnk")).unwrap_or(&low);
        let whole = normalize(stem);
        let last = normalize(stem.rsplit('.').next().unwrap_or_default());
        for (i, app) in apps.iter().enumerate() {
            let used = match best {
                Some(_) => depth(i) == best,
                None => keys[i].contains(&whole) || keys[i].contains(&last),
            };
            if used {
                let t = out.entry(app.id.clone()).or_insert(*at);
                *t = (*t).max(*at);
            }
        }
    }
    out
}

/// 여러 앱이 함께 들어 있는 폴더를 설치 위치로 잘못 등록한 앱이 있다.
fn is_shared(p: &Path) -> bool {
    let name = normalize(&p.file_name().unwrap_or_default().to_string_lossy());
    ["programfiles", "programfilesx86", "programs", "windows", "system32"].contains(&name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_records() {
        assert_eq!(rot13(r"P:\Ncc\Fynpx.rkr"), r"C:\App\Slack.exe");
        let mut data = vec![0u8; 72];
        assert_eq!(last_run(&data), None);
        data[60..68].copy_from_slice(&((FILETIME_EPOCH + 1_700_000_000) * 10_000_000).to_le_bytes());
        assert_eq!(last_run(&data), Some(1_700_000_000));
        assert_eq!(last_run(&data[..60]), None);
    }

    #[test]
    fn matches_runs_to_apps() {
        let base = std::env::temp_dir();
        let at = |p: &str| base.join(p).to_string_lossy().to_string();
        let app = |id: &str, name: &str, dir: Option<&str>| InstalledApp {
            id: id.into(),
            name: name.into(),
            install_location: dir.map(at),
            ..Default::default()
        };
        let apps = [
            app("{1}", "Suite", Some("suite")),
            app("{2}", "Suite Editor", Some("suite/editor")),
            app("{3}", "Slack", None),
            app("{4}", "Never", Some("never")),
            app("{5}", "Notes", None),
        ];
        let runs = [
            (at("suite/main.exe"), 10),
            (at("suite/editor/e.exe"), 30),
            ("com.squirrel.slack.slack".to_string(), 50),
            (at("menu/Slack.lnk"), 40),
            (at("never/unins000.exe"), 99),
            (at("menu/Notes Pro.lnk"), 99),
        ];
        let got = assign(&apps, &runs);
        assert_eq!((got.get("{1}"), got.get("{2}"), got.get("{3}")), (Some(&10), Some(&30), Some(&50)));
        assert_eq!((got.get("{4}"), got.get("{5}")), (None, None));
    }

    /// 이 PC에서 마지막 사용일을 몇 개나 알아내는지 본다. 읽기만 한다.
    #[test]
    #[ignore]
    fn real_last_used() {
        let apps: Vec<_> = crate::scanner::inventory::installed_apps()
            .into_iter()
            .filter(|a| !a.hidden && a.uninstall.is_some())
            .collect();
        let start = std::time::Instant::now();
        let (past, now) = (history(), running());
        let got = assign(&apps, &past);
        println!("records {}, running {}, apps {}", past.len(), now.len(), apps.len());
        println!("from records {}, with running {}", got.len(), collect(&apps).len());
        println!("took {:?}", start.elapsed());
    }
}
