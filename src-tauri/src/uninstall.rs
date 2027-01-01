//! 앱의 공식 제거 프로그램을 실행하고, 제거가 끝난 뒤 그 앱이 남긴 폴더를 찾는다.
//! 앱을 직접 지우지 않으며, 레지스트리도 바꾸지 않는다.

use crate::models::{Ghost, GhostKind, RiskLevel};
use crate::safety::is_protected;
use crate::scanner::inventory::{normalize, InstalledApp};
use crate::scanner::{inventory, orphans::is_safe_name, pace, walk::dir_stats};
use crate::settings::{is_excluded, is_within};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 여러 앱이 함께 쓰는 이름이라 어느 앱의 폴더인지 알 수 없다.
const GENERIC: &[&str] = &[
    "app", "apps", "application", "bin", "cache", "client", "common", "data", "desktop", "electron",
    "games", "icon", "install", "installer", "java", "launcher", "main", "program", "programfiles",
    "programfilesx86", "programs", "setup", "software", "tools", "unins000", "uninst", "uninstall",
    "uninstaller", "update", "updater", "users",
];
const COMPANY_WORDS: &[&str] = &[
    "inc", "llc", "ltd", "limited", "gmbh", "corp", "corporation", "co", "company", "bv", "ag", "sa",
    "srl", "sro", "pty", "ab", "the",
];

#[derive(Debug, Serialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// 앱이 등록한 크기. 0이면 등록하지 않았다.
    pub size: u64,
    /// 마지막으로 쓴 때. 기록이 없으면 None.
    pub last_used: Option<i64>,
    pub running: bool,
}

#[derive(Debug, Serialize)]
pub struct AppList {
    pub supported: bool,
    pub apps: Vec<AppEntry>,
}

#[derive(Debug, Default, Serialize)]
pub struct Leftovers {
    pub items: Vec<Ghost>,
    /// 남아 있지만 보호된 위치라 이 앱이 옮기지 않는 폴더.
    pub blocked: Vec<String>,
}

pub fn list() -> AppList {
    let found: Vec<InstalledApp> = inventory::installed_apps()
        .into_iter()
        .filter(|a| !a.hidden && a.uninstall.is_some() && normalize(&a.name) != "hauntless")
        .collect();
    let used = crate::last_used::last_used(&found);
    let running = crate::last_used::running_apps(&found);
    let mut apps: Vec<AppEntry> = found
        .into_iter()
        .map(|a| AppEntry {
            last_used: used.get(&a.id).copied(),
            running: running.contains(&a.id),
            id: a.id,
            name: a.name.trim().to_string(),
            publisher: a.publisher,
            version: a.version,
            size: a.size_kb * 1024,
        })
        .collect();
    apps.sort_by_key(|a| a.name.to_lowercase());
    AppList { supported: inventory::supports_inventory(), apps }
}

pub fn find_app(id: &str) -> Option<InstalledApp> {
    inventory::installed_apps().into_iter().find(|a| a.id == id)
}

/// 제거 프로그램을 띄우기만 한다. 끝났는지는 앱 목록에서 사라졌는지로 확인한다.
pub fn launch(app: &InstalledApp) -> Result<(), String> {
    let (exe, args) = command(app, |p| p.is_file()).ok_or_else(|| {
        msg!(
            "이 앱의 제거 프로그램을 찾을 수 없습니다. Windows 설정의 앱 목록에서 제거해 보세요.",
            "This app's uninstaller could not be found. Try removing it from Apps in Windows Settings."
        )
    })?;
    open(&exe, &args)
}

fn system32() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32")
}

/// winget은 실행 별칭이라 파일이 있는지 확인할 수 없다. 없으면 실행할 때 오류가 난다.
fn winget() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Microsoft").join("WindowsApps").join("winget.exe"))
}

