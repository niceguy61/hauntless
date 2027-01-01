use std::collections::HashSet;

#[derive(Debug, Clone, Default)]
pub struct InstalledApp {
    /// 레지스트리 위치(`HKLM\...\키 이름`). 같은 앱을 다시 찾을 때 쓴다.
    pub id: String,
    pub name: String,
    pub install_location: Option<String>,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub icon: Option<String>,
    pub uninstall: Option<String>,
    pub size_kb: u64,
    pub msi: bool,
    /// Windows 설정의 앱 목록에도 나오지 않는 구성 요소나 업데이트.
    pub hidden: bool,
}

#[cfg(windows)]
mod platform {
    use super::InstalledApp;
    use winreg::enums::*;
    use winreg::RegKey;

    fn collect_from(hive: &RegKey, hive_name: &str, sub: &str, out: &mut Vec<InstalledApp>) {
        if let Ok(key) = hive.open_subkey(sub) {
            for name in key.enum_keys().filter_map(Result::ok) {
                if let Ok(sub_key) = key.open_subkey(&name) {
                    if let Ok(display) = sub_key.get_value::<String, _>("DisplayName") {
                        if display.trim().is_empty() {
                            continue;
                        }
                        let text = |key: &str| {
                            sub_key.get_value::<String, _>(key).ok().filter(|s| !s.trim().is_empty())
                        };
                        let number = |key: &str| sub_key.get_value::<u32, _>(key).unwrap_or(0);
                        out.push(InstalledApp {
                            id: format!(r"{hive_name}\{sub}\{name}"),
                            name: display,
                            install_location: text("InstallLocation"),
                            publisher: text("Publisher"),
                            version: text("DisplayVersion"),
                            icon: text("DisplayIcon"),
                            uninstall: text("UninstallString"),
                            size_kb: number("EstimatedSize") as u64,
                            msi: number("WindowsInstaller") == 1,
                            hidden: number("SystemComponent") == 1
                                || text("ParentKeyName").is_some()
                                || text("ReleaseType").is_some_and(|t| t.contains("Update")),
                        });
                    }
                }
            }
        }
    }

    pub fn installed_apps() -> Vec<InstalledApp> {
        let mut apps: Vec<InstalledApp> = Vec::new();
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        collect_from(
            &hklm,
            "HKLM",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            &mut apps,
        );
        collect_from(
            &hklm,
            "HKLM",
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
            &mut apps,
        );
        collect_from(
            &hkcu,
            "HKCU",
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            &mut apps,
        );
        apps
    }
}

#[cfg(not(windows))]
mod platform {
    use super::InstalledApp;
    pub fn installed_apps() -> Vec<InstalledApp> {
        Vec::new()
    }
}

pub fn installed_apps() -> Vec<InstalledApp> {
    platform::installed_apps()
}

pub fn supports_inventory() -> bool {
    cfg!(windows)
}

pub fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn known_name_tokens(apps: &[InstalledApp]) -> HashSet<String> {
    let mut set = HashSet::new();
    for app in apps {
        let n = normalize(&app.name);
        if n.len() >= 3 {
            set.insert(n);
        }
        for token in app.name.split(|c: char| !c.is_alphanumeric()) {
            let t = normalize(token);
            if t.len() >= 4 {
                set.insert(t);
            }
        }
        if let Some(loc) = &app.install_location {
            for token in loc.split(['\\', '/']) {
                let t = normalize(token);
                if t.len() >= 4 {
                    set.insert(t);
                }
            }
        }
    }
    set
}
