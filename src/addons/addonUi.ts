/**
 * Reine Hilfen für die Oberflächen-Methoden der Code-Add-ons (Plan R1, A.4.7; Aufgabe AD-10): Dialog-
 * Anfragen (`uiDialog` von Rust), Felder von `ui.input`, Statuszeilen-Einträge je Fenster und das
 * Format von `compile.messages`. Ohne React/Tauri, in Node testbar (`tests/addon-ui.test.mjs`).
 *
 * Regeln (Rust prüft zuerst, hier nur Darstellung): alles ist **Text** (kein HTML, kein Markdown),
 * Name und Symbol des Add-ons stehen immer im Dialog, höchstens drei Knöpfe.
 */
import type { AddonSettingSpec, AddonUiItem, TexMessage } from "../api";
import { explain } from "../latex/texErrors.ts";

export type AddonBadge = { id: string; name: string; icon: string | null };

export type AddonDialogRequest =
  | { kind: "message"; addon: AddonBadge; title: string; text: string; buttons: string[]; copyable: boolean }
  | { kind: "input"; addon: AddonBadge; title: string; text: string | null; fields: AddonSettingSpec[] }
  | { kind: "confirm"; addon: AddonBadge; title: string; text: string; confirm: string | null; cancel: string | null };

export type FieldValue = string | number | boolean;

/** Umschlag-Parameter von Rust lesen; Unbekanntes → `null` (wird als Fehler beantwortet). */
export function parseDialog(params: Record<string, unknown>): AddonDialogRequest | null {
  const addonRaw = (params.addon ?? {}) as Record<string, unknown>;
  const addon: AddonBadge = {
    id: String(addonRaw.id ?? ""),
    name: String(addonRaw.name ?? "Add-on"),
    icon: typeof addonRaw.icon === "string" && addonRaw.icon.startsWith("data:image/svg+xml;base64,") ? addonRaw.icon : null,
  };
  const title = String(params.title ?? "");
  const text = typeof params.text === "string" ? params.text : "";
  switch (params.kind) {
    case "message":
      return {
        kind: "message",
        addon,
        title,
        text,
        buttons: Array.isArray(params.buttons) ? params.buttons.slice(0, 3).map(String) : [],
        copyable: params.copyable === true,
      };
    case "input":
      if (!Array.isArray(params.fields)) return null;
      return { kind: "input", addon, title, text: typeof params.text === "string" ? params.text : null, fields: params.fields.slice(0, 20) as AddonSettingSpec[] };
    case "confirm":
      return {
        kind: "confirm",
        addon,
        title,
        text,
        confirm: typeof params.confirm === "string" ? params.confirm : null,
        cancel: typeof params.cancel === "string" ? params.cancel : null,
      };
    default:
      return null;
  }
}

/** Startwerte der Eingabefelder (Vorgaben aus den Feldern). */
export function initialValues(fields: AddonSettingSpec[]): Record<string, FieldValue> {
  const values: Record<string, FieldValue> = {};
  for (const field of fields) {
    const value = field.default;
    if (field.type === "boolean") values[field.key] = value === true;
    else if (field.type === "number") values[field.key] = typeof value === "number" ? value : (field.min ?? 0);
    else if (field.type === "choice") values[field.key] = typeof value === "string" ? value : (field.choices?.[0] ?? "");
    else values[field.key] = typeof value === "string" ? value : "";
  }
  return values;
}

/** Prüft die Eingaben vor dem Übernehmen; Meldung (deutscher i18n-Schlüssel + Feld) oder `null`. */
export function fieldError(fields: AddonSettingSpec[], values: Record<string, FieldValue>, t: (text: string) => string): string | null {
  for (const field of fields) {
    const value = values[field.key];
    if (field.type === "number") {
      if (typeof value !== "number" || !Number.isFinite(value)) return `${t("Bitte eine Zahl eingeben:")} ${field.label}`;
      if ((field.min !== undefined && value < field.min) || (field.max !== undefined && value > field.max)) {
        return `${t("Wert außerhalb des erlaubten Bereichs:")} ${field.label}`;
      }
    }
    if ((field.type === "string" || field.type === "secret") && typeof value === "string" && value.length > 4096) {
      return `${t("Eingabe zu lang:")} ${field.label}`;
    }
  }
  return null;
}

/** Einträge, die dieses Fenster zeigt: Statuszeile immer, Fortschritt nur ohne bzw. mit eigenem Fenster. */
export function itemsForWindow(items: AddonUiItem[], label: string): AddonUiItem[] {
  return items.filter((item) => item.kind === "status" || !item.window || item.window === label);
}

/** Hinweiszeile eines Add-ons (Präfix = Name, nie vom Add-on steuerbar). */
export function notifyText(addonName: string, text: string): string {
  return `${addonName}: ${text}`;
}

export type AddonCompileMessage = {
  severity: "error" | "warning";
  kind: string | null;
  message: string;
  hint: string | null;
  file: string | null;
  line: number | null;
  column: number | null;
};

/** Meldungen des letzten Laufs im Format von `compile.messages` (A.4.7; `hint` = K4-Alltagstext). */
export function compileMessages(messages: readonly TexMessage[], t: (text: string) => string): AddonCompileMessage[] {
  return messages.map((message) => {
    const explained = explain(message, t);
    return {
      severity: message.severity,
      kind: message.kind ?? null,
      message: message.message,
      hint: explained.known ? [explained.title, explained.explanation, explained.tip].filter(Boolean).join(" – ") : null,
      file: message.file ?? null,
      line: message.line ?? null,
      column: message.column ?? null,
    };
  });
}
