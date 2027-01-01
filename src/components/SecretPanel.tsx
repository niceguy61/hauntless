import { useEffect, useMemo, useState } from "react";
import { Bot, ExternalLink, GitBranch, KeyRound, Loader2, ShieldCheck, Square } from "lucide-react";
import type { DriveInfo, SecretFinding, SecretProgress, SecretReport } from "../types";
import { api, onSecretProgress } from "../lib/api";
import { useI18n } from "../i18n";
import { ScopePicker } from "./ScopePicker";

const SHOWN = 300;

export function SecretPanel({
  drives,
  selectedRoots,
  exclusions,
  onRootsChange,
}: {
  drives: DriveInfo[];
  selectedRoots: string[];
  exclusions: string[];
  onRootsChange: (roots: string[]) => void;
}) {
  const { t } = useI18n();
  const [report, setReport] = useState<SecretReport | null>(null);
  const [progress, setProgress] = useState<SecretProgress | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const un = onSecretProgress(setProgress);
    return () => {
      un.then((f) => f());
      // 화면을 떠나면 결과를 볼 수 없으므로 검사도 멈춘다.
      api.cancelSecretScan().catch(() => {});
    };
  }, []);

  const run = async () => {
    setLoading(true);
    setError(null);
    setReport(null);
    setProgress(null);
    try {
      setReport(await api.secretScan(selectedRoots));
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  };

  const byFile = useMemo(() => {
    const m = new Map<string, SecretFinding[]>();
    for (const f of report?.findings.slice(0, SHOWN) ?? []) {
      const list = m.get(f.file);
      if (list) list.push(f);
      else m.set(f.file, [f]);
    }
    return [...m.entries()];
  }, [report]);

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div className="border-b border-line px-8 py-5">
        <div className="flex items-end justify-between gap-4">
          <div>
            <h1 className="flex items-center gap-2 text-2xl font-bold text-ink">
              <KeyRound size={22} className="text-amber" /> {t("secret.title")}
            </h1>
            <p className="mt-1 text-sm text-muted">{t("secret.desc")}</p>
          </div>
          <button
            onClick={loading ? () => api.cancelSecretScan().catch(() => {}) : run}
            className={`inline-flex shrink-0 items-center gap-2 rounded-xl px-6 py-3 text-sm font-bold transition-all active:scale-[0.98] ${
              loading
                ? "border border-line bg-panel text-muted hover:text-danger"
                : "bg-amber text-void hover:brightness-110"
            }`}
          >
            {loading ? <Square size={15} /> : <KeyRound size={17} />}
            {loading ? t("scan.cancel") : report ? t("cve.rescan") : t("cve.scan")}
          </button>
        </div>
        <div className="mt-3">
          <ScopePicker
            drives={drives}
            roots={selectedRoots}
            exclusions={exclusions}
            onChange={onRootsChange}
            disabled={loading}
          />
        </div>
        <p className="mt-2 text-xs text-faint">{t("secret.skips")}</p>
      </div>

      <div className="flex-1 overflow-y-auto px-8 py-6">
        {loading && (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-muted">
            <Loader2 size={28} className="animate-spin text-proton" />
            <p className="text-sm">
              {t("secret.progress", {
                n: progress?.files ?? 0,
                f: progress?.found ?? 0,
              })}
            </p>
            <p className="max-w-xl truncate font-mono text-xs text-faint">
              {progress?.current_path ?? ""}
            </p>
          </div>
        )}

        {error && (
          <div className="rounded-2xl border border-danger/30 bg-danger/10 p-4 text-sm text-danger">
            {error}
          </div>
        )}

        {report && !loading && (
          <>
            <p className="text-sm text-muted">
              {t("secret.summary", {
                n: report.total,
                files: report.files,
                s: (report.duration_ms / 1000).toFixed(1),
              })}
            </p>
            {report.cancelled && (
              <p className="mt-1 text-xs text-amber">{t("secret.cancelled")}</p>
            )}
            {report.skipped_large + report.unreadable > 0 && (
              <p className="mt-1 text-xs text-amber">
                {t("secret.notRead", {
                  large: report.skipped_large,
                  err: report.unreadable,
                })}
              </p>
            )}

            {report.total === 0 && !report.cancelled ? (
              <div className="mt-10 flex flex-col items-center text-center">
                <ShieldCheck size={44} className="text-safe" strokeWidth={1.4} />
                <p className="mt-4 text-sm font-semibold text-ink">{t("secret.none")}</p>
              </div>
            ) : (
              report.total > 0 && (
                <p className="mt-3 rounded-xl border border-amber/30 bg-amber/10 p-3 text-xs text-amber">
                  {t("secret.advice")}
                </p>
              )
            )}

            <div className="mt-4 space-y-3">
              {byFile.map(([file, items]) => (
                <div
                  key={file}
                  className="overflow-hidden rounded-2xl border border-line bg-panel"
                >
                  <div className="flex items-center gap-3 border-b border-line px-4 py-3">
                    <p className="min-w-0 flex-1 truncate font-mono text-xs text-ink" title={file}>
                      {file}
                    </p>
                    {items[0].ai_tool && (
                      <span className="inline-flex shrink-0 items-center gap-1 rounded-full border border-proton/40 bg-proton/10 px-2.5 py-1 text-xs font-bold text-proton">
                        <Bot size={12} /> {t("secret.aiConfig", { tool: items[0].ai_tool })}
                      </span>
                    )}
                    {items[0].tracked !== null && (
                      <span
                        className={`inline-flex shrink-0 items-center gap-1 rounded-full border px-2.5 py-1 text-xs font-bold ${
                          items[0].tracked
                            ? "border-transparent bg-danger text-void"
                            : "border-line bg-panel2 text-muted"
                        }`}
                      >
                        <GitBranch size={12} />
                        {t(items[0].tracked ? "secret.tracked" : "secret.untracked")}
                      </span>
                    )}
                    <button
                      onClick={() => api.reveal(file).catch(() => {})}
                      className="inline-flex shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-xs font-medium text-proton hover:bg-proton/10"
                    >
                      <ExternalLink size={12} /> {t("secret.open")}
                    </button>
                  </div>
                  <div className="divide-y divide-line/60">
                    {items.map((f, i) => (
                      <div key={i} className="flex items-center gap-3 px-4 py-2.5 text-xs">
                        <span
                          className={`shrink-0 rounded-md border px-1.5 py-0.5 font-bold ${
                            f.confidence === "high"
                              ? "border-danger/50 bg-danger/5 text-danger"
                              : "border-amber/50 bg-amber/5 text-amber"
                          }`}
                        >
                          {t(f.confidence === "high" ? "secret.high" : "secret.medium")}
                        </span>
                        <span className="font-semibold text-ink">{f.label}</span>
                        <span className="text-faint">{t("secret.line", { n: f.line })}</span>
                        <span className="ml-auto truncate font-mono text-muted">{f.preview}</span>
                      </div>
                    ))}
                  </div>
                </div>
              ))}
            </div>
            {report.total > SHOWN && (
              <p className="mt-4 text-center text-xs text-amber">
                {t("secret.more", { n: SHOWN, total: report.total })}
              </p>
            )}
          </>
        )}

        {!report && !loading && !error && (
          <div className="flex h-full flex-col items-center justify-center text-center">
            <KeyRound size={48} className="text-line" strokeWidth={1.2} />
            <p className="mt-4 text-sm text-faint">{t("secret.startHint")}</p>
          </div>
        )}
      </div>
    </div>
  );
}
