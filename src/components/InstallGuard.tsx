import { useEffect, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink, ShieldCheck } from "lucide-react";
import type { GuardStatus } from "../types";
import { api } from "../lib/api";
import { useI18n } from "../i18n";

const SAFE_CHAIN = "https://github.com/AikidoSec/safe-chain#installation";
const SFW = "https://github.com/SocketDev/sfw-free#installation";

/** 악성 패키지 설치를 막는 외부 도구가 켜져 있는지 보여 준다. 설치는 사용자가 직접 한다. */
export function InstallGuard() {
  const { t } = useI18n();
  const [status, setStatus] = useState<GuardStatus | null>(null);

  useEffect(() => {
    api.installGuard().then(setStatus).catch(() => {});
    // 안내를 보고 설치한 뒤 돌아오면 바뀐 상태를 보여 준다.
    const again = () => void api.installGuard().then(setStatus).catch(() => {});
    window.addEventListener("focus", again);
    return () => window.removeEventListener("focus", again);
  }, []);

  if (!status) return null;
  const on = status.shells.filter((s) => s.on).map((s) => s.name);
  const off = status.shells.filter((s) => !s.on).map((s) => s.name);
  const chain = status.safe_chain !== null || on.length > 0;

  const rows = [
    {
      name: "Aikido Safe Chain",
      about: t("guard.safeChain"),
      url: SAFE_CHAIN,
      installed: chain,
      good: chain && on.length > 0 && off.length === 0,
      label: !chain
        ? t("guard.none")
        : on.length === 0
          ? t("guard.off")
          : off.length > 0
            ? t("guard.partial")
            : t("guard.on"),
      notes: chain
        ? [
            on.length > 0 && t("guard.onIn", { list: on.join(", ") }),
            off.length > 0 && t("guard.offIn", { list: off.join(", ") }),
          ]
        : [],
    },
    {
      name: "Socket Firewall Free",
      about: t("guard.sfw"),
      url: SFW,
      installed: status.sfw !== null,
      good: status.sfw !== null,
      label: status.sfw ? t("guard.installed") : t("guard.none"),
      notes: status.sfw ? [t("guard.sfwUse")] : [],
    },
  ];

  return (
    <section className="rounded-2xl border border-line bg-panel p-5">
      <h2 className="flex items-center gap-2 text-sm font-bold text-ink">
        <ShieldCheck size={16} className="text-proton" /> {t("guard.title")}
      </h2>
      <p className="mb-3 mt-1 text-xs text-muted">{t("guard.desc")}</p>
      <div className="space-y-1.5">
        {rows.map((r) => (
          <div key={r.name} className="flex items-center gap-3 rounded-xl border border-line bg-panel2 px-3 py-2.5">
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-2 text-sm font-semibold text-ink">
                {r.name}
                <span
                  className={`rounded-md border px-1.5 py-0.5 text-[10px] font-bold ${
                    r.good
                      ? "border-safe/40 bg-safe/10 text-safe"
                      : r.installed
                        ? "border-amber/50 bg-amber/10 text-amber"
                        : "border-line text-faint"
                  }`}
                >
                  {r.label}
                </span>
              </span>
              <span className="mt-0.5 block text-xs text-muted">{r.about}</span>
              {r.notes.filter(Boolean).map((n) => (
                <span key={String(n)} className="mt-0.5 block text-xs text-faint">
                  {n}
                </span>
              ))}
            </span>
            <button
              onClick={() => void openUrl(r.url).catch(() => {})}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line px-3 py-1.5 text-xs font-semibold text-muted hover:text-ink"
            >
              <ExternalLink size={12} /> {t("guard.guide")}
            </button>
          </div>
        ))}
      </div>
      <p className="mt-2 text-xs text-faint">{t("guard.limit")}</p>
    </section>
  );
}
