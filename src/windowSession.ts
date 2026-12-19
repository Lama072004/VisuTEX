/**
 * Fenster-Sitzung (F41): jedes Fenster hat eine eigene Sitzung – die Wiederherstellungsdaten
 * (`localStorage`) liegen je Sitzung, damit zwei Fenster sich nicht gegenseitig überschreiben
 * oder beim Schließen die Sicherung des anderen löschen. Ohne DOM testbar (Speicher übergeben).
 */

/** Schlüssel-Präfix der Dokument-Wiederherstellung (früher ein einziger Schlüssel). */
export const RECOVERY_PREFIX = "visutex-recovery";
/** Schlüssel-Präfix der Folien-Wiederherstellung. */
export const SLIDES_RECOVERY_PREFIX = "visutex-slides-recovery";
/** Kennung des ersten Fensters (Einrichtung, Update-Suche, Systemprüfung, Wiederherstellung). */
export const MAIN_WINDOW = "main";

const SESSION_KEY = "visutex-window-session";
/** Lebenszeichen je Sitzung (Zeitstempel) – auch für Fenster anderer Prozesse sichtbar. */
export const HEARTBEAT_PREFIX = "visutex-alive";
/** Abstand der Lebenszeichen und Alter, ab dem eine Sitzung als beendet gilt. */
export const HEARTBEAT_INTERVAL_MS = 20_000;
export const HEARTBEAT_MAX_AGE_MS = 60_000;

/** Minimaler Schlüssel-Wert-Speicher (`localStorage`/`sessionStorage` oder Attrappe). */
export type KeyValueStore = {
  readonly length: number;
  key(index: number): string | null;
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
};

function randomId(): string {
  const bytes = new Uint8Array(8);
  globalThis.crypto.getRandomValues(bytes);
  return Array.from(bytes, (byte) => byte.toString(36).padStart(2, "0")).join("").slice(0, 14);
}

/** Sitzung dieses Fensters – bleibt beim Neuladen der Oberfläche erhalten (`sessionStorage`). */
export function sessionId(session: KeyValueStore | null, create: () => string = randomId): string {
  try {
    const known = session?.getItem(SESSION_KEY);
    if (known && /^[a-z0-9]{4,32}$/.test(known)) return known;
  } catch {
    // kein Zugriff – dann eben eine neue Sitzung
  }
  const id = create().toLowerCase().replace(/[^a-z0-9]/g, "").slice(0, 32) || "sitzung";
  try {
    session?.setItem(SESSION_KEY, id);
  } catch {
    // ohne sessionStorage: neue Sitzung je Neuladen (alte Sicherung wird dann als verwaist angeboten)
  }
  return id;
}

export function recoveryKey(session: string, prefix: string = RECOVERY_PREFIX): string {
  return `${prefix}:${session}`;
}

/** Sitzung zu einem Schlüssel (`null` = alter Schlüssel ohne Sitzung oder fremder Schlüssel). */
export function sessionOfKey(key: string, prefix: string = RECOVERY_PREFIX): string | null {
  return key.startsWith(`${prefix}:`) ? key.slice(prefix.length + 1) : null;
}

/** Lebenszeichen dieser Sitzung schreiben. */
export function writeHeartbeat(storage: KeyValueStore, session: string, now: number = Date.now()): void {
  try {
    storage.setItem(recoveryKey(session, HEARTBEAT_PREFIX), String(now));
  } catch {
    // Speicher voll – dann gilt die Sitzung nach Ablauf als beendet (Sicherung bleibt erhalten)
  }
}

export function removeHeartbeat(storage: KeyValueStore, session: string): void {
  storage.removeItem(recoveryKey(session, HEARTBEAT_PREFIX));
}

/** Hat die Sitzung vor kurzem ein Lebenszeichen gegeben (auch aus einem anderen Prozess)? */
export function heartbeatFresh(storage: KeyValueStore, session: string, now: number = Date.now()): boolean {
  const stamp = Number(storage.getItem(recoveryKey(session, HEARTBEAT_PREFIX)));
  return Number.isFinite(stamp) && stamp > 0 && now - stamp < HEARTBEAT_MAX_AGE_MS && stamp <= now + HEARTBEAT_MAX_AGE_MS;
}

