/**
 * Ereignisse für Code-Add-ons aus diesem Fenster (Plan R1, A.4.6; Aufgabe AD-9). Ohne React und ohne
 * Tauri: gesendet wird über eine eingesteckte Senke (`useAddonHost` → Befehl `addon_emit_event`, Rust
 * setzt das Fenster ein und verteilt nur an Add-ons, die das Ereignis abonniert haben).
 *
 * - `documentChanged` entprellt 500 ms, `selectionChanged` 250 ms (nur das letzte zählt),
 * - `documentOpened` wartet einen Takt, damit die Revision des neuen Inhalts mitgeht,
 * - alle anderen sofort. Inhalte werden nie mitgesendet (E12: das Add-on holt bei Bedarf).
 *
 * `addonEvents` ist die eine Instanz des Fensters: `useDocumentFiles`/`useCompile` melden dorthin,
 * `useAddonHost` steckt Senke und Revision ein. Ohne Senke wird nichts gesendet.
 */

export const DOCUMENT_CHANGED_MS = 500;
export const SELECTION_CHANGED_MS = 250;

export type EventSink = (event: string, params: Record<string, unknown>) => void;

export type Timers = {
  set: (callback: () => void, ms: number) => unknown;
  clear: (handle: unknown) => void;
};

const defaultTimers: Timers = {
  set: (callback, ms) => setTimeout(callback, ms),
  clear: (handle) => clearTimeout(handle as ReturnType<typeof setTimeout>),
};

export type AddonEvents = {
  /** Senke und Revisionsquelle einstecken (`null` = abmelden; laufende Entprellungen entfallen) */
  connect: (sink: EventSink | null, revision?: () => number) => void;
  documentOpened: (path: string | null) => void;
  documentSaved: (path: string, kind: "visutex" | "tex") => void;
  documentChanged: (mode: "visual" | "code") => void;
  selectionChanged: (empty: boolean) => void;
  modeChanged: (mode: "visual" | "code") => void;
  compileStarted: () => void;
  compileFinished: (ok: boolean, messageCount: number, durationMs: number) => void;
  windowFocused: () => void;
};

export function createAddonEvents(timers: Timers = defaultTimers): AddonEvents {
  let sink: EventSink | null = null;
  let revision: () => number = () => 0;
  const waiting = new Map<string, unknown>();

  const send = (event: string, params: Record<string, unknown> = {}) => {
    if (!sink) return;
    try {
      sink(event, params);
    } catch {
      // Ereignisse sind unbestätigt; ein Fehler beim Senden darf das Fenster nie stören
    }
  };

  /** Nach `ms` ohne weiteren Aufruf senden; `build` liest die Werte erst dann (letzter Stand). */
  const later = (event: string, ms: number, build: () => Record<string, unknown>) => {
    if (!sink) return;
    const previous = waiting.get(event);
    if (previous !== undefined) timers.clear(previous);
    waiting.set(
      event,
      timers.set(() => {
        waiting.delete(event);
        send(event, build());
      }, ms),
    );
  };

  let lastMode: "visual" | "code" = "visual";
  let lastEmpty = true;

  return {
    connect: (next, nextRevision) => {
      for (const handle of waiting.values()) timers.clear(handle);
      waiting.clear();
      sink = next;
      revision = nextRevision ?? (() => 0);
    },
    documentOpened: (path) => later("documentOpened", 0, () => ({ path, revision: revision() })),
    documentSaved: (path, kind) => send("documentSaved", { path, kind }),
    documentChanged: (mode) => {
      lastMode = mode;
      later("documentChanged", DOCUMENT_CHANGED_MS, () => ({ revision: revision(), mode: lastMode }));
    },
    selectionChanged: (empty) => {
      lastEmpty = empty;
      later("selectionChanged", SELECTION_CHANGED_MS, () => ({ revision: revision(), empty: lastEmpty }));
    },
    modeChanged: (mode) => send("modeChanged", { mode }),
    compileStarted: () => send("compileStarted"),
    compileFinished: (ok, messageCount, durationMs) =>
      send("compileFinished", { ok, messageCount: Math.max(0, Math.round(messageCount)), durationMs: Math.max(0, Math.round(durationMs)) }),
    windowFocused: () => send("windowFocused"),
  };
}

/** Die Ereignisquelle dieses Fensters. */
export const addonEvents: AddonEvents = createAddonEvents();