/// 실행할 파일과 인자. 전체 경로로 적힌 실제 파일이나 Windows의 msiexec, rundll32, winget만 받는다.
fn command(app: &InstalledApp, exists: impl Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let key = app.id.rsplit('\\').next().unwrap_or_default();
    if app.msi && key.starts_with('{') && key.ends_with('}') {
        return Some((system32().join("msiexec.exe"), format!("/x{key}")));
    }
    let line = expand_env(app.uninstall.as_deref()?.trim());
    let (exe, args) = split_command(&line, &exists)?;
    Some((exe, args.trim().to_string()))
}

fn split_command(line: &str, exists: &impl Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let usable = |s: &str| {
        let low = s.to_lowercase();
        for tool in ["msiexec", "rundll32"] {
            if low == tool || low == format!("{tool}.exe") {
                return Some(system32().join(format!("{tool}.exe")));
            }
        }
        if low == "winget" || low == "winget.exe" {
            return winget();
        }
        let p = PathBuf::from(s);
        let program = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        (program && is_absolute(s) && exists(&p)).then_some(p)
    };
    if let Some(rest) = line.strip_prefix('"') {
        let (exe, args) = rest.split_once('"')?;
        return usable(exe).map(|p| (p, args.to_string()));
    }
    // 따옴표 없이 공백이 든 경로도 많다. 실제로 있는 파일이 나올 때까지 늘려 본다.
    let ends = line.match_indices(' ').map(|(i, _)| i).chain([line.len()]);
    ends.into_iter().find_map(|i| usable(&line[..i]).map(|p| (p, line[i..].to_string())))
}

fn is_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// `%ProgramFiles%` 같은 환경 변수를 바꾼다. 없는 변수는 그대로 둔다.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%').and_then(|(name, tail)| Some((std::env::var(name).ok()?, tail))) {
            Some((value, tail)) => {
                out.push_str(&value);
                rest = tail;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

/// Windows 설정처럼 실행한다. 관리자 권한이 필요하면 Windows가 직접 물어본다.
#[cfg(windows)]
fn open(exe: &Path, args: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: isize,
            verb: *const u16,
            file: *const u16,
            args: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }
    const SW_SHOWNORMAL: i32 = 1;
    const ACCESS_DENIED: isize = 5;
    let wide = |s: &OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file, args) = (wide(OsStr::new("open")), wide(exe.as_os_str()), wide(OsStr::new(args)));
    let dir = wide(exe.parent().unwrap_or(exe).as_os_str());
    let code = unsafe {
        ShellExecuteW(0, verb.as_ptr(), file.as_ptr(), args.as_ptr(), dir.as_ptr(), SW_SHOWNORMAL)
    };
    match code {
        33.. => Ok(()),
        ACCESS_DENIED => Err(msg!(
            "관리자 권한을 허용하지 않아 제거를 시작하지 않았습니다.",
            "Uninstall did not start because administrator access was not allowed."
        )),
        _ => Err(msg!(
            "제거 프로그램을 실행하지 못했습니다 (코드 {code}).",
            "Could not start the uninstaller (code {code})."
        )),
    }
}

#[cfg(not(windows))]
fn open(_exe: &Path, _args: &str) -> Result<(), String> {
    Err(msg!("Windows에서만 쓸 수 있습니다.", "Only available on Windows."))
}

/// 앱이 데이터를 두는 폴더들.
fn data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(local) = dirs::data_local_dir() {
        roots.push(local.join("Programs"));
        roots.push(local);
    }
    roots.extend(dirs::config_dir());
    roots.extend(dirs::home_dir().map(|h| h.join("AppData").join("LocalLow")));
    roots
}

