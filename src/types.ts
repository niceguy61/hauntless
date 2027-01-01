export type GhostKind =
  | "large_file"
  | "orphan_app_data"
  | "broken_shortcut"
  | "temp_file"
  | "empty_folder"
  | "orphan_startup"
  | "windows_old"
  | "old_download"
  | "project_artifact"
  | "app_leftover"
  | "duplicate_file";

export type RiskLevel = "safe" | "caution" | "danger";

export interface Ghost {
  id: string;
  kind: GhostKind;
  name: string;
  path: string;
  size: number;
  file_count: number;
  is_dir: boolean;
  risk: RiskLevel;
  confidence: number;
  reason: string;
  modified: number | null;
}

export interface SpaceReport {
  size: number;
  files: number;
  unreadable: number;
  cancelled: boolean;
  duration_ms: number;
  /** 비교할 수 있는 지난 검사 시각 (최신순). */
  snapshots: number[];
  compared_to: number | null;
}

export interface SpaceItem {
  name: string;
  path: string;
  size: number;
  files: number;
  is_dir: boolean;
  /** 지난 검사보다 늘거나 준 크기. 비교 대상이 없거나 파일이면 null. */
  delta: number | null;
}

export interface SpaceView {
  /** 빈 문자열이면 선택한 폴더들을 모은 최상위. */
  path: string;
  size: number;
  files: number;
  delta: number | null;
  items: SpaceItem[];
  rest: number;
}

export interface SpaceChange {
  path: string;
  delta: number;
  gone: boolean;
}

export interface SpaceProgress {
  files: number;
  bytes: number;
  current_path: string;
}

export interface ScanResult {
  ghosts: Ghost[];
  /** 단계 이름은 `phase.*` 문구의 키. */
  phases: { name: string; ms: number }[];
  duration_ms: number;
  cancelled: boolean;
}

export interface ProjectArtifact extends Ghost {
  tool: string;
  project: string;
  last_used: number | null;
  /** Git에 올라간 파일이 있는지. 저장소가 아니면 null. */
  tracked: boolean | null;
  preselect: boolean;
}

export interface ProjectReport {
  items: ProjectArtifact[];
  cancelled: boolean;
  duration_ms: number;
}

export interface DuplicateReport {
  groups: { size: number; files: Ghost[] }[];
  /** 너무 많아 싣지 않은 묶음 수. */
  hidden: number;
  unreadable: number;
  cancelled: boolean;
  duration_ms: number;
}

export interface DuplicateProgress {
  files: number;
  bytes: number;
  /** 내용을 읽기 시작하기 전에는 0. */
  total: number;
  current_path: string;
}

export interface AppEntry {
  id: string;
  name: string;
  publisher: string | null;
  version: string | null;
  /** 앱이 등록한 크기. 0이면 등록하지 않았다. */
  size: number;
  /** 마지막으로 쓴 때. 기록이 없으면 null. */
  last_used: number | null;
  running: boolean;
}

export interface AppList {
  supported: boolean;
  apps: AppEntry[];
}

export interface Leftovers {
  items: Ghost[];
  /** 남아 있지만 보호된 위치라 옮기지 않는 폴더. */
  blocked: string[];
}

export interface ScanProgress {
  phase: string;
  current_path: string;
  scanned_files: number;
  found: number;
  percent: number;
}

export interface DeleteOutcome {
  id: string;
  path: string;
  size: number;
  ok: boolean;
  message: string;
}

export interface DeleteReport {
  scan_id: string;
  quarantined: boolean;
  items: DeleteOutcome[];
  reclaimed: number;
  failed: number;
}

export interface QuarantineEntry {
  scan_id: string;
  created: number;
  item_count: number;
  total_size: number;
  dir: string;
}

export interface DriveInfo {
  mount: string;
  label: string;
  total: number;
  free: number;
  removable: boolean;
  fs: string;
  used_percent: number;
}

