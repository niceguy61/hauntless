import { useEffect, useRef, useState } from "react";
import { ChartPie, ChevronRight, ExternalLink, File, Folder, Loader2, Square, Zap } from "lucide-react";
import type { DriveInfo, SpaceChange, SpaceItem, SpaceProgress, SpaceReport, SpaceView } from "../types";
import { api, formatBytes, onSpaceProgress } from "../lib/api";
import { squarify } from "../lib/treemap";
import { LOCALE, useI18n } from "../i18n";
import { ScopePicker } from "./ScopePicker";

const MAP_HEIGHT = 380;

export function SpacePanel({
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
  const { t, lang } = useI18n();
  const [report, setReport] = useState<SpaceReport | null>(null);
  const [progress, setProgress] = useState<SpaceProgress | null>(null);
  /** 최상위부터 지금 폴더까지. 마지막이 화면에 보이는 폴더. */
  const [trail, setTrail] = useState<SpaceView[]>([]);
  const [changes, setChanges] = useState<SpaceChange[]>([]);
  const [tab, setTab] = useState<"map" | "changes">("map");
  const [base, setBase] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  /** 마지막으로 누른 검사가 빠른 검사인지. */
  const [fast, setFast] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // 파일 목록을 통째로 읽는 방식이라 NTFS 드라이브 전체를 골랐을 때만 쓸 수 있다.
  const canFast =
    selectedRoots.length > 0 &&
    selectedRoots.every(
      (r) =>
        /^[a-z]:[\\/]?$/i.test(r) &&
        drives.some((d) => d.fs === "NTFS" && d.mount[0]?.toLowerCase() === r[0].toLowerCase()),
    );

  useEffect(() => {
    const un = onSpaceProgress(setProgress);
    return () => {
      un.then((f) => f());
      // 화면을 떠나면 결과를 볼 수 없으므로 검사도 멈춘다.
      api.cancelSpaceScan().catch(() => {});
    };
  }, []);

  /** 고른 폴더가 하나뿐이면 최상위를 건너뛰고 그 폴더부터 보여 준다. */
  const openTop = async () => {
    const top = await api.spaceView("");
    const only = top.items.length === 1 && top.items[0].is_dir ? top.items[0].path : null;
    setTrail([only ? await api.spaceView(only) : top]);
    setChanges(await api.spaceChanges());
  };

  const attempt = async (work: () => Promise<void>) => {
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(String(e));
    }
  };

  const run = async (quick: boolean) => {
    setLoading(true);
    setFast(quick);
    setReport(null);
    setProgress(null);
    setTrail([]);
    setTab("map");
    await attempt(async () => {
      const r = await api.spaceScan(selectedRoots, quick);
      await openTop();
      setBase(r.compared_to);
      setReport(r);
    });
    setLoading(false);
  };

  const open = (path: string) =>
    attempt(async () => {
      const next = await api.spaceView(path);
      setTrail((prev) => [...prev, next]);
    });

  const compare = (at: number) =>
    attempt(async () => {
      await api.spaceCompare(at);
      setBase(at);
      await openTop();
    });

  const here = trail[trail.length - 1];
  const when = (unix: number) =>
    new Date(unix * 1000).toLocaleString(LOCALE[lang], { dateStyle: "medium", timeStyle: "short" });
  const nameOf = (path: string) =>
    path === "" ? t("space.top") : (path.split(/[\\/]/).filter(Boolean).pop() ?? path);

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <div className="border-b border-line px-8 py-5">
        <div className="flex items-end justify-between gap-4">
          <div>
            <h1 className="flex items-center gap-2 text-2xl font-bold text-ink">
              <ChartPie size={22} className="text-proton" /> {t("space.title")}
            </h1>
            <p className="mt-1 text-sm text-muted">{t("space.desc")}</p>
          </div>
          <div className="flex shrink-0 gap-2">
            {canFast && !loading && (
              <button
                onClick={() => run(true)}
                className="inline-flex shrink-0 items-center gap-2 rounded-xl border border-proton/50 bg-proton/10 px-5 py-3 text-sm font-bold text-proton transition-all hover:bg-proton/20 active:scale-[0.98]"
              >
                <Zap size={16} /> {t("space.fast")}
              </button>
            )}
            <button
              onClick={loading ? () => api.cancelSpaceScan().catch(() => {}) : () => run(false)}
              className={`inline-flex shrink-0 items-center gap-2 rounded-xl px-6 py-3 text-sm font-bold transition-all active:scale-[0.98] ${
                loading
                  ? "border border-line bg-panel text-muted hover:text-danger"
                  : "bg-proton text-void hover:brightness-110"
              }`}
            >
              {loading ? <Square size={15} /> : <ChartPie size={17} />}
              {loading ? t("scan.cancel") : report ? t("cve.rescan") : t("space.scan")}
            </button>
          </div>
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
        {canFast && <p className="mt-2 text-xs text-faint">{t("space.fastHint")}</p>}
      </div>

      <div className="flex-1 overflow-y-auto px-8 py-6">
        {error && (
          <div className="mb-4 rounded-2xl border border-danger/30 bg-danger/10 p-4 text-sm text-danger">
            {error}
          </div>
        )}

        {loading && (
          <div className="flex h-full flex-col items-center justify-center gap-3 text-muted">
            <Loader2 size={28} className="animate-spin text-proton" />
            <p className="text-sm">
              {fast
                ? t("space.fastProgress", { n: progress?.files ?? 0 })
                : t("space.progress", {
                    n: progress?.files ?? 0,
                    size: formatBytes(progress?.bytes ?? 0),
                  })}
            </p>
            <p className="max-w-xl truncate font-mono text-xs text-faint">
              {progress?.current_path ?? ""}
            </p>
          </div>
        )}

        {report && here && !loading && (
          <>
            <div className="flex flex-wrap items-center justify-between gap-3">
              <p className="text-sm text-muted">
                {t("space.summary", {
                  size: formatBytes(report.size),
                  files: report.files,
                  s: (report.duration_ms / 1000).toFixed(1),
                })}
              </p>
              {base !== null && (
                <label className="flex items-center gap-2 text-xs text-muted">
                  {t("space.compareTo")}
                  <select
                    value={base}
                    onChange={(e) => compare(Number(e.target.value))}
                    className="rounded-lg border border-line bg-panel2 px-2 py-1.5 text-xs text-ink"
                  >
                    {report.snapshots.map((s) => (
                      <option key={s} value={s}>
                        {when(s)}
                      </option>
                    ))}
                  </select>
                </label>
              )}
            </div>
            {report.cancelled && (
              <p className="mt-1 text-xs text-amber">{t("space.cancelled")}</p>
            )}
            {report.unreadable > 0 && (
              <p className="mt-1 text-xs text-amber">
                {t("space.unreadable", { n: report.unreadable })}
              </p>
            )}
            {base === null && !report.cancelled && (
              <p className="mt-1 text-xs text-faint">{t("space.noBase")}</p>
            )}

            <div className="mt-4 flex gap-2" role="tablist">
              {(["map", "changes"] as const).map((k) => (
                <button
                  key={k}
                  role="tab"
                  aria-selected={tab === k}
                  onClick={() => setTab(k)}
                  disabled={k === "changes" && base === null}
                  className={`rounded-lg border px-3 py-2 text-xs font-semibold disabled:opacity-40 ${
                    tab === k
                      ? "border-proton/50 bg-proton/10 text-proton"
                      : "border-line bg-panel text-muted hover:text-ink"
                  }`}
                >
                  {k === "map" ? t("space.map") : t("space.changes")}
                  {k === "changes" && changes.length > 0 && ` (${changes.length})`}
                </button>
              ))}
            </div>

            {tab === "map" ? (
              <>
                <div className="my-3 flex flex-wrap items-center gap-1 text-xs">
                  {trail.map((v, i) => (
                    <span key={v.path} className="inline-flex items-center gap-1">
                      {i > 0 && <ChevronRight size={12} className="text-faint" />}
                      <button
                        onClick={() => setTrail(trail.slice(0, i + 1))}
                        disabled={i === trail.length - 1}
                        title={v.path}
                        className="rounded-md px-1.5 py-1 font-mono text-proton hover:bg-proton/10 disabled:font-bold disabled:text-ink disabled:hover:bg-transparent"
                      >
                        {i === 0 && v.path ? v.path : nameOf(v.path)}
                      </button>
                    </span>
                  ))}
                  <span className="ml-2 tabular-nums text-muted">{formatBytes(here.size)}</span>
                  <Delta value={here.delta} />
                </div>
                {here.items.length === 0 && here.rest === 0 ? (
                  <p className="py-10 text-center text-sm text-faint">{t("space.empty")}</p>
                ) : (
                  <>
                    <SpaceTiles view={here} onOpen={open} />
                    <ul className="mt-4 divide-y divide-line/60 rounded-2xl border border-line bg-panel">
                      {here.items.slice(0, 50).map((i) => (
                        <SpaceRow key={i.path} item={i} total={here.size} onOpen={open} />
                      ))}
                      {here.rest > 0 && (
                        <li className="flex items-center justify-between px-4 py-2.5 text-xs text-faint">
                          <span>{t("space.rest")}</span>
                          <span className="tabular-nums">
                            {formatBytes(
                              here.rest + here.items.slice(50).reduce((s, i) => s + i.size, 0),
                            )}
                          </span>
                        </li>
                      )}
                    </ul>
                  </>
                )}
              </>
            ) : changes.length === 0 ? (
              <p className="py-10 text-center text-sm text-faint">{t("space.noChanges")}</p>
            ) : (
              <ul className="mt-4 divide-y divide-line/60 rounded-2xl border border-line bg-panel">
                {changes.map((c) => (
                  <li key={c.path} className="flex items-center gap-3 px-4 py-2.5 text-xs">
                    <span className="w-24 shrink-0 text-right text-sm">
                      <Delta value={c.delta} />
                    </span>
                    <span className="min-w-0 flex-1 truncate font-mono text-ink" title={c.path}>
                      {c.path}
                    </span>
                    {c.gone ? (
                      <span className="shrink-0 text-faint">{t("space.gone")}</span>
                    ) : (
                      <Reveal path={c.path} />
                    )}
                  </li>
                ))}
              </ul>
            )}
          </>
        )}

        {!report && !loading && !error && (
          <div className="flex h-full flex-col items-center justify-center text-center">
            <ChartPie size={48} className="text-line" strokeWidth={1.2} />
            <p className="mt-4 text-sm text-faint">{t("space.startHint")}</p>
          </div>
        )}
      </div>
    </div>
  );
}

