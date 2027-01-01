use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GhostKind {
    LargeFile,
    OrphanAppData,
    BrokenShortcut,
    TempFile,
    EmptyFolder,
    OrphanStartup,
    WindowsOld,
    OldDownload,
    ProjectArtifact,
    AppLeftover,
    DuplicateFile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    Safe,
    Caution,
    Danger,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ghost {
    pub id: String,
    pub kind: GhostKind,
    pub name: String,
    pub path: String,
    pub size: u64,
    pub file_count: u64,
    pub is_dir: bool,
    pub risk: RiskLevel,
    pub confidence: u8,
    pub reason: String,
    pub modified: Option<i64>,
}

/// 스캔 단계별 걸린 시간. `name`은 화면의 `phase.*` 문구를 가리킨다.
#[derive(Debug, Clone, Serialize)]
pub struct PhaseTime {
    pub name: &'static str,
    pub ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanResult {
    pub ghosts: Vec<Ghost>,
    pub phases: Vec<PhaseTime>,
    pub duration_ms: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub phase: String,
    pub current_path: String,
    pub scanned_files: u64,
    pub found: u64,
    pub percent: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeleteOutcome {
    pub id: String,
    pub path: String,
    pub size: u64,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeleteReport {
    pub scan_id: String,
    pub quarantined: bool,
    pub items: Vec<DeleteOutcome>,
    pub reclaimed: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuarantineEntry {
    pub scan_id: String,
    pub created: i64,
    pub item_count: u64,
    pub total_size: u64,
    pub dir: String,
}
