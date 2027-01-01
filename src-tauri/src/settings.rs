use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub exclusions: Vec<String>,
    #[serde(default = "default_threshold")]
    pub large_file_threshold_mb: u64,
    #[serde(default)]
    pub scan_roots: Vec<String>,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_llm_base")]
    pub llm_base_url: String,
    #[serde(default)]
    pub llm_api_key: String,
    #[serde(default = "default_llm_model")]
    pub llm_model: String,
    #[serde(default = "default_llm_temp")]
    pub llm_temperature: f32,
    #[serde(default = "default_llm_maxtok")]
    pub llm_max_tokens: u32,
}

fn default_threshold() -> u64 {
    100
}

fn default_llm_base() -> String {
    "https://integrate.api.nvidia.com/v1".to_string()
}

fn default_llm_model() -> String {
    "z-ai/glm-5.3-flash".to_string()
}

fn default_llm_temp() -> f32 {
    0.3
}

fn default_llm_maxtok() -> u32 {
    2560
}

fn default_language() -> String {
    "ko".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            exclusions: default_exclusions(),
            large_file_threshold_mb: 100,
            scan_roots: Vec::new(),
            language: "ko".to_string(),
            llm_base_url: default_llm_base(),
            llm_api_key: String::new(),
            llm_model: default_llm_model(),
            llm_temperature: default_llm_temp(),
            llm_max_tokens: default_llm_maxtok(),
        }
    }
}

pub fn default_exclusions() -> Vec<String> {
    vec![
        r"C:\Windows".to_string(),
        r"C:\Program Files".to_string(),
        r"C:\Program Files (x86)".to_string(),
        r"C:\ProgramData".to_string(),
        r"C:\$Recycle.Bin".to_string(),
        r"C:\System Volume Information".to_string(),
        r"C:\Recovery".to_string(),
    ]
}

/// 설정·이력·격리함이 있는 폴더. 설치 폴더(%LOCALAPPDATA%\\Hauntless)와 겹치지 않는 이름을 쓴다.
pub fn settings_dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| data_dir_in(&dirs::data_local_dir().unwrap_or_else(std::env::temp_dir)))
        .clone()
}

/// 이전 이름(GhostBusters)으로 만든 폴더가 있으면 새 이름으로 옮긴다.
/// 옮기지 못하면(다른 프로그램이 사용 중 등) 이번 실행에서는 이전 폴더를 그대로 쓴다.
fn data_dir_in(base: &Path) -> PathBuf {
    let current = base.join("HauntlessData");
    let old = base.join("GhostBusters");
    if !current.exists() && old.exists() && std::fs::rename(&old, &current).is_err() {
        return old;
    }
    current
}

fn settings_path() -> PathBuf {
    settings_dir().join("settings.json")
}

pub fn normalize(path: &str) -> String {
    path.replace('/', "\\")
        .to_lowercase()
        .trim_end_matches('\\')
        .to_string()
}

/// `child`가 `parent`와 같거나 그 하위인지 (경로 구분자 단위로) 비교한다.
/// 두 인자 모두 `normalize`를 거친 문자열이어야 한다.
fn norm_within(child: &str, parent: &str) -> bool {
    child
        .strip_prefix(parent)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

pub fn is_within(child: &Path, parent: &Path) -> bool {
    norm_within(
        &normalize(&child.to_string_lossy()),
        &normalize(&parent.to_string_lossy()),
    )
}

/// 미리 정규화해 둔 예외 목록. 수백만 개 경로를 검사하는 순회에서
/// 경로마다 예외 문자열을 다시 정규화하지 않도록 한 번만 만든다.
pub struct ExclusionSet(Vec<String>);

impl ExclusionSet {
    pub fn new(exclusions: &[String]) -> Self {
        Self(
            exclusions
                .iter()
                .map(|e| normalize(e))
                .filter(|e| !e.is_empty())
                .collect(),
        )
    }

    pub fn contains(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let norm = normalize(&path.to_string_lossy());
        self.0.iter().any(|e| norm_within(&norm, e))
    }
}

pub fn is_excluded(path: &Path, exclusions: &[String]) -> bool {
    ExclusionSet::new(exclusions).contains(path)
}

/// 다른 루트에 포함되는 루트를 제거한다 (같은 파일을 두 번 훑거나 중복 표시하지 않도록).
pub fn dedupe_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        if out.iter().any(|o| is_within(r, o)) {
            continue;
        }
        out.retain(|o| !is_within(o, r));
        out.push(r.clone());
    }
    out
}