/** 늘어난 크기는 +, 줄어든 크기는 -. 1MB보다 작은 변화는 표시하지 않는다. */
function Delta({ value }: { value: number | null }) {
  if (value === null || Math.abs(value) < 1024 * 1024) return null;
  return (
    <b className={`tabular-nums ${value > 0 ? "text-amber" : "text-safe"}`}>
      {value > 0 ? "+" : "−"}
      {formatBytes(Math.abs(value))}
    </b>
  );
}

function Reveal({ path }: { path: string }) {
  const { t } = useI18n();
  return (
    <button
      onClick={() => api.reveal(path).catch(() => {})}
      aria-label={t("space.reveal")}
      title={t("space.reveal")}
      className="shrink-0 rounded-md p-1 text-proton hover:bg-proton/10"
    >
      <ExternalLink size={13} />
    </button>
  );
}

function SpaceRow({
  item,
  total,
  onOpen,
}: {
  item: SpaceItem;
  total: number;
  onOpen: (path: string) => void;
}) {
  const share = total > 0 ? (item.size / total) * 100 : 0;
  const Icon = item.is_dir ? Folder : File;
  return (
    <li className="flex items-center gap-3 px-4 py-2 text-xs">
      <Icon size={14} className={item.is_dir ? "shrink-0 text-proton" : "shrink-0 text-faint"} />
      {item.is_dir ? (
        <button
          onClick={() => onOpen(item.path)}
          title={item.path}
          className="min-w-0 flex-1 truncate text-left font-semibold text-ink hover:text-proton"
        >
          {item.name}
        </button>
      ) : (
        <span className="min-w-0 flex-1 truncate text-muted" title={item.path}>
          {item.name}
        </span>
      )}
      <Delta value={item.delta} />
      <span className="h-1.5 w-24 shrink-0 overflow-hidden rounded-full bg-panel2">
        <span className="block h-full rounded-full bg-proton" style={{ width: `${share}%` }} />
      </span>
      <span className="w-20 shrink-0 text-right font-bold tabular-nums text-ink">
        {formatBytes(item.size)}
      </span>
      <Reveal path={item.path} />
    </li>
  );
}

