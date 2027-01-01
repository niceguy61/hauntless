import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { LOCALE, translate, type Lang } from "../i18n";
import type {
  AiProvider,
  AppList,
  CliStatus,
  CveReport,
  DeleteReport,
  DepTrace,
  DevEnvScan,
  DockerImage,
  DockerStatus,
  DriveInfo,
  DfEntry,
  DuplicateProgress,
  DuplicateReport,
  FixReport,
  GuardStatus,
  HistoryEvent,
  Leftovers,
  ProjectReport,
  QuarantineEntry,
  ScanProgress,
  ScanResult,
  ScoutResult,
  SecretProgress,
  SecretReport,
  Settings,
  SpaceChange,
  SpaceProgress,
  SpaceReport,
  SpaceView,
  SystemStats,
  ThreatResult,
  ToolInfo,
  WslDistro,
} from "../types";

let changing = 0;
const idleWaiters: (() => void)[] = [];

/** 파일이나 시스템을 바꾸는 호출을 세어, 끝나기 전에 업데이트가 앱을 종료하지 않게 한다. */
async function changes<T>(call: Promise<T>): Promise<T> {
  changing += 1;
  try {
    return await call;
  } finally {
    changing -= 1;
    if (changing === 0) idleWaiters.splice(0).forEach((done) => done());
  }
}

/** 진행 중인 변경 작업이 없을 때까지 기다린다. */
export function whenIdle(): Promise<void> {
  return changing === 0
    ? Promise.resolve()
    : new Promise((done) => idleWaiters.push(done));
}

export const api = {
  getProfile: () => invoke<string>("get_profile"),

  scan: (
    profile?: string,
    thresholdMb?: number,
    roots?: string[],
    lang?: string,
  ) =>
    invoke<ScanResult>("scan", {
      profile: profile ?? null,
      thresholdMb: thresholdMb ?? null,
      roots: roots && roots.length > 0 ? roots : null,
      lang: lang ?? null,
    }),

  cancelScan: () => invoke<void>("cancel_scan"),

  deleteGhosts: (ids: string[], permanent: boolean) =>
    changes(invoke<DeleteReport>("delete_ghosts", { ids, permanent })),

  listQuarantine: () => invoke<QuarantineEntry[]>("list_quarantine"),

  restoreQuarantine: (scanId: string) =>
    changes(invoke<number>("restore_quarantine", { scanId })),

  purgeQuarantine: (scanId: string) =>
    changes(invoke<void>("purge_quarantine", { scanId })),

  reveal: (path: string) => invoke<void>("reveal", { path }),

  seedDemo: () => invoke<string[]>("seed_demo"),

  explainGhost: (id: string) => invoke<string>("explain_ghost", { id }),

  listDrives: () => invoke<DriveInfo[]>("list_drives"),

  getSettings: () => invoke<Settings>("get_settings"),

  addExclusion: (path: string) => invoke<Settings>("add_exclusion", { path }),

  removeExclusion: (path: string) =>
    invoke<Settings>("remove_exclusion", { path }),

  setThreshold: (thresholdMb: number) =>
    invoke<Settings>("set_threshold", { thresholdMb }),

  setScanRoots: (roots: string[]) =>
    invoke<Settings>("set_scan_roots", { roots }),

  setLanguage: (language: string) =>
    invoke<Settings>("set_language", { language }),

  /** apiKey가 null이면 저장된 키를 그대로 두고, 빈 문자열이면 지운다. */
  setAi: (
    provider: AiProvider,
    model: string,
    baseUrl: string | null,
    apiKey: string | null,
  ) => invoke<Settings>("set_ai", { provider, model, baseUrl, apiKey }),
  aiCliStatus: () => invoke<CliStatus[]>("ai_cli_status"),
  aiKeyStatus: () => invoke<AiProvider[]>("ai_key_status"),
  aiTest: () => invoke<string>("ai_test"),

  defenderAvailable: () => invoke<boolean>("defender_available"),

  virusScan: (ids: string[], useDefender: boolean) =>
    invoke<ThreatResult[]>("virus_scan", { ids, useDefender }),

  /** 중간에 멈추면 null. */
  cveScan: (roots?: string[], maxDepth?: number) =>
    invoke<CveReport | null>("cve_scan", {
      roots: roots && roots.length > 0 ? roots : null,
      maxDepth: maxDepth ?? null,
    }),

  cancelCveScan: () => invoke<void>("cancel_cve_scan"),

  secretScan: (roots: string[]) =>
    invoke<SecretReport>("secret_scan", { roots: roots.length > 0 ? roots : null }),
  cancelSecretScan: () => invoke<void>("cancel_secret_scan"),

  traceDep: (
    pkg: string,
    version: string,
    ecosystem: string,
    manifest: string,
    fixed: string | null,
    lang: string,
  ) =>
    invoke<DepTrace>("trace_dep", {
      package: pkg,
      version,
      ecosystem,
      manifest,
      fixed,
      lang,
    }),

  autofix: (
    manifest: string,
    ecosystem: string,
    pkg: string,
    fixed: string | null,
    parent: string | null,
    apply: boolean,
    lang: string,
  ) =>
    changes(
      invoke<FixReport>("autofix", {
        manifest,
        ecosystem,
        package: pkg,
        fixed,
        parent,
        apply,
        lang,
      }),
    ),

  /** fast: 드라이브 전체를 파일 목록으로 읽는다. Windows가 관리자 권한을 묻는다. */
  spaceScan: (roots: string[], fast: boolean) =>
    invoke<SpaceReport>("space_scan", { roots: roots.length > 0 ? roots : null, fast }),
  cancelSpaceScan: () => invoke<void>("cancel_space_scan"),
  spaceView: (path: string) => invoke<SpaceView>("space_view", { path }),
  spaceChanges: () => invoke<SpaceChange[]>("space_changes"),
  spaceCompare: (at: number) => invoke<void>("space_compare", { at }),

  projectScan: (roots: string[]) =>
    invoke<ProjectReport>("project_scan", { roots: roots.length > 0 ? roots : null }),
  cancelProjectScan: () => invoke<void>("cancel_project_scan"),
  deleteProjects: (ids: string[], permanent: boolean) =>
    changes(invoke<DeleteReport>("delete_projects", { ids, permanent })),

  duplicateScan: (roots: string[]) =>
    invoke<DuplicateReport>("duplicate_scan", { roots: roots.length > 0 ? roots : null }),
  cancelDuplicateScan: () => invoke<void>("cancel_duplicate_scan"),
  /** 비교하는 중에 멈추면 아무것도 옮기지 않고 null. */
  deleteDuplicates: (ids: string[]) =>
    changes(invoke<DeleteReport | null>("delete_duplicates", { ids })),

  appList: () => invoke<AppList>("app_list"),
  appUninstall: (id: string) => changes(invoke<void>("app_uninstall", { id })),
  appInstalled: (id: string) => invoke<boolean>("app_installed", { id }),
  appLeftovers: () => invoke<Leftovers>("app_leftovers"),
  deleteLeftovers: (ids: string[]) =>
    changes(invoke<DeleteReport>("delete_leftovers", { ids })),

  devenvScan: () => invoke<DevEnvScan>("devenv_scan"),
  devenvClean: (id: string) => changes(invoke<string>("devenv_clean", { id })),
  toolchains: () => invoke<ToolInfo[]>("toolchains"),

  installGuard: () => invoke<GuardStatus>("install_guard"),

  dockerStatus: () => invoke<DockerStatus>("docker_status"),
  dockerDf: () => invoke<DfEntry[]>("docker_df"),
  dockerStart: () => invoke<DockerStatus>("docker_start"),
  dockerPrune: (scope: string) => changes(invoke<string>("docker_prune", { scope })),
  dockerImages: () => invoke<DockerImage[]>("docker_images"),
  dockerScout: (image: string) => invoke<ScoutResult>("docker_scout", { image }),
  wslStatus: () => invoke<WslDistro[]>("wsl_status"),

  systemStats: () => invoke<SystemStats>("system_stats"),
  historyList: (limit?: number) =>
    invoke<HistoryEvent[]>("history_list", { limit: limit ?? null }),
};

