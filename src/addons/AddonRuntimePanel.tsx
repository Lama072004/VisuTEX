/**
 * Laufzeit-Bereich eines Code-Add-ons in der Verwaltung (Plan R1 A.5.3/A.5.4, AD-11): Zustands-Chip,
 * Neu starten, Protokoll, Daten-Ordner, Einstellungsformular aus dem Manifest, Entwicklermodus und die
 * Anzeige „offene Anfragen / antwortet nicht“. Die Anzeigeregeln stehen in `addonRuntimeView.ts`.
 */
import { useCallback, useEffect, useState } from "react";
import { Copy, FileText, FolderOpen, RefreshCw, RotateCcw, Settings } from "lucide-react";
import { api, errorText } from "../api";
import type { AddonRuntimeStatus, AddonSettingSpec, InstalledAddon } from "../api";
import { useT } from "../i18n";
import { changedSettings, requestsNote, restartInSeconds, settingsDraft, sinceText, stateChip } from "./addonRuntimeView";
import { fieldError } from "./addonUi";
import type { FieldValue } from "./addonUi";

const LOG_LINES = 1000;

type Props = {
  addon: InstalledAddon;
  status: AddonRuntimeStatus | undefined;
  /** Liste neu laden (Entwicklermodus geändert) */
  onChanged: () => void;
};