/** Alte Lebenszeichen (älter als ein Tag) aufräumen. */
export function pruneHeartbeats(storage: KeyValueStore, now: number = Date.now()): void {
  const stale: string[] = [];
  for (let index = 0; index < storage.length; index++) {
    const key = storage.key(index);
    if (!key?.startsWith(`${HEARTBEAT_PREFIX}:`)) continue;
    const stamp = Number(storage.getItem(key));
    if (!Number.isFinite(stamp) || now - stamp > 86_400_000) stale.push(key);
  }
  for (const key of stale) storage.removeItem(key);
}

/** Sicherungen mit dem Präfix, aufgeteilt in verwaiste und solche fremder, noch lebender Sitzungen. */
function scanRecoveries(storage: KeyValueStore, alive: Iterable<string>, own: string, prefix: string, now: number) {
  const living = new Set(alive);
  living.add(own);
  const orphans: string[] = [];
  const waiting: string[] = [];
  for (let index = 0; index < storage.length; index++) {
    const key = storage.key(index);
    if (!key) continue;
    if (key === prefix) {
      orphans.push(key);
      continue;
    }
    const session = sessionOfKey(key, prefix);
    if (session === null || living.has(session)) continue;
    // Sitzung eines anderen Prozesses (z. B. ohne Single-Instance) mit frischem Lebenszeichen: lebt
    if (heartbeatFresh(storage, session, now)) waiting.push(key);
    else orphans.push(key);
  }
  return { orphans, waiting };
}

/**
 * Sicherungen, deren Sitzung (noch) lebt, aber nicht zu diesem Prozess gehört – erst nach Ablauf
 * des Lebenszeichens anbieten.
 */
export function waitingRecoveries(storage: KeyValueStore, alive: Iterable<string>, own: string, prefix: string = RECOVERY_PREFIX, now: number = Date.now()): string[] {
  return scanRecoveries(storage, alive, own, prefix, now).waiting;
}

/**
 * Verwaiste Sicherungen: Schlüssel mit dem Präfix, deren Sitzung weder die eigene noch eine
 * lebende ist (offenes Fenster dieses Prozesses oder frisches Lebenszeichen). Der alte Schlüssel
 * ohne Sitzung zählt immer als verwaist (einmalige Übernahme). Neueste zuerst (`savedAt`),
 * unlesbare zuletzt.
 */
export function listRecoveries(storage: KeyValueStore, alive: Iterable<string>, own: string, prefix: string = RECOVERY_PREFIX, now: number = Date.now()): string[] {
  const keys = scanRecoveries(storage, alive, own, prefix, now).orphans;
  const savedAt = (key: string) => {
    try {
      const value = JSON.parse(storage.getItem(key) ?? "null") as { savedAt?: unknown } | null;
      return typeof value?.savedAt === "number" ? value.savedAt : -1;
    } catch {
      return -1;
    }
  };
  return keys.sort((a, b) => savedAt(b) - savedAt(a) || a.localeCompare(b));
}

/**
 * Sicherung `from` in die eigene Sitzung übernehmen (umbenennen, ohne Zwischenstand ohne Kopie):
 * erst schreiben, dann den alten Schlüssel löschen. Liefert den Inhalt oder `null`.
 */
export function adoptRecovery(storage: KeyValueStore, from: string, to: string): string | null {
  const value = storage.getItem(from);
  if (value === null) return null;
  if (from === to) return value;
  try {
    storage.setItem(to, value);
  } catch {
    return value; // Speicher voll: alte Sicherung bleibt stehen
  }
  storage.removeItem(from);
  return value;
}

/** Eigene Sicherung löschen – nie die eines anderen Fensters. */
export function removeOwnRecovery(storage: KeyValueStore, own: string, prefix: string = RECOVERY_PREFIX): void {
  storage.removeItem(recoveryKey(own, prefix));
}

/** Pfadvergleich wie in Rust (`fenster::same_file`): Trenner vereinheitlicht, unter Windows ohne Groß-/Kleinschreibung. */
export function samePath(a: string | null | undefined, b: string | null | undefined, windows: boolean): boolean {
  if (!a?.trim() || !b?.trim()) return false;
  const key = (text: string) => {
    const unified = text.trim().replace(/\\/g, "/").replace(/\/+$/, "");
    return windows ? unified.toLowerCase() : unified;
  };
  return key(a) === key(b);
}

export function isMainWindow(label: string): boolean {
  return label === MAIN_WINDOW;
}