/// 제거한 앱이 남긴 폴더. `app`은 제거하기 전에 읽어 둔 정보다.
pub fn leftovers(app: &InstalledApp, exclusions: &[String]) -> Result<Leftovers, String> {
    let (found, blocked) = current(app, exclusions)?;
    let sizes = pace::run(&found, || found.iter().map(|p| dir_stats(p)).collect::<Vec<_>>());
    let mut items: Vec<Ghost> = found
        .iter()
        .zip(sizes)
        .map(|(p, (size, files))| Ghost {
            id: uuid::Uuid::new_v4().to_string(),
            kind: GhostKind::AppLeftover,
            name: p.file_name().unwrap_or_default().to_string_lossy().to_string(),
            path: p.to_string_lossy().to_string(),
            size,
            file_count: files,
            is_dir: true,
            risk: RiskLevel::Caution,
            confidence: 70,
            reason: msg!("{}이(가) 쓰던 폴더로 보입니다.", "Looks like a folder used by {}.", app.name),
            modified: std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64),
        })
        .collect();
    items.sort_by_key(|g| std::cmp::Reverse(g.size));
    Ok(Leftovers { items, blocked: blocked.iter().map(|p| p.to_string_lossy().to_string()).collect() })
}

/// 지금도 남은 폴더로 볼 수 있는 경로. 옮기기 직전에 다시 확인할 때도 쓴다.
pub fn current(
    app: &InstalledApp,
    exclusions: &[String],
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let others = inventory::installed_apps();
    if others.iter().any(|a| a.id == app.id) {
        return Err(msg!(
            "앱이 아직 설치되어 있어 남은 폴더를 찾지 않았습니다.",
            "The app is still installed, so leftovers were not searched."
        ));
    }
    // 목록을 읽지 못했다면 다른 앱의 폴더인지 확인할 수 없다.
    if others.is_empty() {
        return Err(msg!("설치된 앱 목록을 읽지 못했습니다.", "Could not read the list of installed apps."));
    }
    let home = dirs::home_dir().ok_or_else(|| msg!("홈 폴더를 찾을 수 없습니다.", "Home folder not found."))?;
    let mut keep = vec![crate::settings::settings_dir()];
    keep.extend(
        [dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::audio_dir()]
            .into_iter()
            .flatten(),
    );
    Ok(candidates(app, &others, &data_roots(), &home, &keep, exclusions))
}

fn candidates(
    app: &InstalledApp,
    others: &[InstalledApp],
    roots: &[PathBuf],
    home: &Path,
    keep: &[PathBuf],
    exclusions: &[String],
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let keys = names(app);
    let taken: HashSet<String> = others
        .iter()
        .flat_map(|o| {
            let words = o.name.split(|c: char| !c.is_alphanumeric()).map(normalize).collect::<Vec<_>>();
            names(o).into_iter().chain(words).chain(publishers(o))
        })
        .collect();
    let locations: Vec<PathBuf> = others.iter().filter_map(location).collect();

    let usable = |p: &Path| {
        // 바로가기(정션)는 다른 곳을 가리키므로 다루지 않는다.
        std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
            && !is_excluded(p, exclusions)
            && !roots.iter().any(|r| is_within(r, p))
            && !is_within(home, p)
            && !keep.iter().any(|k| is_within(k, p))
            && !locations.iter().any(|l| is_within(l, p) || is_within(p, l))
    };
    let named = |p: &Path| {
        let raw = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        let name = normalize(&raw);
        let base = name.strip_suffix("updater").unwrap_or(&name);
        !is_safe_name(&raw)
            && (keys.contains(&name) || keys.contains(base))
            && !taken.contains(&name)
            && !taken.contains(base)
    };

    let mut found: Vec<PathBuf> = Vec::new();
    let mut blocked: Vec<PathBuf> = Vec::new();
    if let Some(dir) = location(app) {
        let home_of_app = named(&dir) || own_programs(app).iter().any(|p| p.parent() == Some(&dir));
        if home_of_app && dir.components().count() > 2 && usable(&dir) {
            if is_protected(&dir) { blocked.push(dir) } else { found.push(dir) }
        }
    }
    let makers = publishers(app);
    for root in roots {
        for dir in subfolders(root) {
            if named(&dir) {
                found.push(dir);
            } else if makers.contains(&normalize(&dir.file_name().unwrap_or_default().to_string_lossy())) {
                found.extend(subfolders(&dir).into_iter().filter(|d| named(d)));
            }
        }
    }
    found.retain(|p| usable(p) && !is_protected(p));
    (crate::settings::dedupe_roots(&found), blocked)
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|r| r.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.is_dir()).collect())
        .unwrap_or_default()
}

