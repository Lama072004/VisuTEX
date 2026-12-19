/**
 * Befehle der Code-Add-ons in der Oberfläche (AD-8): hält Manifest- und dynamische Befehle, führt sie
 * über `addons_run_command` im auslösenden Fenster aus und stellt Menüband, Befehlspalette,
 * Tastenkürzel und Fortschrittszeile über einen Kontext bereit. Die Logik steckt in `addonCommands.ts`.
 */
import { createContext, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Loader2 } from "lucide-react";
import { api, isTauri } from "../api";
import type { AddonCommandSpec, InstalledAddon } from "../api";
import type { ShortcutCommand } from "../shortcuts/shortcuts";
import { collectCommands, createRunController, inPlace, parseCommandKey, shortcutCommands, unavailableReason } from "./addonCommands";
import type { AddonCommand, CommandRun } from "./addonCommands";

export type AddonCommandsApi = {
  commands: AddonCommand[];
  /** für Kürzel-Verwaltung und globale Kürzel (alle Befehle) */
  shortcutCommands: ShortcutCommand[];
  /** für die Befehlspalette (nur Befehle mit Ort `palette`) */
  paletteCommands: ShortcutCommand[];
  /** Hinweis zu einer Kennung `addon:<id>:<befehl>`, warum sie in dieser Ansicht nicht geht */
  reasonForKey: (key: string) => string | null;
  runs: CommandRun[];
  /** Hinweis, warum der Befehl in dieser Ansicht nicht geht (`null`: geht) */
  reasonFor: (command: Pick<AddonCommand, "mode">) => string | null;
  /** Kennung `addon:<id>:<befehl>` → Befehl ausführen; `false`, wenn es ihn nicht gibt */
  runByKey: (key: string) => boolean;
  run: (command: AddonCommand) => void;
  cancel: (runId: string) => void;
  wait: (runId: string) => void;
  stopAddon: (runId: string) => void;
};

const EMPTY: AddonCommandsApi = {
  commands: [],
  shortcutCommands: [],
  paletteCommands: [],
  reasonForKey: () => null,
  runs: [],
  reasonFor: () => null,
  runByKey: () => false,
  run: () => undefined,
  cancel: () => undefined,
  wait: () => undefined,
  stopAddon: () => undefined,
};

export const AddonCommandsContext = createContext<AddonCommandsApi>(EMPTY);
export const useAddonCommandsContext = () => useContext(AddonCommandsContext);

type Options = {
  addons: InstalledAddon[];
  mode: "visual" | "code";
  notify: (message: string, kind?: "info" | "error") => void;
  t: (text: string) => string;
};

export function useAddonCommands({ addons, mode, notify, t }: Options): AddonCommandsApi {
  const [dynamic, setDynamic] = useState<Record<string, AddonCommandSpec[]>>({});
  const [runs, setRuns] = useState<CommandRun[]>([]);
  const live = useRef({ notify, t, mode });
  live.current = { notify, t, mode };

  // Dynamische Befehle: Stand beim Start des Fensters, danach Änderungen; sie enden mit dem Prozess.
  useEffect(() => {
    if (!isTauri) return;
    let active = true;
    const unlisten: Array<() => void> = [];
    void api
      .addonsDynamicCommands()
      .then((list) => {
        if (!active) return;
        setDynamic((current) => ({ ...Object.fromEntries(list.map((entry) => [entry.addonId, entry.commands])), ...current }));
      })
      .catch(() => undefined);
    void api.onAddonCommands((change) => setDynamic((current) => ({ ...current, [change.addonId]: change.commands }))).then((off) => (active ? unlisten.push(off) : off()));
    void api
      .onAddonStatus((status) => {
        if (status.state === "stopped" || status.state === "failed") setDynamic((current) => (current[status.id]?.length ? { ...current, [status.id]: [] } : current));
      })
      .then((off) => (active ? unlisten.push(off) : off()));
    return () => {
      active = false;
      unlisten.forEach((off) => off());
    };
  }, []);

  const controller = useRef<ReturnType<typeof createRunController> | null>(null);
  if (controller.current === null) {
    controller.current = createRunController({
      run: (addonId, command, runId) => api.addonsRunCommand(addonId, command, runId),
      cancel: (runId) => api.addonsCancelCommand(runId),
      stop: (addonId) => api.addonsStop(addonId),
      onChange: setRuns,
      onError: (message) => live.current.notify(message, "error"),
    });
  }
  useEffect(() => () => controller.current?.dispose(), []);

  const commands = useMemo(() => collectCommands(addons, dynamic), [addons, dynamic]);
  const shortcuts = useMemo(() => shortcutCommands(commands), [commands]);
  const palette = useMemo(() => {
    const keys = new Set(commands.filter((command) => inPlace(command, "palette")).map((command) => command.key));
    return shortcuts.filter((command) => keys.has(command.id));
  }, [commands, shortcuts]);

  return useMemo<AddonCommandsApi>(() => {
    const reasonFor = (command: Pick<AddonCommand, "mode">) => {
      const needs = unavailableReason(command, mode);
      if (needs === null) return null;
      return needs === "visual" ? t("Nur in der visuellen Ansicht verfügbar.") : t("Nur in der Code-Ansicht verfügbar.");
    };
    const run = (command: AddonCommand) => {
      const reason = reasonFor(command);
      if (reason) {
        notify(`${command.addonName}: ${reason}`, "info");
        return;
      }
      void controller.current?.start(command);
    };
    return {
      commands,
      shortcutCommands: shortcuts,
      paletteCommands: palette,
      reasonForKey: (key) => {
        const command = commands.find((entry) => entry.key === key);
        return command ? reasonFor(command) : null;
      },
      runs,
      reasonFor,
      run,
      runByKey: (key) => {
        const parsed = parseCommandKey(key);
        const command = parsed && commands.find((entry) => entry.key === key);
        if (!command) return false;
        run(command);
        return true;
      },
      cancel: (runId) => controller.current?.cancel(runId),
      wait: (runId) => controller.current?.wait(runId),
      stopAddon: (runId) => controller.current?.stopAddon(runId),
    };
  }, [commands, shortcuts, palette, runs, mode, notify, t]);
}

/** Fortschrittszeile laufender Add-on-Befehle (Statuszeile): „Titel läuft … [Abbrechen]“ usw. */
export function AddonCommandRuns({ t }: { t: (text: string) => string }): ReactNode {
  const { runs, cancel, wait, stopAddon } = useAddonCommandsContext();
  if (runs.length === 0) return null;
  return (
    <>
      {runs.map((run) => (
        <span key={run.runId} className={`addon-status-item addon-command-run level-${run.phase === "unresponsive" ? "warning" : "info"}`} role="status" title={`${t("Add-on")}: ${run.addonName}`}>
          {run.phase === "unresponsive" ? (
            <>
              {run.addonName}: {t("Das Add-on antwortet nicht.")}{" "}
              <button type="button" className="link-button" onClick={() => wait(run.runId)}>{t("Warten")}</button>{" "}
              <button type="button" className="link-button" onClick={() => stopAddon(run.runId)}>{t("Add-on beenden")}</button>
            </>
          ) : (
            <>
              <Loader2 size={12} className="spin" aria-hidden="true" /> {run.phase === "cancelling" ? `${run.title} – ${t("wird abgebrochen …")}` : `${run.title} ${t("läuft …")}`}
              {run.phase === "running" && (
                <>
                  {" "}
                  <button type="button" className="link-button" onClick={() => cancel(run.runId)}>{t("Abbrechen")}</button>
                </>
              )}
            </>
          )}
        </span>
      ))}
    </>
  );
}
