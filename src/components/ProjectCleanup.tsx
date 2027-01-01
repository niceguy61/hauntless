import { useEffect, useState } from "react";
import { Archive, ExternalLink, FolderGit2, Loader2, Square, Trash2 } from "lucide-react";
import type { DeleteReport, DriveInfo, ProjectReport, SecretProgress } from "../types";
import { api, formatBytes, onProjectProgress, relativeAge } from "../lib/api";
import { useI18n } from "../i18n";
import { ConfirmDialog } from "./ConfirmDialog";
import { LangIcon } from "./LangIcon";
import { ScopePicker } from "./ScopePicker";

const AGES = [0, 30, 90, 180];
/** projects.rs의 IDLE_DAYS와 같은 값. */
const IDLE_DAYS = 30;

/** 다시 만들 수 있는 프로젝트 폴더(node_modules, target 등)를 찾아 정리한다. */
export function ProjectCleanup({
  drives,
  roots,
  exclusions,
  onRootsChange,
  onQuarantineChange,
  onOpenQuarantine,
}: {
  drives: DriveInfo[];
  roots: string[];
  exclusions: string[];
  onRootsChange: (roots: string[]) => void;
  onQuarantineChange: () => void;
  onOpenQuarantine: () => void;
}) {
  const { t, lang } = useI18n();
  const [report, setReport] = useState<ProjectReport | null>(null);
  const [progress, setProgress] = useState<SecretProgress | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [minAge, setMinAge] = useState(0);
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<DeleteReport | null>(null);

  useEffect(() => {
    const un = onProjectProgress(setProgress);
    return () => {
      un.then((f) => f());
      // 화면을 떠나면 결과를 볼 수 없으므로 검사도 멈춘다.
      api.cancelProjectScan().catch(() => {});
    };
  }, []);

  const run = async () => {
    setLoading(true);
    setError(null);
    setReport(null);
    setProgress(null);
    setDone(null);
    try {
      const r = await api.projectScan(roots);
      setReport(r);
      setSelected(new Set(r.items.filter((i) => i.preselect).map((i) => i.id)));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const items = report?.items ?? [];
  const limit = Date.now() / 1000 - minAge * 86400;
  const shown = items.filter((i) => minAge === 0 || (i.last_used !== null && i.last_used <= limit));
  // 화면에서 숨긴 항목은 선택돼 있어도 지우지 않는다.
  const chosen = shown.filter((i) => selected.has(i.id));
  const size = (list: typeof items) => list.reduce((s, i) => s + i.size, 0);

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const remove = async (permanent: boolean) => {
    setBusy(true);
    setError(null);
    try {
      const rep = await api.deleteProjects(chosen.map((i) => i.id), permanent);
      const gone = new Set(rep.items.filter((i) => i.ok).map((i) => i.id));
      setReport((r) => r && { ...r, items: r.items.filter((i) => !gone.has(i.id)) });
      setDone(rep);
      onQuarantineChange();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  const okCount = done?.items.filter((i) => i.ok).length ?? 0;

  return (
    <section className="rounded-2xl border border-line bg-panel p-5">
      <div className="mb-1 flex items-center justify-between gap-3">
        <h2 className="flex items-center gap-2 text-sm font-bold text-ink">
          <FolderGit2 size={16} className="text-proton" /> {t("proj.title")}
        </h2>
        <div className="flex items-center gap-2">
          <button
            onClick={loading ? () => api.cancelProjectScan().catch(() => {}) : run}
            disabled={busy}
            className="inline-flex items-center gap-1.5 rounded-lg border border-line bg-panel px-3 py-2 text-xs font-semibold text-muted hover:text-ink disabled:opacity-50"
          >
            {loading ? <Square size={13} /> : <FolderGit2 size={13} />}
            {loading ? t("scan.cancel") : report ? t("cve.rescan") : t("proj.scan")}
          </button>
          {report && (
            <button
              onClick={() => setConfirming(true)}
              disabled={chosen.length === 0 || busy || loading}
              className="inline-flex items-center gap-1.5 rounded-lg bg-gb px-3 py-2 text-xs font-bold text-white hover:bg-gbdark disabled:opacity-50"
            >
              <Trash2 size={13} /> {t("proj.delete")} ({formatBytes(size(chosen))})
            </button>
          )}
        </div>
      </div>
      <p className="mb-3 text-xs text-muted">{t("proj.desc", { d: IDLE_DAYS })}</p>
      <ScopePicker
        drives={drives}
        roots={roots}
        exclusions={exclusions}
        onChange={onRootsChange}
        disabled={loading || busy}
      />

      {loading && (
        <div className="mt-4 text-xs text-muted">
          <p className="flex items-center gap-2">
            <Loader2 size={14} className="animate-spin" />
            {t("proj.progress", { n: progress?.files ?? 0, f: progress?.found ?? 0 })}
          </p>
          <p className="mt-1 truncate font-mono text-faint">{progress?.current_path ?? ""}</p>
        </div>
      )}
      {error && <p className="mt-3 text-xs text-danger">{error}</p>}

      {done && (
        <div className="mt-3 space-y-1 rounded-xl border border-line bg-panel2 p-3 text-xs">
          {okCount > 0 && (
            <p className="flex items-center gap-2 text-ink">
              {t(done.quarantined ? "proj.done" : "proj.donePermanent", { n: okCount })}
              {done.quarantined && (
                <button
                  onClick={onOpenQuarantine}
                  className="inline-flex shrink-0 items-center gap-1 font-semibold text-proton hover:underline"
                >
                  <Archive size={12} /> {t("proj.openQuarantine")}
                </button>
              )}
            </p>
          )}
          {done.failed > 0 && (
            <>
              <p className="text-danger">{t("proj.failed", { n: done.failed })}</p>
              {done.items
                .filter((i) => !i.ok)
                .map((i) => (
                  <p key={i.id} className="truncate text-faint" title={`${i.path}\n${i.message}`}>
                    <span className="font-mono">{i.path}</span> · {i.message}
                  </p>
                ))}
            </>
          )}
        </div>
      )}

      {report && !loading && (
        <div className="mt-4">
          <div className="mb-2 flex items-center justify-between gap-3 text-xs text-muted">
            <span>
              {items.length === 0
                ? t("proj.none")
                : t("proj.summary", {
                    n: shown.length,
                    size: formatBytes(size(shown)),
                    s: (report.duration_ms / 1000).toFixed(1),
                  })}
              {report.cancelled && ` · ${t("scan.stoppedEarly")}`}
            </span>
            {items.length > 0 && (
              <select
                value={minAge}
                onChange={(e) => setMinAge(Number(e.target.value))}
                className="rounded-lg border border-line bg-panel2 px-2 py-1.5 text-xs text-ink"
              >
                {AGES.map((n) => (
                  <option key={n} value={n}>
                    {n === 0 ? t("proj.ageAll") : t("proj.age", { n })}
                  </option>
                ))}
              </select>
            )}
          </div>
          <div className="max-h-96 space-y-1.5 overflow-y-auto">
            {shown.map((i) => (
              <div
                key={i.id}
                className="flex items-center gap-3 rounded-xl border border-line bg-panel2 px-3 py-2.5"
              >
                <input
                  type="checkbox"
                  aria-label={i.path}
                  checked={selected.has(i.id)}
                  onChange={() => toggle(i.id)}
                  className="h-4 w-4 accent-proton"
                />
                <LangIcon name={i.tool} size={16} />
                <span className="min-w-0 flex-1">
                  <span className="flex items-center gap-2">
                    <span className="truncate text-sm font-semibold text-ink">{i.name}</span>
                    {i.risk !== "safe" && (
                      <span className="shrink-0 rounded-md border border-amber/50 bg-amber/10 px-1.5 py-0.5 text-[10px] font-bold text-amber">
                        {t(
                          i.tracked
                            ? "proj.tracked"
                            : i.tracked === null
                              ? "proj.noRepo"
                              : "proj.review",
                        )}
                      </span>
                    )}
                  </span>
                  <span className="block truncate font-mono text-xs text-faint" title={i.path}>
                    {i.path}
                  </span>
                </span>
                <span className="shrink-0 text-xs text-muted">
                  {i.last_used
                    ? t("proj.lastUsed", { age: relativeAge(i.last_used, lang) })
                    : t("proj.unknownUse")}
                </span>
                <span className="w-20 shrink-0 text-right text-sm font-bold tabular-nums text-ink">
                  {formatBytes(i.size)}
                </span>
                <button
                  onClick={() => api.reveal(i.path).catch(() => {})}
                  aria-label={t("secret.open")}
                  title={t("secret.open")}
                  className="shrink-0 rounded-md p-1 text-proton hover:bg-proton/10"
                >
                  <ExternalLink size={13} />
                </button>
              </div>
            ))}
          </div>
          {shown.length < items.length && (
            <p className="mt-2 text-xs text-faint">
              {t("proj.hidden", { n: items.length - shown.length })}
            </p>
          )}
          {items.some((i) => i.tool === "Node.js") && (
            <p className="mt-2 text-xs text-faint">{t("proj.linkNote")}</p>
          )}
        </div>
      )}

      <ConfirmDialog
        open={confirming}
        ghosts={chosen}
        onCancel={() => setConfirming(false)}
        onConfirm={remove}
        busy={busy}
      />
    </section>
  );
}
