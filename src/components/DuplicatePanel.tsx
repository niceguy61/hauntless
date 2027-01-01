import { useEffect, useState } from "react";
import { Archive, Copy, ExternalLink, Loader2, Square } from "lucide-react";
import type { DeleteReport, DriveInfo, DuplicateProgress, DuplicateReport } from "../types";
import { api, formatBytes, formatDate, onDuplicateProgress } from "../lib/api";
import { useI18n } from "../i18n";
import { ConfirmDialog } from "./ConfirmDialog";
import { ScopePicker } from "./ScopePicker";

const STEP = 50;

/** 내용이 같은 파일을 묶어 보여 준다. 묶음마다 하나는 반드시 남긴다. */
export function DuplicatePanel({
  drives,
  selectedRoots,
  exclusions,
  onRootsChange,
  onQuarantineChange,
  onOpenQuarantine,
}: {
  drives: DriveInfo[];
  selectedRoots: string[];
  exclusions: string[];
  onRootsChange: (roots: string[]) => void;
  onQuarantineChange: () => void;
  onOpenQuarantine: () => void;
}) {
  const { t, lang } = useI18n();
  const [report, setReport] = useState<DuplicateReport | null>(null);
  const [progress, setProgress] = useState<DuplicateProgress | null>(null);
  const [work, setWork] = useState<"scan" | "move" | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [limit, setLimit] = useState(STEP);
  const [confirming, setConfirming] = useState(false);
  const [done, setDone] = useState<DeleteReport | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const un = onDuplicateProgress(setProgress);
    return () => {
      un.then((f) => f());
      // 화면을 떠나면 결과를 볼 수 없으므로 검사도 멈춘다.
      api.cancelDuplicateScan().catch(() => {});
    };
  }, []);

  const begin = (kind: "scan" | "move") => {
    setWork(kind);
    setProgress(null);
    setDone(null);
    setNote(null);
    setError(null);
  };

  const run = async () => {
    begin("scan");
    setReport(null);
    setSelected(new Set());
    setLimit(STEP);
    try {
      setReport(await api.duplicateScan(selectedRoots));
    } catch (e) {
      setError(String(e));
    } finally {
      setWork(null);
    }
  };

  const groups = report?.groups ?? [];
  const chosen = groups.flatMap((g) => g.files.filter((f) => selected.has(f.id)));
  const wasted = groups.reduce((s, g) => s + g.size * (g.files.length - 1), 0);
  const okCount = done?.items.filter((i) => i.ok).length ?? 0;

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const move = async () => {
    setConfirming(false);
    begin("move");
    try {
      const rep = await api.deleteDuplicates(chosen.map((f) => f.id));
      if (!rep) {
        setNote(t("dup.stopped"));
        return;
      }
      const gone = new Set(rep.items.filter((i) => i.ok).map((i) => i.id));
      setReport(
        (r) =>
          r && {
            ...r,
            groups: r.groups
              .map((g) => ({ ...g, files: g.files.filter((f) => !gone.has(f.id)) }))
              .filter((g) => g.files.length > 1),
          },
      );
      setSelected(new Set());
      setDone(rep);
      onQuarantineChange();
    } catch (e) {
      setError(String(e));
    } finally {
      setWork(null);
    }
  };

  const percent = progress && progress.total > 0 ? (progress.bytes / progress.total) * 100 : null;

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div className="border-b border-line px-8 py-5">
        <div className="flex items-end justify-between gap-4">
          <div>
            <h1 className="flex items-center gap-2 text-2xl font-bold text-ink">
              <Copy size={22} className="text-proton" /> {t("dup.title")}
            </h1>
            <p className="mt-1 text-sm text-muted">{t("dup.desc")}</p>
          </div>
          <button
            onClick={work ? () => api.cancelDuplicateScan().catch(() => {}) : run}
            className={`inline-flex shrink-0 items-center gap-2 rounded-xl px-6 py-3 text-sm font-bold transition-all active:scale-[0.98] ${
              work
                ? "border border-line bg-panel text-muted hover:text-danger"
                : "bg-proton text-void hover:brightness-110"
            }`}
          >
            {work ? <Square size={15} /> : <Copy size={17} />}
            {work ? t("scan.cancel") : report ? t("cve.rescan") : t("dup.scan")}
          </button>
        </div>
        <div className="mt-3">
          <ScopePicker
            drives={drives}
            roots={selectedRoots}
            exclusions={exclusions}
            onChange={onRootsChange}
            disabled={work !== null}
          />
        </div>
      </div>

      <div className="flex-1 overflow-y-auto px-8 py-6">
        {error && (
          <div className="mb-4 rounded-2xl border border-danger/30 bg-danger/10 p-4 text-sm text-danger">
            {error}
          </div>
        )}
        {note && <p className="mb-3 text-sm text-muted">{note}</p>}

        {work && (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-muted">
            <Loader2 size={28} className="animate-spin text-proton" />
            <p className="text-sm">
              {work === "move"
                ? t("dup.checking")
                : percent === null
                  ? t("dup.walking", { n: progress?.files ?? 0 })
                  : t("dup.reading")}
            </p>
            {percent !== null && progress && (
              <>
                <div className="h-1.5 w-72 overflow-hidden rounded-full bg-panel2">
                  <div className="h-full bg-proton" style={{ width: `${Math.min(100, percent)}%` }} />
                </div>
                <p className="text-xs tabular-nums">
                  {formatBytes(progress.bytes)} / {formatBytes(progress.total)}
                </p>
              </>
            )}
            <p className="max-w-full truncate font-mono text-xs text-faint">
              {progress?.current_path ?? ""}
            </p>
          </div>
        )}

        {!work && !report && !error && <p className="text-sm text-muted">{t("dup.startHint")}</p>}

        {!work && done && (
          <div className="mb-3 space-y-1 rounded-xl border border-line bg-panel2 p-3 text-xs">
            {okCount > 0 && (
              <p className="flex items-center gap-2 text-ink">
                {t("dup.done", { n: okCount })}
                <button
                  onClick={onOpenQuarantine}
                  className="shrink-0 font-semibold text-proton hover:underline"
                >
                  {t("proj.openQuarantine")}
                </button>
              </p>
            )}
            {done.failed > 0 && <p className="text-danger">{t("dup.failed", { n: done.failed })}</p>}
            {done.items
              .filter((i) => !i.ok)
              .map((i) => (
                <p key={i.id} className="truncate text-faint" title={`${i.path}\n${i.message}`}>
                  <span className="font-mono">{i.path}</span> · {i.message}
                </p>
              ))}
          </div>
        )}

        {!work && report && (
          <>
            <div className="mb-3 flex items-center justify-between gap-3">
              <div className="text-xs text-muted">
                <p>
                  {groups.length === 0
                    ? t("dup.none")
                    : t("dup.summary", { n: groups.length, size: formatBytes(wasted) })}
                  {report.cancelled && ` · ${t("scan.stoppedEarly")}`}
                </p>
                {report.hidden > 0 && <p className="mt-0.5">{t("dup.hidden", { n: report.hidden })}</p>}
                {report.unreadable > 0 && (
                  <p className="mt-0.5">{t("dup.unreadable", { n: report.unreadable })}</p>
                )}
              </div>
              {groups.length > 0 && (
                <button
                  onClick={() => setConfirming(true)}
                  disabled={chosen.length === 0}
                  className="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-gb px-3 py-2 text-xs font-bold text-white hover:bg-gbdark disabled:opacity-50"
                >
                  <Archive size={13} /> {t("apps.quarantine")} (
                  {formatBytes(chosen.reduce((s, f) => s + f.size, 0))})
                </button>
              )}
            </div>
            <div className="space-y-3">
              {groups.slice(0, limit).map((g) => {
                const left = g.files.filter((f) => !selected.has(f.id)).length;
                return (
                  <div key={g.files[0].id} className="rounded-xl border border-line bg-panel px-4 py-3">
                    <p className="mb-1.5 text-xs text-muted">
                      {t("dup.group", { n: g.files.length, size: formatBytes(g.size) })}
                    </p>
                    {g.files.map((f) => {
                      const last = left === 1 && !selected.has(f.id);
                      return (
                        <label
                          key={f.id}
                          className={`flex items-center gap-3 py-1 ${last ? "" : "cursor-pointer"}`}
                        >
                          <input
                            type="checkbox"
                            checked={selected.has(f.id)}
                            disabled={last}
                            onChange={() => toggle(f.id)}
                            className="h-4 w-4 accent-proton disabled:opacity-40"
                          />
                          <span
                            className="min-w-0 flex-1 truncate font-mono text-xs text-ink"
                            title={f.path}
                          >
                            {f.path}
                          </span>
                          {last && (
                            <span className="shrink-0 text-xs font-semibold text-safe">
                              {t("dup.keep")}
                            </span>
                          )}
                          <span className="shrink-0 text-xs tabular-nums text-faint">
                            {formatDate(f.modified, lang)}
                          </span>
                          <button
                            onClick={(e) => {
                              e.preventDefault();
                              api.reveal(f.path).catch(() => {});
                            }}
                            aria-label={t("space.reveal")}
                            title={t("space.reveal")}
                            className="shrink-0 rounded-md p-1 text-proton hover:bg-proton/10"
                          >
                            <ExternalLink size={13} />
                          </button>
                        </label>
                      );
                    })}
                  </div>
                );
              })}
            </div>
            {groups.length > limit && (
              <button
                onClick={() => setLimit((n) => n + STEP)}
                className="mt-3 w-full rounded-xl border border-line py-2 text-xs font-semibold text-muted hover:text-ink"
              >
                {t("dup.more", { n: groups.length - limit })}
              </button>
            )}
          </>
        )}
      </div>

      <ConfirmDialog
        open={confirming}
        ghosts={chosen}
        allowPermanent={false}
        onCancel={() => setConfirming(false)}
        onConfirm={move}
        busy={false}
      />
    </div>
  );
}
