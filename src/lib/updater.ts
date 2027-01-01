import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { useCallback, useEffect, useState } from "react";
import { whenIdle } from "./api";

export type UpdateStage =
  | "idle"
  | "checking"
  | "latest"
  | "available"
  | "downloading"
  | "installing"
  | "error";

export interface UpdaterState {
  current: string;
  stage: UpdateStage;
  update: Update | null;
  /** 내려받은 비율(0~100). 서버가 전체 크기를 주지 않으면 null. */
  percent: number | null;
  error: string | null;
  /** quiet면 실패를 화면에 알리지 않는다(시작할 때 하는 자동 확인용). */
  checkNow: (quiet?: boolean) => Promise<void>;
  install: () => Promise<void>;
}

export function useUpdater(): UpdaterState {
  const [current, setCurrent] = useState("");
  const [stage, setStage] = useState<UpdateStage>("idle");
  const [update, setUpdate] = useState<Update | null>(null);
  const [percent, setPercent] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

  const checkNow = useCallback(async (quiet = false) => {
    setStage("checking");
    setError(null);
    try {
      const found = await check({ timeout: 15000 });
      setUpdate(found);
      setStage(found ? "available" : "latest");
    } catch (e) {
      setError(quiet ? null : String(e));
      setStage(quiet ? "idle" : "error");
    }
  }, []);

  const install = useCallback(async () => {
    if (!update) return;
    setError(null);
    setPercent(null);
    setStage("downloading");
    try {
      let total = 0;
      let done = 0;
      await update.download((e) => {
        if (e.event === "Started") total = e.data.contentLength ?? 0;
        if (e.event === "Progress") {
          done += e.data.chunkLength;
          if (total > 0) setPercent(Math.min(100, Math.round((done / total) * 100)));
        }
      });
      setStage("installing");
      // 설치가 시작되면 앱이 바로 종료되므로, 진행 중인 삭제·복구·패치가 끝난 뒤에 설치한다.
      await whenIdle();
      await update.install();
    } catch (e) {
      setError(String(e));
      setStage("error");
    }
  }, [update]);

  useEffect(() => {
    getVersion().then(setCurrent).catch(() => {});
    if (import.meta.env.PROD) void checkNow(true);
  }, [checkNow]);

  return { current, stage, update, percent, error, checkNow, install };
}
