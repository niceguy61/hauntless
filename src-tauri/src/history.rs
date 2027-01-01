use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Serialize)]
pub struct HistoryEvent {
    pub id: i64,
    pub kind: String,
    pub summary: String,
    pub reclaimed: u64,
    pub created_at: i64,
}

fn db_path() -> PathBuf {
    let dir = crate::settings::settings_dir();
    let _ = std::fs::create_dir_all(&dir);
    dir.join("history.db")
}

fn open() -> Result<Connection, String> {
    let c = Connection::open(db_path()).map_err(|e| e.to_string())?;
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL,
            summary TEXT NOT NULL,
            reclaimed INTEGER NOT NULL DEFAULT 0,
            created_at INTEGER NOT NULL
        );",
    )
    .map_err(|e| e.to_string())?;
    Ok(c)
}

pub fn record(kind: &str, summary: &str, reclaimed: u64) {
    if let Ok(c) = open() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let _ = c.execute(
            "INSERT INTO events (kind, summary, reclaimed, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![kind, summary, reclaimed as i64, now],
        );
    }
}

pub fn list(limit: usize) -> Vec<HistoryEvent> {
    let mut out = Vec::new();
    let Ok(c) = open() else {
        return out;
    };
    let Ok(mut stmt) = c.prepare(
        "SELECT id, kind, summary, reclaimed, created_at FROM events ORDER BY created_at DESC, id DESC LIMIT ?1",
    ) else {
        return out;
    };
    if let Ok(rows) = stmt.query_map(params![limit as i64], |row| {
        Ok(HistoryEvent {
            id: row.get(0)?,
            kind: row.get(1)?,
            summary: display(row.get(2)?, crate::lang::en()),
            reclaimed: row.get::<_, i64>(3)? as u64,
            created_at: row.get(4)?,
        })
    }) {
        for r in rows.flatten() {
            out.push(r);
        }
    }
    out
}

// 이력은 한국어 문장으로 저장해 왔다. 이미 쌓인 이력도 영어로 보이도록 저장 형식은 그대로 두고,
// 보여 줄 때 번역한다. 저장 문구를 바꾸면 아래 `to_english`도 함께 바꿔야 한다(테스트가 확인한다).

pub fn ghost_cleanup(count: usize, quarantined: bool) -> String {
    format!("고스트 {count}개 {}", if quarantined { "격리" } else { "영구삭제" }) // i18n-ok
}

pub fn project_cleanup(count: usize, quarantined: bool) -> String {
    format!("빌드 폴더 {count}개 {}", if quarantined { "격리" } else { "영구삭제" }) // i18n-ok
}

pub fn leftover_cleanup(count: usize) -> String {
    format!("남은 폴더 {count}개 격리") // i18n-ok
}

pub fn duplicate_cleanup(count: usize) -> String {
    format!("중복 파일 {count}개 격리") // i18n-ok
}

pub fn cache_cleanup(id: &str) -> String {
    format!("캐시 정리: {id}") // i18n-ok
}

pub fn docker_prune(scope: &str) -> String {
    format!("Docker {scope} 정리") // i18n-ok
}

fn display(summary: String, en: bool) -> String {
    if en { to_english(&summary).unwrap_or(summary) } else { summary }
}

fn to_english(s: &str) -> Option<String> {
    if let Some(rest) = s.strip_prefix("고스트 ") { // i18n-ok
        let (n, action) = rest.split_once("개 ")?; // i18n-ok
        let ghosts = if n == "1" { "ghost" } else { "ghosts" };
        return match action {
            "격리" => Some(format!("Quarantined {n} {ghosts}")), // i18n-ok
            "영구삭제" => Some(format!("Permanently deleted {n} {ghosts}")), // i18n-ok
            _ => None,
        };
    }
    if let Some(rest) = s.strip_prefix("빌드 폴더 ") { // i18n-ok
        let (n, action) = rest.split_once("개 ")?; // i18n-ok
        let folders = if n == "1" { "build folder" } else { "build folders" };
        return match action {
            "격리" => Some(format!("Quarantined {n} {folders}")), // i18n-ok
            "영구삭제" => Some(format!("Permanently deleted {n} {folders}")), // i18n-ok
            _ => None,
        };
    }
    if let Some(rest) = s.strip_prefix("남은 폴더 ") { // i18n-ok
        let n = rest.strip_suffix("개 격리")?; // i18n-ok
        let folders = if n == "1" { "leftover folder" } else { "leftover folders" };
        return Some(format!("Quarantined {n} {folders}"));
    }
    if let Some(rest) = s.strip_prefix("중복 파일 ") { // i18n-ok
        let n = rest.strip_suffix("개 격리")?; // i18n-ok
        let files = if n == "1" { "duplicate file" } else { "duplicate files" };
        return Some(format!("Quarantined {n} {files}"));
    }
    if let Some(id) = s.strip_prefix("캐시 정리: ") { // i18n-ok
        return Some(format!("Cleaned cache: {id}"));
    }
    let scope = s.strip_prefix("Docker ")?.strip_suffix(" 정리")?; // i18n-ok
    Some(format!("Docker cleanup: {scope}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_korean_history_reads_in_english() {
        let en = |s: String| display(s, true);
        assert_eq!(en(ghost_cleanup(1, true)), "Quarantined 1 ghost");
        assert_eq!(en(ghost_cleanup(3, false)), "Permanently deleted 3 ghosts");
        assert_eq!(en(project_cleanup(2, true)), "Quarantined 2 build folders");
        assert_eq!(en(leftover_cleanup(1)), "Quarantined 1 leftover folder");
        assert_eq!(en(duplicate_cleanup(2)), "Quarantined 2 duplicate files");
        assert_eq!(en(cache_cleanup("npm-cache")), "Cleaned cache: npm-cache");
        assert_eq!(en(docker_prune("images")), "Docker cleanup: images");
        assert_eq!(en("lodash → 4.17.21".into()), "lodash → 4.17.21");
        assert_eq!(display(cache_cleanup("npm-cache"), false), "캐시 정리: npm-cache");
    }
}
