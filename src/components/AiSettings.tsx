import { useEffect, useRef, useState } from "react";
import { Check, ExternalLink, RefreshCw } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api } from "../lib/api";
import { useI18n } from "../i18n";
import type { AiProvider, CliStatus, Settings } from "../types";

type Mode = "cli" | "api" | "endpoint";

const CLIS = [
  {
    id: "claude_cli",
    name: "Claude Code",
    login: "claude auth login",
    install: "https://code.claude.com/docs/en/setup",
    models: ["haiku", "sonnet", "opus"],
  },
  {
    id: "codex_cli",
    name: "Codex",
    login: "codex login",
    install: "https://developers.openai.com/codex/cli",
    models: ["gpt-6-luna"],
  },
  {
    id: "grok_cli",
    name: "Grok Build",
    login: "grok login",
    install: "https://docs.x.ai/build/overview",
    models: ["grok-4.6", "grok-4.5"],
  },
] as const;

const APIS = [
  {
    id: "anthropic",
    name: "Anthropic",
    keys: "https://platform.claude.com/settings/keys",
    hint: "sk-ant-...",
    models: ["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"],
  },
  {
    id: "openai",
    name: "OpenAI",
    keys: "https://platform.openai.com/api-keys",
    hint: "sk-...",
    models: ["gpt-6-luna"],
  },
  {
    id: "xai",
    name: "xAI (Grok)",
    keys: "https://console.x.ai",
    hint: "xai-...",
    models: ["grok-4.7", "grok-4.6"],
  },
  {
    id: "nvidia",
    name: "NVIDIA",
    keys: "https://build.nvidia.com",
    hint: "nvapi-...",
    models: ["z-ai/glm-5.3-flash"],
  },
] as const;

const modeOf = (id: AiProvider): Mode =>
  id === "endpoint" ? "endpoint" : id.endsWith("_cli") ? "cli" : "api";

const inputClass =
  "w-full rounded-lg border border-line bg-panel2 px-3 py-2 font-mono text-xs text-ink placeholder:text-faint focus:border-proton/50 focus:outline-none";
const buttonClass =
  "inline-flex items-center gap-1.5 rounded-lg border border-line bg-panel px-3 py-2 text-xs font-semibold text-ink transition-colors hover:bg-panel2 disabled:opacity-50";

