// Rückgängig-Verlauf leeren, ohne den Editor neu aufzubauen (das kostete bei langen Dokumenten fast 1 s).
import type { EditorState, Transaction } from "@tiptap/pm/state";

/**
 * Transaktion, die den Verlauf leert – nach dem Öffnen eines Dokuments, sonst leert Strg+Z es wieder oder holt
 * das vorige zurück. Nutzt das Meta-Format von `prosemirror-history` (`historyState`); ohne Verlauf: `null`.
 */
export function historyReset(state: EditorState): Transaction | null {
  const plugin = state.plugins.find((candidate) => (candidate as unknown as { key: string }).key.startsWith("history$"));
  const init = plugin?.spec.state?.init;
  if (!plugin || !init) return null;
  const empty = init.call(plugin, {}, state);
  return state.tr.setMeta(plugin, { historyState: empty });
}