/// 선택한 폴더가 사라졌으면(삭제, 드라이브 분리) 빈 결과를 "깨끗함"으로 보여주지 않고 오류로 알린다.
pub fn check_roots(roots: &[PathBuf]) -> Result<(), String> {
    let missing: Vec<String> = roots
        .iter()
        .filter(|r| std::fs::read_dir(r).is_err())
        .map(|r| r.to_string_lossy().to_string())
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("열 수 없는 폴더입니다: {}", missing.join(", ")))
    }
}

pub fn load() -> Settings {
    let path = settings_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => {
            let s = Settings::default();
            let _ = save(&s);
            s
        }
    }
}

pub fn save(settings: &Settings) -> Result<(), String> {
    let dir = settings_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(), json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hauntless-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn moves_data_from_old_name() {
        let base = temp_base("move");
        let old = base.join("GhostBusters");
        std::fs::create_dir_all(old.join("Quarantine")).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();

        let dir = data_dir_in(&base);
        assert_eq!(dir, base.join("HauntlessData"));
        assert!(dir.join("settings.json").exists() && dir.join("Quarantine").exists());
        assert!(!old.exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn keeps_new_data_when_both_exist() {
        let base = temp_base("both");
        std::fs::create_dir_all(base.join("GhostBusters")).unwrap();
        std::fs::create_dir_all(base.join("HauntlessData")).unwrap();
        assert_eq!(data_dir_in(&base), base.join("HauntlessData"));
        assert!(base.join("GhostBusters").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn uses_old_folder_while_it_is_locked() {
        let base = temp_base("lock");
        let old = base.join("GhostBusters");
        std::fs::create_dir_all(&old).unwrap();
        let held = std::fs::File::create(old.join("history.db")).unwrap();
        assert_eq!(data_dir_in(&base), old);
        drop(held);
        assert_eq!(data_dir_in(&base), base.join("HauntlessData"));
        std::fs::remove_dir_all(base).unwrap();
    }

    fn p(v: &[&str]) -> Vec<PathBuf> {
        v.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn within_respects_separator_and_case() {
        let w = |c: &str, r: &str| is_within(Path::new(c), Path::new(r));
        assert!(w(r"C:\Users\user", r"C:\"));
        assert!(w(r"c:\users\USER\a", r"C:\Users\user\"));
        assert!(w("C:/Users/user", r"C:\Users"));
        assert!(!w(r"C:\Users\user2", r"C:\Users\user"));
        assert!(!w(r"D:\x", r"C:\"));
    }

    #[test]
    fn exclusion_set_matches_folder_and_children_only() {
        let ex = ExclusionSet::new(&[r"C:\Windows".into(), "".into()]);
        assert!(ex.contains(Path::new(r"C:\Windows")));
        assert!(ex.contains(Path::new(r"c:\windows\System32")));
        assert!(!ex.contains(Path::new(r"C:\Windows.old")));
    }

    #[test]
    fn nested_and_duplicate_roots_are_dropped() {
        let got = dedupe_roots(&p(&[r"D:\a\b", r"D:\c", r"D:\a", r"d:\A", r"D:\ab"]));
        assert_eq!(got, p(&[r"D:\c", r"D:\a", r"D:\ab"]));
    }

    #[test]
    fn missing_root_is_reported() {
        assert!(check_roots(&[std::env::temp_dir()]).is_ok());
        let gone = std::env::temp_dir().join("gb_no_such_folder_xyz");
        assert!(check_roots(&[gone]).unwrap_err().contains("gb_no_such_folder_xyz"));
    }
}