export function AiSettings({
  settings,
  onSaved,
}: {
  settings: Settings;
  onSaved: (s: Settings) => void;
}) {
  const { t } = useI18n();
  const [provider, setProvider] = useState<AiProvider>(settings.ai_provider);
  const [model, setModel] = useState(settings.ai_models[settings.ai_provider] ?? "");
  const [baseUrl, setBaseUrl] = useState(settings.llm_base_url);
  const [key, setKey] = useState("");
  const [savedKeys, setSavedKeys] = useState<string[]>([]);
  const [clis, setClis] = useState<CliStatus[] | null>(null);
  const [busy, setBusy] = useState<"save" | "test" | null>(null);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const asked = useRef(false);

  const mode = modeOf(provider);
  const cli = CLIS.find((c) => c.id === provider);
  const service = APIS.find((a) => a.id === provider);
  const hasKey = savedKeys.includes(provider);

  const loadKeys = () => api.aiKeyStatus().then(setSavedKeys).catch(() => {});
  const loadClis = () => {
    setClis(null);
    api.aiCliStatus().then(setClis).catch(() => setClis([]));
  };

  useEffect(() => {
    void loadKeys();
  }, []);
  useEffect(() => {
    if (mode !== "cli" || asked.current) return;
    asked.current = true;
    loadClis();
  }, [mode]);

  const choose = (id: AiProvider) => {
    setProvider(id);
    setModel(settings.ai_models[id] ?? "");
    setKey("");
    setResult(null);
  };

  const save = async (apiKey: string | null, test: boolean) => {
    setBusy(test ? "test" : "save");
    setResult(null);
    try {
      onSaved(
        await api.setAi(provider, model, mode === "endpoint" ? baseUrl : null, apiKey),
      );
      setKey("");
      await loadKeys();
      setResult(
        test
          ? { ok: true, text: t("set.ai.testOk", { answer: await api.aiTest() }) }
          : { ok: true, text: t("set.ai.saved") },
      );
    } catch (e) {
      setResult({ ok: false, text: String(e) });
    } finally {
      setBusy(null);
    }
  };

  const cliState = (id: string) => {
    if (!clis) return t("set.ai.cli.checking");
    const s = clis.find((c) => c.provider === id);
    if (!s?.path) return t("set.ai.cli.missing");
    if (!s.logged_in) return t("set.ai.cli.loggedOut");
    return t(s.api_billing ? "set.ai.cli.apiBilling" : "set.ai.cli.ready");
  };
  const current = clis?.find((c) => c.provider === provider);

  return (
    <div>
      <p className="mb-3 text-xs text-muted">{t("set.ai.desc")}</p>

      <div className="flex gap-2" role="group" aria-label={t("set.ai.title")}>
        {(
          [
            ["cli", "claude_cli"],
            ["api", "anthropic"],
            ["endpoint", "endpoint"],
          ] as [Mode, AiProvider][]
        ).map(([m, first]) => (
          <button
            key={m}
            aria-pressed={mode === m}
            disabled={busy !== null}
            onClick={() =>
              mode !== m &&
              choose(modeOf(settings.ai_provider) === m ? settings.ai_provider : first)
            }
            className={`flex-1 rounded-xl border px-3 py-3 text-sm font-semibold transition-colors ${
              mode === m
                ? "border-proton/50 bg-proton/10 text-proton"
                : "border-line bg-panel text-muted hover:text-ink"
            }`}
          >
            {t(`set.ai.mode.${m}`)}
          </button>
        ))}
      </div>
      <p className="mt-2 text-xs leading-relaxed text-muted">{t(`set.ai.modeDesc.${mode}`)}</p>

      <div className="mt-4 space-y-3">
        {mode === "cli" && (
          <>
            <div className="space-y-1.5">
              {CLIS.map((c) => (
                <Choice
                  key={c.id}
                  name={c.name}
                  detail={cliState(c.id)}
                  active={provider === c.id}
                  disabled={busy !== null}
                  onClick={() => choose(c.id)}
                />
              ))}
            </div>
            {cli && current && !current.path && (
              <p className="text-xs text-muted">{t("set.ai.cli.installHelp", { name: cli.name })}</p>
            )}
            {cli && current?.path && !current.logged_in && (
              <p className="text-xs text-muted">
                {t("set.ai.cli.loginHelp")}{" "}
                <code className="select-all rounded bg-panel2 px-1.5 py-0.5 font-mono text-ink">
                  {cli.login}
                </code>
              </p>
            )}
            {current?.path && (
              <p className="break-all font-mono text-xs text-faint">
                {[current.version, current.path].filter(Boolean).join("  ")}
              </p>
            )}
            <div className="flex gap-2">
              <button onClick={loadClis} disabled={!clis} className={buttonClass}>
                <RefreshCw size={13} className={clis ? "" : "animate-spin"} />
                {t("set.ai.cli.recheck")}
              </button>
              {cli && (
                <button onClick={() => void openUrl(cli.install).catch(() => {})} className={buttonClass}>
                  <ExternalLink size={13} /> {t("set.ai.cli.guide", { name: cli.name })}
                </button>
              )}
            </div>
          </>
        )}

        {mode === "api" && (
          <div className="grid grid-cols-2 gap-1.5">
            {APIS.map((a) => (
              <Choice
                key={a.id}
                name={a.name}
                detail={t(savedKeys.includes(a.id) ? "set.ai.keySaved" : "set.ai.keyNone")}
                active={provider === a.id}
                disabled={busy !== null}
                onClick={() => choose(a.id)}
              />
            ))}
          </div>
        )}

        {mode === "endpoint" && (
          <label className="block">
            <span className="mb-1 block text-xs text-faint">{t("set.ai.base")}</span>
            <input
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="http://localhost:11434/v1"
              spellCheck={false}
              className={inputClass}
            />
          </label>
        )}

        {mode !== "cli" && (
          <div>
            <label className="block">
              <span className="mb-1 block text-xs text-faint">
                {t(mode === "endpoint" ? "set.ai.keyOptional" : "set.ai.key")}
              </span>
              <input
                type="password"
                value={key}
                onChange={(e) => setKey(e.target.value)}
                placeholder={hasKey ? t("set.ai.keyKeep") : (service?.hint ?? "")}
                autoComplete="off"
                spellCheck={false}
                className={inputClass}
              />
            </label>
            <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs">
              <span className="text-faint">{t("set.ai.note")}</span>
              {service && (
                <button
                  onClick={() => void openUrl(service.keys).catch(() => {})}
                  className="inline-flex items-center gap-1 font-semibold text-proton hover:underline"
                >
                  <ExternalLink size={12} /> {t("set.ai.getKey", { name: service.name })}
                </button>
              )}
              {hasKey && (
                <button
                  onClick={() => void save("", false)}
                  disabled={busy !== null}
                  className="font-semibold text-danger hover:underline"
                >
                  {t("set.ai.keyDelete")}
                </button>
              )}
            </div>
          </div>
        )}

        <label className="block">
          <span className="mb-1 block text-xs text-faint">{t("set.ai.model")}</span>
          <input
            value={model}
            onChange={(e) => setModel(e.target.value)}
            list="ai-models"
            placeholder={
              mode === "cli"
                ? t("set.ai.modelCli")
                : service
                  ? t("set.ai.modelDefault", { model: service.models[0] })
                  : "llama3.3"
            }
            spellCheck={false}
            className={inputClass}
          />
          <datalist id="ai-models">
            {(cli ?? service)?.models.map((m) => <option key={m} value={m} />)}
          </datalist>
        </label>

        <div className="flex items-center gap-2">
          <button
            onClick={() => void save(key.trim() || null, false)}
            disabled={busy !== null}
            className="rounded-lg bg-proton px-4 py-2 text-xs font-bold text-void hover:brightness-110 disabled:opacity-50"
          >
            {t("set.ai.save")}
          </button>
          <button
            onClick={() => void save(key.trim() || null, true)}
            disabled={busy !== null}
            className={buttonClass}
          >
            {t(busy === "test" ? "set.ai.testing" : "set.ai.test")}
          </button>
        </div>
        {result && (
          <p
            role="status"
            className={`whitespace-pre-wrap break-words text-xs ${result.ok ? "text-proton" : "text-danger"}`}
          >
            {result.text}
          </p>
        )}
      </div>

      <p className="mt-4 text-xs leading-relaxed text-faint">{t("set.ai.privacy")}</p>
    </div>
  );
}

function Choice({
  name,
  detail,
  active,
  disabled,
  onClick,
}: {
  name: string;
  detail: string;
  active: boolean;
  disabled: boolean;
  onClick: () => void;
}) {
  return (
    <button
      aria-pressed={active}
      disabled={disabled}
      onClick={onClick}
      className={`flex w-full items-center gap-3 rounded-xl border px-3 py-2.5 text-left transition-colors ${
        active ? "border-proton/50 bg-proton/10" : "border-line bg-panel2 hover:border-proton/30"
      }`}
    >
      <span className="text-sm font-semibold text-ink">{name}</span>
      <span className="ml-auto text-xs text-muted">{detail}</span>
      <Check size={14} className={active ? "text-proton" : "invisible"} />
    </button>
  );
}
