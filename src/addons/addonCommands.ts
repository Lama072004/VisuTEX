/**
 * Befehle der Code-Add-ons (Plan R1 A.4.5, AD-8): Zusammenführen von Manifest und dynamischen
 * Befehlen, Kennungen `addon:<id>:<befehl>` für Befehlspalette und Tastenkürzel, Verfügbarkeit je
 * Ansicht, Gruppen für das Menüband und die Ablaufsteuerung eines Befehls (Fortschritt nach 500 ms,
 * Abbrechen, „antwortet nicht“). Ohne React/DOM – in Node testbar (`tests/addon-commands.test.mjs`).
 */
import type { AddonCommandSpec, InstalledAddon } from "../api";
import { ADDON_CATEGORY, comboProblem, normalizeCombo, resolveBindings } from "../shortcuts/shortcuts.ts";
import type { ShortcutCommand } from "../shortcuts/shortcuts.ts";

/** Höchstzahl Befehle je Add-on (A.4.5). */
export const MAX_COMMANDS_PER_ADDON = 100;
/** Erst ab dieser Dauer erscheint die Fortschrittszeile. */
export const PROGRESS_DELAY_MS = 500;
/** So lange wartet VisuTeX nach „Abbrechen“, bevor „antwortet nicht“ erscheint. */
export const UNRESPONSIVE_DELAY_MS = 5000;
/** Nach „Warten“ fragt VisuTeX erst nach dieser Zeit erneut. */
export const UNRESPONSIVE_RETRY_MS = 10000;

export type AddonCommand = AddonCommandSpec & {
  addonId: string;
  addonName: string;
  /** kam aus `commands.register` bzw. dem `initialize`-Ergebnis */
  dynamic: boolean;
  /** SVG-Symbole des Add-ons (Pfad → data:-URL) */
  icons: Record<string, string>;
  /** `addon:<id>:<befehl>` (Befehlspalette, Tastenkürzel) */
  key: string;
};

export const commandKey = (addonId: string, command: string) => `addon:${addonId}:${command}`;

export function parseCommandKey(key: string): { addonId: string; command: string } | null {
  const match = /^addon:([A-Za-z0-9._-]+):([A-Za-z0-9._-]+)$/.exec(key);
  return match ? { addonId: match[1], command: match[2] } : null;
}

/** Läuft der Code dieses Add-ons? Nur dann gibt es Befehle (Bausteine hängen nur an `enabled`). */
export const codeActive = (addon: InstalledAddon) => addon.hasCode && addon.enabled && addon.codeEnabled;

/**
 * Alle Befehle aktiver Code-Add-ons: zuerst die des Manifests, dann die dynamischen (gleiche ID →
 * der dynamische ersetzt den statischen). Höchstens [`MAX_COMMANDS_PER_ADDON`] je Add-on.
 */
export function collectCommands(addons: InstalledAddon[], dynamic: Record<string, AddonCommandSpec[]>): AddonCommand[] {
  const result: AddonCommand[] = [];
  for (const addon of addons) {
    if (!codeActive(addon)) continue;
    const id = addon.manifest.id;
    const merged = new Map<string, { spec: AddonCommandSpec; dynamic: boolean }>();
    for (const spec of addon.manifest.commands ?? []) merged.set(spec.id, { spec, dynamic: false });
    for (const spec of dynamic[id] ?? []) merged.set(spec.id, { spec, dynamic: true });
    let count = 0;
    for (const { spec, dynamic: isDynamic } of merged.values()) {
      if (count++ >= MAX_COMMANDS_PER_ADDON) break;
      result.push({
        ...spec,
        title: spec.title || spec.id,
        group: spec.group || addon.manifest.name,
        icon: spec.icon ?? "",
        places: spec.places?.length ? spec.places : ["ribbon", "palette"],
        mode: spec.mode || "any",
        addonId: id,
        addonName: addon.manifest.name,
        dynamic: isDynamic,
        icons: addon.icons,
        key: commandKey(id, spec.id),
      });
    }
  }
  return result;
}

export const inPlace = (command: AddonCommand, place: "ribbon" | "palette") => command.places.includes(place);

/** Befehle eines Ortes, nach Gruppe geordnet (Reihenfolge des ersten Auftretens). */
export function groupCommands(commands: AddonCommand[]): Array<{ group: string; commands: AddonCommand[] }> {
  const groups = new Map<string, AddonCommand[]>();
  for (const command of commands) {
    const list = groups.get(command.group) ?? [];
    list.push(command);
    groups.set(command.group, list);
  }
  return [...groups].map(([group, list]) => ({ group, commands: list }));
}

/** Passt der Befehl zur Ansicht? Sonst die Ansicht, die er braucht (die Oberfläche macht daraus den Hinweis). */
export function unavailableReason(command: Pick<AddonCommandSpec, "mode">, mode: "visual" | "code"): "visual" | "code" | null {
  if (command.mode === "visual" && mode !== "visual") return "visual";
  if (command.mode === "code" && mode !== "code") return "code";
  return null;
}

/**
 * Befehle für die Tastenkürzel-Verwaltung und die Befehlspalette: Beschriftung „*Add-on*: *Titel*“,
 * eigene Kategorie. Ein Vorschlag aus dem Manifest (`shortcut`) wird nur übernommen, wenn er zulässig
 * ist und weder ein festes Kürzel noch ein früher gelisteter Vorschlag ihn schon belegt – feste Kürzel
 * gewinnen immer.
 */
