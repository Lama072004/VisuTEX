/**
 * Logik des Add-on-Installationsdialogs ohne JSX/DOM – in Node testbar
 * (`tests/addon-install.test.mjs`). Add-ons mit Programmcode brauchen ein ausdrückliches
 * Pflicht-Häkchen; ohne dieses ist „Installieren“ nie aktiv. Nach der Installation sind
 * Code-Add-ons aus – die Frage „Jetzt aktivieren?“ steht auf „Später“.
 */
import type { AddonPreview } from "../api";

/** Bringt das Add-on Programmcode mit? */
export function hasCode(preview: AddonPreview | null): boolean {
  return !!preview?.code;
}

/** Muss der Nutzer „Ich verstehe das und vertraue dem Autor“ ankreuzen? */
export function needsAcknowledgement(preview: AddonPreview | null): boolean {
  return hasCode(preview);
}

/** Ist der Installieren-Knopf aktiv? */
export function canInstall(preview: AddonPreview | null, acknowledged: boolean, busy: boolean): boolean {
  if (!preview || busy) return false;
  return !needsAcknowledgement(preview) || acknowledged;
}

/** Folgt nach der Installation die Frage „Jetzt aktivieren?“ (nur bei Code, nicht bei reinem Neuladen) */
export function asksToActivate(preview: AddonPreview | null): boolean {
  return !!preview?.code && preview.code.thisPlatform && !preview.inPlace;
}

/** Zeichenfolge aus einem Add-on für die Anzeige kürzen (Namen/Texte kommen vom Add-on, nie als HTML). */
export function clip(text: string, max: number): string {
  const clean = text.replace(/\s+/g, " ").trim();
  return clean.length > max ? `${clean.slice(0, max - 1)}…` : clean;
}