pub fn location(app: &InstalledApp) -> Option<PathBuf> {
    let s = expand_env(app.install_location.as_deref()?.trim().trim_matches('"'));
    let s = s.trim_end_matches(['\\', '/']);
    (!s.is_empty()).then(|| PathBuf::from(s)).filter(|p| p.is_absolute())
}

fn icon_path(app: &InstalledApp) -> Option<String> {
    let icon = expand_env(app.icon.as_deref()?.trim());
    let path = match icon.rsplit_once(',') {
        Some((p, n)) if n.trim().parse::<i32>().is_ok() => p.to_string(),
        _ => icon,
    };
    Some(path.trim().trim_matches('"').to_string())
}

/// 앱이 등록한 실행 파일들. 설치 폴더가 정말 그 앱의 폴더인지 확인할 때 쓴다.
fn own_programs(app: &InstalledApp) -> Vec<PathBuf> {
    // 제거한 뒤에는 파일이 없으므로 있는지 따지지 않고 경로만 읽는다.
    let uninstaller = app.uninstall.as_deref().and_then(|u| {
        let u = expand_env(u.trim());
        let u = u.trim_start_matches('"');
        let end = u.to_lowercase().find(".exe")? + 4;
        u.get(..end).map(PathBuf::from)
    });
    icon_path(app).map(PathBuf::from).into_iter().chain(uninstaller).collect()
}

fn publishers(app: &InstalledApp) -> HashSet<String> {
    let words: Vec<String> = app
        .publisher
        .iter()
        .flat_map(|p| p.split(|c: char| !c.is_alphanumeric()))
        .map(normalize)
        .filter(|w| !w.is_empty() && !COMPANY_WORDS.contains(&w.as_str()))
        .collect();
    let first = words.first().filter(|w| w.chars().count() >= 4).cloned();
    // Microsoft 폴더에는 Windows가 쓰는 데이터가 섞여 있어 들여다보지 않는다.
    [Some(words.concat()), first]
        .into_iter()
        .flatten()
        .filter(|n| n.chars().count() >= 2 && n != "microsoft" && n != "windows")
        .collect()
}

