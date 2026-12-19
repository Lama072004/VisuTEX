/**
 * Befehlspalette (Strg+Umschalt+P): Suche und Reihenfolge über das vorhandene Befehlsverzeichnis
 * (`SHORTCUT_COMMANDS`). Ohne JSX/DOM – in Node testbar (`tests/palette.test.mjs`).
 */
import type { ShortcutCommand } from "./shortcuts.ts";

/** Die Palette selbst taucht nicht in ihrer Liste auf. */
export const PALETTE_COMMAND_ID = "view.palette";
export const PALETTE_RECENT_LIMIT = 8;

/** Zuletzt benutzte Befehle: neuester zuerst, ohne Doppelte, begrenzt. */
export function pushRecent(recent: string[], id: string): string[] {
  return [id, ...recent.filter((entry) => entry !== id)].slice(0, PALETTE_RECENT_LIMIT);
}

function fold(text: string): string {
  return text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "");
}

/**
 * Treffer für `query` (alle Suchwörter müssen in Beschriftung oder Kategorie vorkommen). Ohne Suchtext:
 * zuletzt benutzte zuerst, dann in Verzeichnisreihenfolge. Mit Suchtext: Wortanfang vor Teiltreffer,
 * dann zuletzt benutzte zuerst.
 */
export function filterPalette(
  commands: ShortcutCommand[],
  query: string,
  recent: string[],
  label: (command: ShortcutCommand) => string,
  category: (command: ShortcutCommand) => string,
): ShortcutCommand[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  const rank = (id: string) => {
    const index = recent.indexOf(id);
    return index < 0 ? recent.length + 1 : index;
  };
  const scored: Array<{ command: ShortcutCommand; score: number; order: number }> = [];
  commands.forEach((command, order) => {
    if (command.id === PALETTE_COMMAND_ID) return;
    const name = fold(label(command));
    const haystack = `${name} ${fold(category(command))}`;
    if (!words.every((word) => haystack.includes(word))) return;
    const startsWord = words.length > 0 && words.every((word) => name.split(/[\s/(]+/).some((part) => part.startsWith(word)));
    scored.push({ command, score: (startsWord ? 0 : 1000) + rank(command.id), order });
  });
  scored.sort((a, b) => a.score - b.score || a.order - b.order);
  return scored.map((entry) => entry.command);
}