function SpaceTiles({ view, onOpen }: { view: SpaceView; onOpen: (path: string) => void }) {
  const { t } = useI18n();
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(900);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth || 900));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const sizes = view.items.map((i) => i.size);
  const tiles = squarify(view.rest > 0 ? [...sizes, view.rest] : sizes, width, MAP_HEIGHT);
  return (
    <div ref={ref} className="w-full">
      <svg width={width} height={MAP_HEIGHT}>
        {tiles.map((r, i) => {
          const item: SpaceItem | undefined = view.items[i];
          const name = item?.name ?? t("space.rest");
          const size = item?.size ?? view.rest;
          if (!r || r.w < 2 || r.h < 2) return null;
          const color = !item ? "#5b6480" : item.is_dir ? "#38bdf8" : "#9aa4c0";
          // 한글처럼 넓은 글자가 있으면 덜 넣는다.
          const wide = /[^\u0000-\u024f]/.test(name);
          const fit = Math.floor((r.w - 16) / (wide ? 12 : 7));
          return (
            <g
              key={item?.path ?? "rest"}
              onClick={item?.is_dir ? () => onOpen(item.path) : undefined}
              style={{ cursor: item?.is_dir ? "pointer" : "default" }}
            >
              <rect
                x={r.x + 1}
                y={r.y + 1}
                width={r.w - 2}
                height={r.h - 2}
                rx={Math.min(6, r.w / 4, r.h / 4)}
                fill={color}
                fillOpacity={0.16}
                stroke={color}
                strokeOpacity={0.5}
              />
              {r.w > 64 && r.h > 42 && (
                <>
                  <text x={r.x + 8} y={r.y + 20} fill="#eef7ff" fontSize="12" fontWeight="600">
                    {name.length > fit ? `${name.slice(0, fit - 1)}…` : name}
                  </text>
                  <text x={r.x + 8} y={r.y + 36} fill="#9aa4c0" fontSize="11">
                    {formatBytes(size)}
                  </text>
                </>
              )}
              <title>{`${name}\n${formatBytes(size)}${item ? `\n${item.path}` : ""}`}</title>
            </g>
          );
        })}
      </svg>
    </div>
  );
}