export function AddonRuntimePanel({ addon, status, onChanged }: Props) {
  const t = useT();
  const id = addon.manifest.id;
  const schema = addon.manifest.settings ?? [];
  const [panel, setPanel] = useState<"log" | "settings" | null>(null);
  const [message, setMessage] = useState("");
  const [now, setNow] = useState(() => Date.now());

  // Sekundentakt nur für die Anzeige „seit …“/„Neustart in …“ solange ein Add-on läuft oder neu startet
  const ticking = status?.state === "running" || status?.restartAt !== undefined;
  useEffect(() => {
    if (!ticking) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [ticking]);

  const chip = stateChip(status);
  const wanted = addon.enabled && addon.codeEnabled;
  const note = status ? requestsNote(status) : null;
  const restartIn = status ? restartInSeconds(status, now) : null;
  const run = async (action: () => Promise<unknown>) => {
    try {
      setMessage("");
      await action();
    } catch (error) {
      setMessage(errorText(error));
    }
  };

  return (
    <div className="addon-runtime">
      <div className="addon-runtime-state">
        <span className={`addon-state-chip state-${chip.kind}`} role="status">{t(chip.label)}</span>
        {status?.state === "running" && status.pid !== undefined && (
          <small className="muted">
            {t("seit")} {sinceText(status.since, now)} · PID {status.pid}
          </small>
        )}
        {status?.reason && chip.kind !== "running" && <small className="addon-state-reason">{status.reason}</small>}
        {restartIn !== null && (
          <small className="muted">
            {t("Automatischer Neustart in")} {restartIn} s
          </small>
        )}
        {note && (
          <small className={note.kind === "unresponsive" ? "addon-state-warning" : "muted"}>
            {note.kind === "unresponsive"
              ? `${t("antwortet nicht")} (${note.seconds} s, ${note.pending} ${t("offene Anfragen")})`
              : `${note.pending} ${note.pending === 1 ? t("offene Anfrage") : t("offene Anfragen")}`}
          </small>
        )}
        {status?.devMode && <span className="addon-dev-badge">{t("Entwicklermodus")}</span>}
      </div>
      {status?.garbageHint && (
        <p className="addon-state-warning small">{t("Das Add-on schreibt Text auf die Standardausgabe. Meldungen gehören auf stderr oder in $/log.")}</p>
      )}
      <div className="button-row left addon-runtime-buttons">
        <button type="button" className="small" disabled={!wanted} title={wanted ? t("Liest das Manifest neu ein und startet den Prozess neu.") : t("Code aktivieren, um das Add-on zu starten.")} onClick={() => void run(async () => { await api.addonsRestart(id); })}>
          <RotateCcw size={14} /> {t("Neu starten")}
        </button>
        <button type="button" className={`small${panel === "log" ? " active" : ""}`} aria-pressed={panel === "log"} onClick={() => setPanel(panel === "log" ? null : "log")}>
          <FileText size={14} /> {t("Protokoll anzeigen")}
        </button>
        {schema.length > 0 && (
          <button type="button" className={`small${panel === "settings" ? " active" : ""}`} aria-pressed={panel === "settings"} onClick={() => setPanel(panel === "settings" ? null : "settings")}>
            <Settings size={14} /> {t("Einstellungen")}
          </button>
        )}
        <button type="button" className="small" onClick={() => void run(() => api.addonsOpenDataFolder(id))}>
          <FolderOpen size={14} /> {t("Daten-Ordner öffnen")}
        </button>
        <label className="addon-code-ack small" title={t("Mitschnitt aller Nachrichten (<id>.trace.jsonl), absolute Befehlspfade erlaubt, kein automatischer Neustart nach Absturz.")}>
          <input
            type="checkbox"
            checked={addon.devMode === true}
            onChange={(event) => void run(async () => { await api.addonsSetDevMode(id, event.currentTarget.checked); onChanged(); })}
          />
          <span>{t("Entwicklermodus")}</span>
        </label>
      </div>
      {message && <p className="form-error">{message}</p>}
      {panel === "log" && <AddonLogView id={id} status={status} />}
      {panel === "settings" && schema.length > 0 && <AddonSettingsForm id={id} schema={schema} />}
    </div>
  );
}

function AddonLogView({ id, status }: { id: string; status: AddonRuntimeStatus | undefined }) {
  const t = useT();
  const [lines, setLines] = useState<string[] | null>(null);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const state = status?.state;
  const load = useCallback(async () => {
    try {
      setLines(await api.addonsLog(id, LOG_LINES));
      setError("");
    } catch (logError) {
      setError(errorText(logError));
    }
  }, [id]);
  // beim Öffnen und bei jedem Zustandswechsel neu lesen
  useEffect(() => {
    void load();
  }, [load, state]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText((lines ?? []).join("\n"));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch (copyError) {
      setError(errorText(copyError));
    }
  };

  return (
    <div className="addon-log">
      <div className="button-row left">
        <button type="button" className="small" onClick={() => void load()}>
          <RefreshCw size={14} /> {t("Aktualisieren")}
        </button>
        <button type="button" className="small" disabled={!lines?.length} onClick={() => void copy()}>
          <Copy size={14} /> {copied ? t("Kopiert") : t("Kopieren")}
        </button>
        <button type="button" className="small" onClick={() => void api.addonsOpenLogFolder().catch((openError) => setError(errorText(openError)))}>
          <FolderOpen size={14} /> {t("Ordner öffnen")}
        </button>
        <small className="muted">{t("Letzte 1000 Zeilen")}</small>
      </div>
      {error && <p className="form-error">{error}</p>}
      <pre className="addon-log-text" tabIndex={0} aria-label={t("Protokoll")}>
        {lines === null ? "" : lines.length === 0 ? t("Noch keine Protokollzeilen.") : lines.join("\n")}
      </pre>
    </div>
  );
}

function AddonSettingsForm({ id, schema }: { id: string; schema: AddonSettingSpec[] }) {
  const t = useT();
  const [saved, setSaved] = useState<Record<string, FieldValue> | null>(null);
  const [draft, setDraft] = useState<Record<string, FieldValue>>({});
  const [error, setError] = useState("");
  const [done, setDone] = useState(false);

  const schemaKey = JSON.stringify(schema);
  useEffect(() => {
    let active = true;
    api
      .addonsSettingsGet(id)
      .then((result) => {
        if (!active) return;
        const values = settingsDraft(schema, result.values);
        setSaved(values);
        setDraft(values);
      })
      .catch((loadError) => active && setError(errorText(loadError)));
    return () => {
      active = false;
    };
    // Schema nur bei echter Änderung (Update des Add-ons) neu lesen, nicht bei jedem Neuladen der Liste
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, schemaKey]);

  const set = (key: string, value: FieldValue) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setError("");
    setDone(false);
  };
  const dirty = saved !== null && Object.keys(changedSettings(schema, saved, draft)).length > 0;
  const submit = async () => {
    if (!saved) return;
    const problem = fieldError(schema, draft, t);
    if (problem) {
      setError(problem);
      return;
    }
    try {
      const values = settingsDraft(schema, await api.addonsSettingsSet(id, changedSettings(schema, saved, draft)));
      setSaved(values);
      setDraft(values);
      setDone(true);
    } catch (saveError) {
      setError(errorText(saveError));
    }
  };

  if (saved === null) return error ? <p className="form-error">{error}</p> : null;
  return (
    <form
      className="form-grid addon-settings"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      {schema.map((field) =>
        field.type === "boolean" ? (
          <label key={field.key} className="checkbox form-checkbox">
            <input type="checkbox" checked={draft[field.key] === true} onChange={(event) => set(field.key, event.currentTarget.checked)} />
            {field.label}
          </label>
        ) : (
          <label key={field.key} className="form-field">
            <span>{field.label}</span>
            {field.type === "choice" ? (
              <select value={String(draft[field.key] ?? "")} onChange={(event) => set(field.key, event.currentTarget.value)}>
                {(field.choices ?? []).map((choice) => (
                  <option key={choice} value={choice}>{choice}</option>
                ))}
              </select>
            ) : field.type === "number" ? (
              <input
                type="number"
                value={Number.isFinite(draft[field.key] as number) ? Number(draft[field.key]) : ""}
                min={field.min}
                max={field.max}
                onChange={(event) => set(field.key, event.currentTarget.value === "" ? Number.NaN : Number(event.currentTarget.value))}
              />
            ) : (
              <input
                type={field.type === "secret" ? "password" : "text"}
                value={String(draft[field.key] ?? "")}
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => set(field.key, event.currentTarget.value)}
              />
            )}
          </label>
        ),
      )}
      {error && <p className="form-error">{error}</p>}
      <div className="button-row left">
        <button type="submit" className="primary small" disabled={!dirty}>{t("Einstellungen speichern")}</button>
        {done && <small className="muted">{t("Gespeichert.")}</small>}
      </div>
    </form>
  );
}