export function shortcutCommands(commands: AddonCommand[]): ShortcutCommand[] {
  const taken = new Set(resolveBindings({}).keys());
  return commands.map((command) => {
    const defaults: string[] = [];
    if (command.shortcut && comboProblem(command.shortcut) === null) {
      const combo = normalizeCombo(command.shortcut);
      if (!taken.has(combo)) {
        taken.add(combo);
        defaults.push(combo);
      }
    }
    return { id: command.key, label: `${command.addonName}: ${command.title}`, category: ADDON_CATEGORY, scope: "global", defaults };
  });
}

/** Fehlermeldung „*Add-on*: …“ (ohne Doppelung, wenn die Meldung schon so beginnt). */
export function addonErrorText(addonName: string, message: string): string {
  const text = message.replace(/\s+/g, " ").trim() || "Der Befehl ist fehlgeschlagen.";
  return text.startsWith(`${addonName}:`) ? text : `${addonName}: ${text}`;
}

// ---------------------------------------------------------------- Ablauf eines Befehls

/** `running`: läuft · `cancelling`: Abbruch gesendet · `unresponsive`: keine Antwort auf den Abbruch */
export type RunPhase = "running" | "cancelling" | "unresponsive";

export type CommandRun = { runId: string; addonId: string; addonName: string; title: string; phase: RunPhase };

type Timer = unknown;
export type RunDeps = {
  run: (addonId: string, command: string, runId: string) => Promise<unknown>;
  cancel: (runId: string) => Promise<unknown>;
  stop: (addonId: string) => Promise<unknown>;
  /** sichtbare Läufe (ab 500 ms) haben sich geändert */
  onChange: (runs: CommandRun[]) => void;
  onError: (message: string) => void;
  setTimer?: (callback: () => void, ms: number) => Timer;
  clearTimer?: (timer: Timer) => void;
};

type Entry = CommandRun & { visible: boolean; cancelled: boolean; timer: Timer | null };

/**
 * Führt Befehle aus und verwaltet die Fortschrittszeile: ab 500 ms sichtbar; nach „Abbrechen“ und 5 s
 * ohne Antwort „antwortet nicht“ mit „Warten“ (fragt nach 10 s erneut) bzw. „Add-on beenden“.
 */
export function createRunController(deps: RunDeps) {
  const entries = new Map<string, Entry>();
  const setTimer = deps.setTimer ?? ((callback, ms) => setTimeout(callback, ms));
  const clearTimer = deps.clearTimer ?? ((timer) => clearTimeout(timer as ReturnType<typeof setTimeout>));
  let counter = 0;

  const visible = (): CommandRun[] =>
    [...entries.values()].filter((entry) => entry.visible).map(({ runId, addonId, addonName, title, phase }) => ({ runId, addonId, addonName, title, phase }));
  const emit = () => deps.onChange(visible());
  const clear = (entry: Entry) => {
    if (entry.timer !== null) clearTimer(entry.timer);
    entry.timer = null;
  };
  const armUnresponsive = (entry: Entry, ms: number) => {
    clear(entry);
    entry.timer = setTimer(() => {
      entry.timer = null;
      if (!entries.has(entry.runId)) return;
      entry.phase = "unresponsive";
      entry.visible = true;
      emit();
    }, ms);
  };
  const finish = (entry: Entry) => {
    clear(entry);
    entries.delete(entry.runId);
    if (entry.visible) emit();
  };

  return {
    /** Befehl starten; die Zusage endet mit dem Befehl (Fehler gehen an `onError`, nie als Ablehnung). */
    start(command: Pick<AddonCommand, "addonId" | "addonName" | "id" | "title">): Promise<void> {
      counter += 1;
      const runId = `r${Date.now().toString(36)}-${counter}`;
      const entry: Entry = { runId, addonId: command.addonId, addonName: command.addonName, title: command.title, phase: "running", visible: false, cancelled: false, timer: null };
      entries.set(runId, entry);
      entry.timer = setTimer(() => {
        entry.timer = null;
        if (!entries.has(runId)) return;
        entry.visible = true;
        emit();
      }, PROGRESS_DELAY_MS);
      return deps
        .run(command.addonId, command.id, runId)
        .then(
          () => undefined,
          (error: unknown) => {
            // Nach „Abbrechen“ ist die Abbruchmeldung des Add-ons keine Störung.
            if (!entry.cancelled) deps.onError(addonErrorText(command.addonName, error instanceof Error ? error.message : String(error)));
          },
        )
        .finally(() => finish(entry));
    },
    /** „Abbrechen“: `$/cancelRequest`; nach 5 s ohne Antwort folgt „antwortet nicht“. */
    cancel(runId: string): void {
      const entry = entries.get(runId);
      if (!entry) return;
      entry.cancelled = true;
      entry.phase = "cancelling";
      entry.visible = true;
      void deps.cancel(runId).catch(() => undefined);
      armUnresponsive(entry, UNRESPONSIVE_DELAY_MS);
      emit();
    },
    /** „Warten“: weiter warten, später erneut fragen. */
    wait(runId: string): void {
      const entry = entries.get(runId);
      if (!entry) return;
      entry.phase = "cancelling";
      armUnresponsive(entry, UNRESPONSIVE_RETRY_MS);
      emit();
    },
    /** „Add-on beenden“ (ausgeschaltet wird es nicht; „Neu starten“ in der Verwaltung startet es wieder). */
    stopAddon(runId: string): void {
      const entry = entries.get(runId);
      if (!entry) return;
      entry.cancelled = true;
      const addonId = entry.addonId;
      void deps.stop(addonId).catch(() => undefined).finally(() => finish(entry));
    },
    runs: visible,
    /** Zeitgeber aufräumen (Abbau der Oberfläche) */
    dispose(): void {
      for (const entry of entries.values()) clear(entry);
      entries.clear();
    },
  };
}
