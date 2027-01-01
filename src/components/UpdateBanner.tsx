import { useState } from "react";
import { Download, X } from "lucide-react";
import { useI18n } from "../i18n";
import type { UpdaterState } from "../lib/updater";

/** 진행 상황이나 오류를 한 줄로. 보여줄 것이 없으면 null. */
export function updateStatus(
  u: UpdaterState,
  t: (key: string, vars?: Record<string, string | number>) => string,
): string | null {
  switch (u.stage) {
    case "checking":
      return t("update.checking");
    case "latest":
      return t("update.latest");
    case "available":
      return t("update.available", { version: u.update?.version ?? "" });
    case "downloading":
      return u.percent === null
        ? t("update.downloading")
        : t("update.downloadingPct", { pct: u.percent });
    case "installing":
      return t("update.installing");
    case "error":
      return t(u.update ? "update.installFailed" : "update.checkFailed", {
        error: u.error ?? "",
      });
    default:
      return null;
  }
}

export function UpdateBanner({ updater }: { updater: UpdaterState }) {
  const { t } = useI18n();
  const [dismissed, setDismissed] = useState(false);
  const { update, stage, install } = updater;
  if (!update || dismissed || stage === "checking") return null;
  const working = stage === "downloading" || stage === "installing";

  return (
    <div
      role="status"
      className="flex shrink-0 items-center gap-3 border-b border-proton/30 bg-proton/10 px-8 py-3"
    >
      <Download size={16} className="shrink-0 text-proton" />
      <div className="min-w-0 flex-1">
        <p className="text-sm font-semibold text-ink">{updateStatus(updater, t)}</p>
        {stage === "available" && (
          <p className="mt-0.5 text-xs text-muted">{t("update.restartNote")}</p>
        )}
      </div>
      {!working && (
        <>
          <button
            onClick={() => void install()}
            className="shrink-0 rounded-lg bg-proton px-4 py-2 text-xs font-bold text-void hover:brightness-110"
          >
            {t(stage === "error" ? "update.retry" : "update.install")}
          </button>
          <button
            onClick={() => setDismissed(true)}
            aria-label={t("update.later")}
            title={t("update.later")}
            className="shrink-0 rounded-lg p-2 text-muted hover:text-ink"
          >
            <X size={16} />
          </button>
        </>
      )}
    </div>
  );
}
