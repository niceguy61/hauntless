import { AlertTriangle, Folder, FolderPlus, HardDrive, User, X } from "lucide-react";
import type { DriveInfo } from "../types";
import { formatBytes, pickFolders } from "../lib/api";
import { addFolders, excludedBy, folderRoots, toggleDrive } from "../lib/scope";
import { useI18n } from "../i18n";

const CHIP =
  "inline-flex items-center gap-2 rounded-xl border px-3.5 py-2 text-xs font-semibold transition-colors disabled:opacity-60";
const ON = "border-proton/50 bg-proton/10 text-proton";
const OFF = "border-line bg-panel text-muted hover:text-ink";

/** 스캔 범위 선택: 프로필만 / 드라이브 / 원하는 폴더 여러 개. */
export function ScopePicker({
  drives,
  roots,
  exclusions,
  onChange,
  disabled = false,
  center = false,
}: {
  drives: DriveInfo[];
  roots: string[];
  exclusions: string[];
  onChange: (roots: string[]) => void;
  disabled?: boolean;
  center?: boolean;
}) {
  const { t } = useI18n();
  const mounts = drives.map((d) => d.mount);
  const folders = folderRoots(roots, mounts);
  const align = center ? "justify-center" : "";

  const add = async () => {
    const picked = await pickFolders(t("scope.pickTitle"));
    if (picked.length > 0) onChange(addFolders(roots, picked, mounts));
  };

  return (
    <div className="space-y-2">
      <div className={`flex flex-wrap items-center gap-2 ${align}`}>
        <button
          onClick={() => onChange([])}
          disabled={disabled}
          aria-pressed={roots.length === 0}
          className={`${CHIP} ${roots.length === 0 ? ON : OFF}`}
        >
          <User size={14} /> {t("idle.profileOnly")}
        </button>
        {drives.map((d) => {
          const active = roots.includes(d.mount);
          return (
            <button
              key={d.mount}
              onClick={() => onChange(toggleDrive(roots, d.mount))}
              disabled={disabled}
              aria-pressed={active}
              title={`${formatBytes(d.free)} / ${formatBytes(d.total)}`}
              className={`${CHIP} ${active ? ON : OFF}`}
            >
              <HardDrive size={14} /> {d.mount}
              {d.label ? ` · ${d.label}` : ""}
            </button>
          );
        })}
        <button
          onClick={add}
          disabled={disabled}
          className={`${CHIP} border-dashed border-line text-muted hover:border-proton/40 hover:text-proton`}
        >
          <FolderPlus size={14} /> {t("scope.addFolder")}
        </button>
      </div>

      {folders.length > 0 && (
        <div className={`flex flex-wrap items-center gap-2 ${align}`}>
          {folders.map((f) => {
            const ex = excludedBy(f, exclusions);
            return (
              <span
                key={f}
                title={ex ? t("scope.excluded", { path: ex }) : f}
                className={`inline-flex max-w-full items-center gap-2 rounded-xl border py-1.5 pl-3 pr-1.5 text-xs font-semibold ${
                  ex ? "border-amber/50 bg-amber/10 text-amber" : ON
                }`}
              >
                {ex ? <AlertTriangle size={14} /> : <Folder size={14} />}
                <span className="truncate font-mono">{f}</span>
                <button
                  onClick={() => onChange(roots.filter((r) => r !== f))}
                  disabled={disabled}
                  aria-label={t("scope.remove", { path: f })}
                  className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md hover:bg-panel2 disabled:opacity-60"
                >
                  <X size={13} />
                </button>
              </span>
            );
          })}
        </div>
      )}

      {folders.map((f) => {
        const ex = excludedBy(f, exclusions);
        return ex ? (
          <p key={f} className={`text-xs text-amber ${center ? "text-center" : ""}`}>
            {t("scope.excludedWarn", { path: f })}
          </p>
        ) : null;
      })}
      {roots.length > folders.length && (
        <p className={`text-xs text-amber ${center ? "text-center" : ""}`}>
          {t("idle.driveWarn")}
        </p>
      )}
    </div>
  );
}
