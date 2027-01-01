//! 악성 패키지 설치를 막아 주는 외부 도구가 있는지, 어느 셸에서 켜져 있는지 본다.
//! 도구를 실행하거나 설치하지 않고 파일만 확인한다.

use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, PartialEq)]
pub struct GuardStatus {
    pub safe_chain: Option<String>,
    pub sfw: Option<String>,
    /// 이 PC에 있는 셸과 그 셸에서 Safe Chain이 켜져 있는지.
    pub shells: Vec<Shell>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Shell {
    pub name: &'static str,
    pub on: bool,
}

pub fn status() -> GuardStatus {
    let dirs = crate::ai::cli::search_dirs();
    let home = dirs::home_dir().unwrap_or_default();
    let find = |bin: &str, extra: &[PathBuf]| {
        let all: Vec<PathBuf> = dirs.iter().chain(extra).cloned().collect();
        crate::ai::cli::find_in(&all, bin).map(|p| p.to_string_lossy().to_string())
    };
    GuardStatus {
        safe_chain: find("safe-chain", &[home.join(".safe-chain").join("bin")]),
        sfw: find("sfw", &[]),
        shells: shells(&home, |bin| {
            // Microsoft Store로 설치한 프로그램은 실행 별칭이라 일반 파일로 보이지 않는다.
            find(bin, &[]).is_some()
                || dirs.iter().any(|d| std::fs::symlink_metadata(d.join(format!("{bin}.exe"))).is_ok())
        }),
    }
}

fn shells(home: &Path, installed: impl Fn(&str) -> bool) -> Vec<Shell> {
    let documents = dirs::document_dir().unwrap_or_else(|| home.join("Documents"));
    let profile = "Microsoft.PowerShell_profile.ps1";
    let found: Vec<(&'static str, bool, PathBuf)> = if cfg!(windows) {
        vec![
            ("Windows PowerShell", true, documents.join("WindowsPowerShell").join(profile)),
            ("PowerShell 7", installed("pwsh"), documents.join("PowerShell").join(profile)),
            ("Git Bash", installed("git"), home.join(".bashrc")),
        ]
    } else {
        vec![
            ("zsh", installed("zsh"), home.join(".zshrc")),
            ("bash", installed("bash"), home.join(".bashrc")),
            ("fish", installed("fish"), home.join(".config/fish/config.fish")),
            ("PowerShell 7", installed("pwsh"), home.join(".config/powershell").join(profile)),
        ]
    };
    found
        .into_iter()
        .filter(|(_, here, file)| *here || file.is_file())
        .map(|(name, _, file)| Shell { name, on: std::fs::read(file).is_ok_and(|b| loads_safe_chain(&b)) })
        .collect()
}

/// Safe Chain은 셸이 시작할 때 읽는 파일에 자기 스크립트를 부르는 줄을 넣는다.
fn loads_safe_chain(profile: &[u8]) -> bool {
    // PowerShell 프로필은 UTF-16일 수 있다. 찾는 글자가 모두 ASCII라 0만 빼면 읽을 수 있다.
    let text: Vec<u8> = profile.iter().copied().filter(|b| *b != 0).collect();
    String::from_utf8_lossy(&text).to_lowercase().lines().any(|l| {
        let code = l.trim_start_matches(|c: char| !c.is_ascii() || c.is_whitespace());
        let code = code.split(" #").next().unwrap_or_default();
        !code.starts_with('#')
            && ["init-pwsh.ps1", "init-posix.sh", "init-fish.fish"].iter().any(|s| code.contains(s))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_active_lines_only() {
        let line = r#". "C:\Users\me\.safe-chain\scripts\init-pwsh.ps1" # Safe-chain PowerShell initialization script"#;
        assert!(loads_safe_chain(format!("Set-Alias a b\r\n{line}\r\n").as_bytes()));
        assert!(loads_safe_chain(b"source ~/.safe-chain/scripts/init-posix.sh # Safe-chain"));
        assert!(!loads_safe_chain(format!("# {line}").as_bytes()));
        assert!(!loads_safe_chain(b"npm i # init-pwsh.ps1"));
        let mut wide = vec![0xff, 0xfe];
        wide.extend(line.encode_utf16().flat_map(u16::to_le_bytes));
        assert!(loads_safe_chain(&wide));
    }

    #[test]
    fn lists_installed_shells() {
        let home = std::env::temp_dir().join(format!("hauntless-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bashrc"), "source ~/.safe-chain/scripts/init-posix.sh").unwrap();
        let got = shells(&home, |_| false);
        assert!(got.iter().any(|s| s.name.to_lowercase().contains("bash") && s.on));
        assert!(!got.iter().any(|s| s.name == "fish"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