export interface Settings {
  exclusions: string[];
  large_file_threshold_mb: number;
  scan_roots: string[];
  language: string;
  ai_provider: AiProvider;
  /** 연결 방식별로 고른 모델. 없으면 기본 모델. */
  ai_models: Partial<Record<AiProvider, string>>;
  llm_base_url: string;
}

export type AiProvider =
  | "claude_cli"
  | "codex_cli"
  | "grok_cli"
  | "anthropic"
  | "openai"
  | "xai"
  | "nvidia"
  | "endpoint";

export interface CliStatus {
  provider: AiProvider;
  path: string | null;
  version: string | null;
  logged_in: boolean;
  api_billing: boolean;
}

export interface ThreatResult {
  path: string;
  engine: string;
  status: string;
  detail: string;
}

export interface CveFinding {
  package: string;
  version: string;
  ecosystem: string;
  manifest: string;
  vuln_id: string;
  cve: string | null;
  aliases: string[];
  summary: string;
  severity: string | null;
  fixed: string | null;
  url: string;
  malicious: boolean;
  exploited: boolean;
}

export interface SecretFinding {
  label: string;
  confidence: "high" | "medium";
  file: string;
  line: number;
  preview: string;
  tracked: boolean | null;
  /** AI 도구의 설정 파일이면 도구 이름. */
  ai_tool: string | null;
}

export interface SecretReport {
  findings: SecretFinding[];
  total: number;
  files: number;
  skipped_large: number;
  unreadable: number;
  cancelled: boolean;
  duration_ms: number;
}

export interface SecretProgress {
  files: number;
  found: number;
  current_path: string;
}

export interface CveReport {
  manifests: string[];
  dependency_count: number;
  unique_vulns: number;
  findings: CveFinding[];
  errors: string[];
  duration_ms: number;
}

export interface FixChange {
  name: string;
  from: string;
  to: string;
}

export interface FixReport {
  applied: boolean;
  ok: boolean;
  ecosystem: string;
  commands: string[];
  summary: string;
  changes: FixChange[];
  added: string[];
  removed: string[];
  message: string;
  raw: string;
}

export interface GpuStat {
  name: string;
  util: number;
  mem_used: number;
  mem_total: number;
}

export interface SystemStats {
  cpu_percent: number;
  cpu_count: number;
  mem_used: number;
  mem_total: number;
  swap_used: number;
  swap_total: number;
  gpus: GpuStat[];
  disks: DriveInfo[];
}

export interface HistoryEvent {
  id: number;
  kind: string;
  summary: string;
  reclaimed: number;
  created_at: number;
}

export interface CacheTarget {
  id: string;
  label: string;
  tool: string;
  path: string;
  size: number;
  exists: boolean;
  cleanable: boolean;
  command: string | null;
}

export interface DevEnvScan {
  targets: CacheTarget[];
  total: number;
}

export interface ToolInfo {
  name: string;
  version: string;
}

export interface GuardStatus {
  /** 찾은 실행 파일의 경로. */
  safe_chain: string | null;
  sfw: string | null;
  shells: { name: string; on: boolean }[];
}

export interface DockerStatus {
  cli: boolean;
  desktop_installed: boolean;
  running: boolean;
  version: string | null;
}

export interface DfEntry {
  Type: string;
  TotalCount: string;
  Active: string;
  Size: string;
  Reclaimable: string;
}

export interface DockerImage {
  repo_tag: string;
  size: string;
  id: string;
}

export interface ScoutCounts {
  critical: number;
  high: number;
  medium: number;
  low: number;
}

export interface ScoutVuln {
  cve: string;
  severity: string;
  package: string;
  version: string;
  fixed_version: string | null;
  description: string | null;
}

export interface ScoutResult {
  image: string;
  ok: boolean;
  summary: string;
  counts: ScoutCounts;
  total: number;
  vulns: ScoutVuln[];
  raw: string;
}

export interface WslDistro {
  name: string;
  state: string;
  version: string;
}

export interface DepTrace {
  package: string;
  ecosystem: string;
  chain: string[];
  direct_parent: string | null;
  parent_latest: string | null;
  parent_recommended: string | null;
  resolves: boolean;
  note: string | null;
}