export async function pickFolder(): Promise<string | null> {
  const result = await open({ directory: true, multiple: false });
  if (typeof result === "string") return result;
  return null;
}

export async function pickFolders(title?: string): Promise<string[]> {
  return (await open({ directory: true, multiple: true, title })) ?? [];
}

export function onScanProgress(cb: (p: ScanProgress) => void) {
  return listen<ScanProgress>("scan-progress", (e) => cb(e.payload));
}

export function onSecretProgress(cb: (p: SecretProgress) => void) {
  return listen<SecretProgress>("secret-progress", (e) => cb(e.payload));
}

/** 진행 상황의 모양은 비밀키 검사와 같고, files는 확인한 폴더 수다. */
export function onCveProgress(cb: (p: SecretProgress) => void) {
  return listen<SecretProgress>("cve-progress", (e) => cb(e.payload));
}

/** 진행 상황의 모양은 비밀키 검사와 같고, files는 확인한 폴더 수다. */
export function onProjectProgress(cb: (p: SecretProgress) => void) {
  return listen<SecretProgress>("project-progress", (e) => cb(e.payload));
}

export function onSpaceProgress(cb: (p: SpaceProgress) => void) {
  return listen<SpaceProgress>("space-progress", (e) => cb(e.payload));
}

export function onDuplicateProgress(cb: (p: DuplicateProgress) => void) {
  return listen<DuplicateProgress>("duplicate-progress", (e) => cb(e.payload));
}

export function formatBytes(bytes: number, digits = 1): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.min(
    units.length - 1,
    Math.floor(Math.log(bytes) / Math.log(1024)),
  );
  const value = bytes / Math.pow(1024, i);
  return `${value.toFixed(i === 0 ? 0 : digits)} ${units[i]}`;
}

export function formatDate(unix: number | null, lang: Lang): string {
  if (!unix) return translate(lang, "date.unknown");
  return new Date(unix * 1000).toLocaleDateString(LOCALE[lang], {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  });
}

export function relativeAge(unix: number | null, lang: Lang): string {
  if (!unix) return "";
  const days = Math.floor((Date.now() / 1000 - unix) / 86400);
  if (days <= 0) return translate(lang, "date.today");
  if (days === 1) return translate(lang, "date.yesterday");
  if (days < 30) return translate(lang, "date.daysAgo", { n: days });
  if (days < 365) return translate(lang, "date.monthsAgo", { n: Math.floor(days / 30) });
  return translate(lang, "date.yearsAgo", { n: Math.floor(days / 365) });
}
