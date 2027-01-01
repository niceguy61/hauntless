import { useCallback, useEffect, useState } from "react";
import { Archive, ExternalLink, Loader2, PackageX, RefreshCw, Search } from "lucide-react";
import type { AppEntry, AppList, DeleteReport, Leftovers } from "../types";
import { api, formatBytes, relativeAge } from "../lib/api";
import { useI18n } from "../i18n";
import { ConfirmDialog } from "./ConfirmDialog";

const POLL_MS = 2000;

type Sort = "name" | "size" | "unused";

type Step =
  | { at: "list" }
  | { at: "starting" | "waiting" | "searching"; app: AppEntry }
  | { at: "found"; app: AppEntry; left: Leftovers };

/** 앱의 공식 제거 프로그램을 열고, 제거가 끝나면 남은 폴더를 보여 준다. */
export function AppsPanel({
  onQuarantineChange,
  onOpenQuarantine,
}: {
  onQuarantineChange: () => void;
  onOpenQuarantine: () => void;
}) {
  const { t, lang } = useI18n();
  const [list, setList] = useState<AppList | null>(null);
  const [step, setStep] = useState<Step>({ at: "list" });
  const [asking, setAsking] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>("name");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<DeleteReport | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    api.appList().then(setList).catch((e) => setError(String(e)));
  }, []);
  useEffect(load, [load]);

  const back = useCallback(() => {
    setStep({ at: "list" });
    load();
  }, [load]);

  const start = async (app: AppEntry) => {
    setAsking(null);
    setError(null);
    setDone(null);
    setStep({ at: "starting", app });
    try {
      await api.appUninstall(app.id);
      setStep({ at: "waiting", app });
    } catch (e) {
      setError(String(e));
      back();
    }
  };

  // 제거 프로그램은 다른 프로그램을 띄우고 먼저 끝나기도 해서, 앱 목록에서 사라졌는지를 본다.
  const waiting = step.at === "waiting" ? step.app : null;
  useEffect(() => {
    if (!waiting) return;
    let live = true;
    let timer = 0;
    const check = async () => {
      try {
        const installed = await api.appInstalled(waiting.id);
        if (!live) return;
        if (!installed) {
          setStep({ at: "searching", app: waiting });
          return;
        }
      } catch {
        // 다음 차례에 다시 확인한다.
      }
      if (live) timer = window.setTimeout(check, POLL_MS);
    };
    timer = window.setTimeout(check, POLL_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [waiting]);

  const searching = step.at === "searching" ? step.app : null;
  useEffect(() => {
    if (!searching) return;
    let live = true;
    api
      .appLeftovers()
      .then((left) => {
        if (!live) return;
        setSelected(new Set());
        setStep({ at: "found", app: searching, left });
      })
      .catch((e) => {
        if (!live) return;
        setError(String(e));
        back();
      });
    return () => {
      live = false;
    };
  }, [searching, back]);

  const items = step.at === "found" ? step.left.items : [];
  const blocked = step.at === "found" ? step.left.blocked : [];
  const chosen = items.filter((i) => selected.has(i.id));
  const okCount = done?.items.filter((i) => i.ok).length ?? 0;

  const toggle = (id: string) =>
    setSelected((prev) => {
      const next = new Set(prev);
      if (!next.delete(id)) next.add(id);
      return next;
    });

  const remove = async () => {
    setBusy(true);
    setError(null);
    try {
      const rep = await api.deleteLeftovers(chosen.map((i) => i.id));
      const gone = new Set(rep.items.filter((i) => i.ok).map((i) => i.id));
      setStep((s) =>
        s.at === "found"
          ? { ...s, left: { ...s.left, items: s.left.items.filter((i) => !gone.has(i.id)) } }
          : s,
      );
      setDone(rep);
      onQuarantineChange();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  const q = query.trim().toLowerCase();
  const apps = (list?.apps ?? [])
    .filter((a) => `${a.name} ${a.publisher ?? ""}`.toLowerCase().includes(q))
    .sort((a, b) => {
      if (sort === "size") return b.size - a.size;
      // 기록이 없는 앱은 안 쓰는 앱인지 알 수 없으므로 뒤로 보낸다.
      if (sort === "unused" && a.last_used !== b.last_used)
        return (a.last_used ?? Infinity) - (b.last_used ?? Infinity);
      return a.name.localeCompare(b.name);
    });

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div className="flex items-end justify-between gap-4 border-b border-line px-8 py-5">
        <div>
          <h1 className="flex items-center gap-2 text-2xl font-bold text-ink">
            <PackageX size={22} className="text-proton" /> {t("apps.title")}
          </h1>
          <p className="mt-1 text-sm text-muted">{t("apps.desc")}</p>
        </div>
        {step.at === "list" && list?.supported && (
          <button
            onClick={load}
            className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-line bg-panel px-3 py-2 text-xs font-semibold text-muted hover:text-ink"
          >
            <RefreshCw size={13} /> {t("apps.refresh")}
          </button>
        )}
      </div>

      <div className="flex-1 overflow-y-auto px-8 py-6">
        {error && (
          <div className="mb-4 rounded-2xl border border-danger/30 bg-danger/10 p-4 text-sm text-danger">
            {error}
          </div>
        )}

        {step.at === "list" && !list && !error && (
          <Loader2 size={24} className="mx-auto mt-16 animate-spin text-proton" />
        )}
        {step.at === "list" && list && !list.supported && (
          <p className="text-sm text-muted">{t("apps.unsupported")}</p>
        )}

        {step.at === "list" && list?.supported && (
          <>
            <div className="mb-3 flex items-center gap-3">
              <label className="flex flex-1 items-center gap-2 rounded-xl border border-line bg-panel px-3 py-2 text-muted">
                <Search size={15} />
                <input
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                  placeholder={t("apps.search")}
                  className="w-full bg-transparent text-sm text-ink outline-none placeholder:text-faint"
                />
              </label>
              <select
                value={sort}
                onChange={(e) => setSort(e.target.value as Sort)}
                aria-label={t("apps.sort")}
                className="rounded-lg border border-line bg-panel2 px-2 py-2 text-xs text-ink"
              >
                <option value="name">{t("apps.byName")}</option>
                <option value="size">{t("apps.bySize")}</option>
                <option value="unused">{t("apps.byUnused")}</option>
              </select>
            </div>
            <p className="mb-3 text-xs text-faint">{t("apps.usedNote")}</p>
            {apps.length === 0 && <p className="text-sm text-muted">{t("apps.none")}</p>}
            <div className="space-y-1.5">
              {apps.map((a) => (
                <div
                  key={a.id}
                  className="flex items-center gap-3 rounded-xl border border-line bg-panel px-4 py-2.5"
                >
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-semibold text-ink">{a.name}</span>
                    <span className="block truncate text-xs text-faint">
                      {[a.publisher, a.version].filter(Boolean).join(" · ")}
                    </span>
                  </span>
                  {asking === a.id ? (
                    <>
                      <span className="text-xs text-muted">{t("apps.ask")}</span>
                      <button
                        onClick={() => setAsking(null)}
                        className="rounded-lg border border-line px-3 py-1.5 text-xs font-semibold text-muted hover:text-ink"
                      >
                        {t("confirm.cancel")}
                      </button>
                      <button
                        autoFocus
                        onClick={() => start(a)}
                        className="rounded-lg bg-gb px-3 py-1.5 text-xs font-bold text-white hover:bg-gbdark"
                      >
                        {t("apps.openUninstaller")}
                      </button>
                    </>
                  ) : (
                    <>
                      {a.running && (
                        <span className="shrink-0 rounded-md border border-safe/40 bg-safe/10 px-1.5 py-0.5 text-[10px] font-bold text-safe">
                          {t("apps.running")}
                        </span>
                      )}
                      <span className="shrink-0 text-xs text-muted">
                        {a.last_used
                          ? t("proj.lastUsed", { age: relativeAge(a.last_used, lang) })
                          : t("apps.noRecord")}
                      </span>
                      <span className="w-16 shrink-0 text-right text-xs tabular-nums text-muted">
                        {a.size > 0 ? formatBytes(a.size) : ""}
                      </span>
                      <button
                        onClick={() => setAsking(a.id)}
                        className="shrink-0 rounded-lg border border-line px-3 py-1.5 text-xs font-semibold text-muted hover:text-danger"
                      >
                        {t("apps.uninstall")}
                      </button>
                    </>
                  )}
                </div>
              ))}
            </div>
          </>
        )}

        {(step.at === "starting" || step.at === "waiting" || step.at === "searching") && (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-center">
            <Loader2 size={28} className="animate-spin text-proton" />
            <p className="text-sm font-semibold text-ink">
              {t(step.at === "searching" ? "apps.searching" : "apps.waiting", { name: step.app.name })}
            </p>
            {step.at === "waiting" && (
              <>
                <p className="text-xs text-muted">{t("apps.waitingHint")}</p>
                <button
                  onClick={back}
                  className="rounded-lg border border-line bg-panel px-4 py-2 text-xs font-semibold text-muted hover:text-ink"
                >
                  {t("apps.stopWaiting")}
                </button>
              </>
            )}
          </div>
        )}

        {step.at === "found" && (
          <>
            <div className="mb-4 flex items-center justify-between gap-3">
              <div>
                <p className="text-sm font-bold text-ink">{t("apps.removed", { name: step.app.name })}</p>
                <p className="mt-0.5 text-xs text-muted">
                  {items.length > 0 ? t("apps.pick", { n: items.length }) : t("apps.clean")}
                </p>
              </div>
              <div className="flex shrink-0 gap-2">
                <button
                  onClick={back}
                  disabled={busy}
                  className="rounded-lg border border-line bg-panel px-3 py-2 text-xs font-semibold text-muted hover:text-ink disabled:opacity-50"
                >
                  {t("apps.back")}
                </button>
                {items.length > 0 && (
                  <button
                    onClick={() => setConfirming(true)}
                    disabled={chosen.length === 0 || busy}
                    className="inline-flex items-center gap-1.5 rounded-lg bg-gb px-3 py-2 text-xs font-bold text-white hover:bg-gbdark disabled:opacity-50"
                  >
                    <Archive size={13} /> {t("apps.quarantine")} (
                    {formatBytes(chosen.reduce((s, i) => s + i.size, 0))})
                  </button>
                )}
              </div>
            </div>

            {done && (
              <div className="mb-3 space-y-1 rounded-xl border border-line bg-panel2 p-3 text-xs">
                {okCount > 0 && (
                  <p className="flex items-center gap-2 text-ink">
                    {t("proj.done", { n: okCount })}
                    <button
                      onClick={onOpenQuarantine}
                      className="shrink-0 font-semibold text-proton hover:underline"
                    >
                      {t("proj.openQuarantine")}
                    </button>
                  </p>
                )}
                {done.failed > 0 && <p className="text-danger">{t("apps.failed", { n: done.failed })}</p>}
                {done.items
                  .filter((i) => !i.ok)
                  .map((i) => (
                    <p key={i.id} className="truncate text-faint" title={`${i.path}\n${i.message}`}>
                      <span className="font-mono">{i.path}</span> · {i.message}
                    </p>
                  ))}
              </div>
            )}

            <div className="space-y-1.5">
              {items.map((i) => (
                <label
                  key={i.id}
                  className="flex cursor-pointer items-center gap-3 rounded-xl border border-line bg-panel px-4 py-2.5"
                >
                  <input
                    type="checkbox"
                    checked={selected.has(i.id)}
                    onChange={() => toggle(i.id)}
                    className="h-4 w-4 accent-proton"
                  />
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm font-semibold text-ink">{i.name}</span>
                    <span className="block truncate font-mono text-xs text-faint" title={i.path}>
                      {i.path}
                    </span>
                  </span>
                  <span className="shrink-0 text-sm font-bold tabular-nums text-ink">
                    {formatBytes(i.size)}
                  </span>
                  <Reveal path={i.path} />
                </label>
              ))}
            </div>

            {blocked.length > 0 && (
              <div className="mt-4 text-xs text-muted">
                <p>{t("apps.blocked")}</p>
                {blocked.map((p) => (
                  <p key={p} className="mt-1 flex items-center gap-2 font-mono text-faint">
                    <span className="truncate">{p}</span>
                    <Reveal path={p} />
                  </p>
                ))}
              </div>
            )}
          </>
        )}
      </div>

      <ConfirmDialog
        open={confirming}
        ghosts={chosen}
        allowPermanent={false}
        onCancel={() => setConfirming(false)}
        onConfirm={remove}
        busy={busy}
      />
    </div>
  );
}

function Reveal({ path }: { path: string }) {
  const { t } = useI18n();
  return (
    <button
      onClick={(e) => {
        e.preventDefault();
        api.reveal(path).catch(() => {});
      }}
      aria-label={t("space.reveal")}
      title={t("space.reveal")}
      className="shrink-0 rounded-md p-1 text-proton hover:bg-proton/10"
    >
      <ExternalLink size={13} />
    </button>
  );
}
