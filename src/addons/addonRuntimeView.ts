/**
 * Anzeige des Laufzustands eines Code-Add-ons in der Verwaltung (Plan R1 A.5.3, AD-11): Chip,
 * offene Anfragen/„antwortet nicht“, Einstellungswerte aus dem Formular. Ohne React – in Node
 * testbar (`tests/addon-runtime-view.test.mjs`). Texte sind deutsche Übersetzungsschlüssel.
 */
import type { AddonRuntimeStatus, AddonSettingSpec } from "../api";
import { initialValues } from "./addonUi.ts";
import type { FieldValue } from "./addonUi.ts";

export type ChipKind = "off" | "starting" | "running" | "stopping" | "failed";

/** Zustands-Chip: aus (gestoppt) · startet · läuft · beendet sich · Fehler (mit Grund aus `reason`). */
export function stateChip(status: Pick<AddonRuntimeStatus, "state" | "reasonKind"> | undefined): { kind: ChipKind; label: string } {
  if (!status) return { kind: "off", label: "gestoppt" };
  switch (status.state) {
    case "starting":
      return { kind: "starting", label: "startet …" };
    case "running":
      return { kind: "running", label: "läuft" };
    case "stopping":
      return { kind: "stopping", label: "beendet sich …" };
    case "failed":
      return { kind: "failed", label: "Fehler" };
    default:
      // Absturz ist ein Fehler, ein gewolltes Ende (aus, beendet, Update …) nur „gestoppt“
      return status.reasonKind === "crashed" || status.reasonKind === "spawnFailed"
        ? { kind: "failed", label: "Fehler" }
        : { kind: "off", label: "gestoppt" };
  }
}

/** Ab dieser Wartezeit der ältesten Anfrage gilt das Add-on als „antwortet nicht“ (Hängeregel: 10 s). */
export const UNRESPONSIVE_AFTER_MS = 5000;

/** Zeile „offene Anfragen“ bzw. „antwortet nicht“; `null`, wenn nichts offen ist. */
export function requestsNote(status: Pick<AddonRuntimeStatus, "state" | "pendingRequests" | "oldestRequestMs" | "openIncoming">):
  | { kind: "pending" | "unresponsive"; pending: number; seconds: number }
  | null {
  if (status.state !== "running" || status.pendingRequests <= 0) return null;
  const ms = status.oldestRequestMs ?? 0;
  return {
    kind: ms >= UNRESPONSIVE_AFTER_MS ? "unresponsive" : "pending",
    pending: status.pendingRequests,
    seconds: Math.floor(ms / 1000),
  };
}

/** Sekunden bis zum geplanten automatischen Neustart (`null`: keiner geplant). */
export function restartInSeconds(status: Pick<AddonRuntimeStatus, "restartAt">, now: number): number | null {
  return status.restartAt === undefined ? null : Math.max(0, Math.ceil((status.restartAt - now) / 1000));
}

/** Seit wann/Dauer als kurzer Text („3 min“, „2 h“). */
export function sinceText(since: number, now: number): string {
  const seconds = Math.max(0, Math.floor((now - since) / 1000));
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)} h`;
  return `${Math.floor(seconds / 86400)} d`;
}

/** Formularwerte aus Schema und gespeicherten Werten (fehlende/unpassende → Vorgabe des Feldes). */
export function settingsDraft(schema: AddonSettingSpec[], values: Record<string, unknown>): Record<string, FieldValue> {
  const draft = initialValues(schema);
  for (const field of schema) {
    const value = values[field.key];
    if (field.type === "boolean" && typeof value === "boolean") draft[field.key] = value;
    else if (field.type === "number" && typeof value === "number" && Number.isFinite(value)) draft[field.key] = value;
    else if (field.type === "choice" && typeof value === "string" && (field.choices ?? []).includes(value)) draft[field.key] = value;
    else if ((field.type === "string" || field.type === "secret") && typeof value === "string") draft[field.key] = value;
  }
  return draft;
}

/** Nur geänderte Felder werden an Rust gesendet (so bleibt `settingsChanged` auf Änderungen beschränkt). */
export function changedSettings(schema: AddonSettingSpec[], before: Record<string, FieldValue>, after: Record<string, FieldValue>): Record<string, FieldValue> {
  const changed: Record<string, FieldValue> = {};
  for (const field of schema) {
    if (!Object.is(before[field.key], after[field.key])) changed[field.key] = after[field.key];
  }
  return changed;
}