/// 앱 폴더에 쓰일 만한 이름들. 이름 전체가 같을 때만 맞는 것으로 본다.
pub fn names(app: &InstalledApp) -> HashSet<String> {
    let mut out: Vec<String> = Vec::new();
    let plain = app.name.split('(').next().unwrap_or_default().trim();
    let mut words: Vec<&str> = plain.split_whitespace().collect();
    out.push(words.concat());
    while words.len() > 1
        && words.last().is_some_and(|w| {
            let low = w.trim_start_matches(['v', 'V']).to_lowercase();
            low.starts_with(|c: char| c.is_ascii_digit())
                || ["-", "version", "x64", "x86", "bit"].contains(&w.to_lowercase().as_str())
        })
    {
        words.pop();
    }
    out.push(words.concat());
    // "Mozilla Firefox"의 데이터는 Mozilla\Firefox에 있다.
    if words.len() > 1 && publishers(app).contains(&normalize(words[0])) {
        out.push(words[1..].concat());
    }
    let key = app.id.rsplit('\\').next().unwrap_or_default();
    if !key.starts_with('{') {
        out.push(key.trim_end_matches("_is1").to_string());
    }
    if let Some(icon) = icon_path(app).filter(|p| !p.to_lowercase().contains(r"\windows\")) {
        let file = icon.rsplit(['\\', '/']).next().unwrap_or_default();
        if let Some((stem, ext)) = file.rsplit_once('.') {
            if ext.eq_ignore_ascii_case("exe") {
                out.push(stem.to_string());
            }
        }
    }
    out.iter()
        .map(|s| normalize(s))
        .filter(|s| s.chars().count() >= 3 && !GENERIC.contains(&s.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, publisher: &str, key: &str) -> InstalledApp {
        InstalledApp {
            id: format!(r"HKCU\Software\Uninstall\{key}"),
            name: name.into(),
            publisher: Some(publisher.into()),
            ..Default::default()
        }
    }

    fn rel(base: &Path, found: &[PathBuf]) -> Vec<String> {
        let mut v: Vec<String> = found
            .iter()
            .map(|p| p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        v.sort();
        v
    }

    struct Dirs(PathBuf);
    impl Dirs {
        fn new(dirs: &[&str]) -> Self {
            let b = std::env::temp_dir().join(format!("hauntless-uninstall-{}", uuid::Uuid::new_v4()));
            for d in dirs {
                std::fs::create_dir_all(b.join(d)).unwrap();
            }
            Self(b)
        }
        fn find(&self, app: &InstalledApp, others: &[InstalledApp], ex: &[String]) -> Vec<String> {
            let roots = ["h/Local/Programs", "h/Local", "h/Roaming"].map(|r| self.0.join(r));
            let (found, _) =
                candidates(app, others, &roots, &self.0.join("h"), &[self.0.join("h/Docs")], ex);
            rel(&self.0, &found)
        }
    }
    impl Drop for Dirs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reads_uninstall_commands() {
        let run = |line: &str| {
            let a = InstalledApp { uninstall: Some(line.into()), ..app("A", "B", "A") };
            command(&a, |p| p == Path::new(r"C:\Program Files\A b\un.exe"))
        };
        let exe = PathBuf::from(r"C:\Program Files\A b\un.exe");
        assert_eq!(run(r#""C:\Program Files\A b\un.exe" /S x"#), Some((exe.clone(), "/S x".into())));
        assert_eq!(run(r"C:\Program Files\A b\un.exe /S"), Some((exe.clone(), "/S".into())));
        assert_eq!(run(r"C:\Program Files\A b\un.exe"), Some((exe, String::new())));
        let (msi, args) = run("MsiExec.exe /I{1}").unwrap();
        assert_eq!((msi, args.as_str()), (system32().join("msiexec.exe"), "/I{1}"));
        let (exe, args) = run("winget uninstall --product-code jq").unwrap();
        assert!(exe.ends_with("WindowsApps/winget.exe") && args == "uninstall --product-code jq");
        for bad in [r"C:\gone\un.exe /S", "un.exe", "cmd /c del x", "", "\"", r#""C:\a.bat""#] {
            assert_eq!(run(bad), None, "{bad}");
        }
        let a = InstalledApp { msi: true, ..app("A", "B", "{11-22}") };
        assert_eq!(command(&a, |_| false).unwrap().1, "/x{11-22}");
    }

    #[test]
    fn names_ignore_versions_and_generic_words() {
        let n = |a: &InstalledApp| {
            let mut v: Vec<_> = names(a).into_iter().collect();
            v.sort();
            v
        };
        assert_eq!(n(&app("7-Zip 24.08 (x64)", "Igor Pavlov", "7-Zip")), ["7zip", "7zip2408"]);
        assert_eq!(
            n(&app("Mozilla Firefox (x64 ko)", "Mozilla", "{1}")),
            ["firefox", "mozillafirefox"]
        );
        let code = InstalledApp {
            icon: Some(r"C:\x\Code.exe,0".into()),
            ..app("Microsoft Visual Studio Code (User)", "Microsoft Corporation", "{1}_is1")
        };
        assert_eq!(n(&code), ["code", "microsoftvisualstudiocode"]);
        assert!(n(&app("Setup", "x", "{1}")).is_empty());
    }

    #[test]
    fn finds_only_folders_of_the_removed_app() {
        let d = Dirs::new(&[
            "h/Local/slack", "h/Local/slack-updater", "h/Roaming/Slack", "h/Roaming/Slack Notes",
            "h/Local/Slack Technologies/Slack", "h/Local/Slack Technologies/Other", "h/Local/Temp",
            "h/Local/Discord",
        ]);
        let slack = app("Slack", "Slack Technologies Inc.", "slack");
        assert_eq!(
            d.find(&slack, &[app("Discord", "Discord Inc.", "Discord")], &[]),
            ["h/Local/Slack Technologies/Slack", "h/Local/slack", "h/Local/slack-updater", "h/Roaming/Slack"]
        );
        let ex = [d.0.join("h/Roaming/Slack").to_string_lossy().to_string()];
        assert!(!d.find(&slack, &[], &ex).contains(&"h/Roaming/Slack".to_string()));
        // 이름이 겹치는 앱이 아직 설치되어 있으면 그 앱의 폴더일 수 있다.
        assert!(d.find(&slack, &[app("Slack Beta", "x", "{9}")], &[]).is_empty());
        assert!(d.find(&slack, &[app("Huddle", "Slack", "{9}")], &[]).is_empty());
    }

    #[test]
    fn shared_folders_are_never_offered() {
        let d = Dirs::new(&[
            "h/Local/Google/Chrome", "h/Local/Google/Drive", "h/Local/Microsoft/Teams", "h/Local/Temp",
            "h/Roaming/Mozilla",
        ]);
        assert_eq!(d.find(&app("Google Chrome", "Google LLC", "{1}"), &[], &[]), ["h/Local/Google/Chrome"]);
        assert!(d.find(&app("Google", "Google LLC", "Google"), &[], &[]).is_empty());
        assert!(d.find(&app("Microsoft Teams", "Microsoft Corporation", "{1}"), &[], &[]).is_empty());
        assert!(d.find(&app("Temp", "x", "Temp"), &[], &[]).is_empty());
    }

    #[test]
    fn install_folder_must_belong_to_the_app() {
        let d = Dirs::new(&["apps/Foo", "apps/Bar/plugins", "h/Docs", "h/Local", "misc"]);
        let at = |dir: &str| InstalledApp {
            install_location: Some(format!("{}/", d.0.join(dir).display())),
            ..app("Foo", "x", "{1}")
        };
        assert_eq!(d.find(&at("apps/Foo"), &[], &[]), ["apps/Foo"]);
        // 이름이 다르면 등록된 실행 파일이 그 안에 있어야 한다.
        assert!(d.find(&at("misc"), &[], &[]).is_empty());
        let with_exe = InstalledApp {
            uninstall: Some(format!("\"{}\" /S", d.0.join("misc/un.exe").display())),
            ..at("misc")
        };
        assert_eq!(d.find(&with_exe, &[], &[]), ["misc"]);
        // 다른 앱이 들어 있는 폴더, 사용자 폴더와 그 위 폴더는 뺀다.
        for dir in ["apps", "h", "h/Docs", "h/Local", ""] {
            let a = InstalledApp {
                uninstall: Some(d.0.join(dir).join("un.exe").display().to_string()),
                ..at(dir)
            };
            let bar = InstalledApp { name: "Bar".into(), ..at("apps/Bar") };
            assert!(d.find(&a, &[bar], &[]).is_empty(), "{dir}");
        }
    }

    /// 이 PC에 설치된 앱의 제거 명령을 읽을 수 있는지 본다. 읽기만 하고 아무것도 실행하지 않는다.
    #[test]
    #[ignore]
    fn real_apps_have_readable_commands() {
        let all = inventory::installed_apps();
        let shown: Vec<_> = all.iter().filter(|a| !a.hidden && a.uninstall.is_some()).collect();
        let bad: Vec<_> =
            shown.iter().filter(|a| command(a, |p| p.is_file()).is_none()).collect();
        println!("all {}, listed {}, unreadable {}", all.len(), shown.len(), bad.len());
        for a in bad {
            println!("- {}: {:?}", a.name, a.uninstall);
        }
        assert!(!shown.is_empty());
    }
}
