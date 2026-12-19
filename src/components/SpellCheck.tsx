/**
 * Rechtschreibprüfung im visuellen Editor: prüft geänderte Absätze (in Rust, mit den
 * Wörterbüchern des Systems), unterstreicht Unbekanntes und bietet beim Rechtsklick Vorschläge.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Editor } from "@tiptap/core";
import { api } from "../api";
import type { SpellMiss } from "../api";
import { spellBlocks, spellingKey } from "../editor/spellingExtension";
import type { SpellRange } from "../editor/spellingExtension";
import { useT } from "../i18n";

type Menu = { left: number; top: number; from: number; to: number; word: string; suggestions: string[] | null };

export function SpellCheck({
  editor,
  language,
  projectRoot,
  enabled,
  revision,
  onAvailability,
}: {
  editor: Editor | null;
  language: string;
  projectRoot: string | null;
  enabled: boolean;
  /** erhöhen, wenn sich die Wörterbücher geändert haben */
  revision: number;
  onAvailability: (available: boolean) => void;
}) {
  const t = useT();
  const cache = useRef(new Map<string, SpellMiss[]>());
  const ignored = useRef(new Set<string>());
  const [menu, setMenu] = useState<Menu | null>(null);
  const [words, setWords] = useState(0);

  // andere Sprache oder neue Wörter: alles neu prüfen
  useEffect(() => cache.current.clear(), [language, projectRoot, revision, words]);

  const run = useCallback(async () => {
    if (!editor || editor.isDestroyed) return;
    const show = (ranges: SpellRange[]) => editor.view.dispatch(editor.state.tr.setMeta(spellingKey, ranges).setMeta("addToHistory", false));
    if (!enabled) return show([]);
    const missing = [...new Set(spellBlocks(editor.state.doc).map((block) => block.text))].filter((text) => !cache.current.has(text));
    if (missing.length || cache.current.size === 0) {
      const result = await api.spellCheck(missing, language, projectRoot);
      onAvailability(result.available);
      if (!result.available) return show([]);
      missing.forEach((text, index) => cache.current.set(text, result.blocks[index] ?? []));
    }
    if (editor.isDestroyed) return;
    // Positionen erst jetzt bestimmen: während der Prüfung kann weitergeschrieben worden sein
    const head = editor.state.selection.empty ? editor.state.selection.head : -1;
    const ranges: SpellRange[] = [];
    for (const block of spellBlocks(editor.state.doc)) {
      for (const miss of cache.current.get(block.text) ?? []) {
        const from = block.pos + 1 + miss.from;
        const to = block.pos + 1 + miss.to;
        // das gerade getippte Wort noch nicht anmahnen
        if (to !== head && !ignored.current.has(miss.word)) ranges.push({ from, to, word: miss.word });
      }
    }
    show(ranges);
  }, [editor, enabled, language, projectRoot, onAvailability]);

  useEffect(() => {
    if (!editor) return;
    let timer = 0;
    const later = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void run().catch(() => undefined), 500);
    };
    later();
    editor.on("update", later);
    return () => {
      window.clearTimeout(timer);
      editor.off("update", later);
    };
  }, [editor, run, revision, words]);

  useEffect(() => {
    if (!editor || !enabled) return;
    const dom = editor.view.dom;
    const open = (event: MouseEvent) => {
      if (!(event.target instanceof Element) || !event.target.closest(".spell-miss")) return;
      const at = editor.view.posAtCoords({ left: event.clientX, top: event.clientY });
      const found = at && spellingKey.getState(editor.state)?.find(at.pos, at.pos)[0];
      if (!found) return;
      event.preventDefault();
      const word = String((found.spec as { word: string }).word);
      setMenu({ left: event.clientX, top: event.clientY, from: found.from, to: found.to, word, suggestions: null });
      void api
        .spellSuggest(word, language)
        .then((suggestions) => setMenu((current) => (current && current.word === word ? { ...current, suggestions } : current)))
        .catch(() => setMenu((current) => (current ? { ...current, suggestions: [] } : current)));
    };
    const close = () => setMenu(null);
    dom.addEventListener("contextmenu", open);
    window.addEventListener("pointerdown", close);
    window.addEventListener("keydown", close);
    return () => {
      dom.removeEventListener("contextmenu", open);
      window.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", close);
    };
  }, [editor, enabled, language]);

  if (!menu || !editor) return null;
  const replace = (text: string) => {
    setMenu(null);
    if (editor.state.doc.textBetween(menu.from, menu.to) !== menu.word) return;
    editor.chain().focus().command(({ tr }) => {
      tr.insertText(text, menu.from, menu.to);
      return true;
    }).run();
  };
  const addWord = (project: boolean) => {
    setMenu(null);
    void api.spellAddWord(menu.word, project ? projectRoot : null).then(() => setWords((value) => value + 1));
  };
  return createPortal(
    <div
      className="spell-menu"
      role="menu"
      style={{ left: Math.min(menu.left, window.innerWidth - 260), top: Math.min(menu.top, window.innerHeight - 320) }}
      onPointerDown={(event) => event.stopPropagation()}
    >
      {menu.suggestions === null && <p>{t("Suche Vorschläge …")}</p>}
      {menu.suggestions?.length === 0 && <p>{t("Keine Vorschläge")}</p>}
      {menu.suggestions?.map((suggestion) => (
        <button key={suggestion} type="button" role="menuitem" className="suggestion" onClick={() => replace(suggestion)}>
          {suggestion}
        </button>
      ))}
      <hr />
      <button
        type="button"
        role="menuitem"
        onClick={() => {
          ignored.current.add(menu.word);
          setMenu(null);
          void run();
        }}
      >
        {t("Ignorieren")}
      </button>
      <button type="button" role="menuitem" onClick={() => addWord(false)}>
        {t("Zum Wörterbuch hinzufügen")}
      </button>
      {projectRoot && (
        <button type="button" role="menuitem" onClick={() => addWord(true)}>
          {t("Zum Projektwörterbuch hinzufügen")}
        </button>
      )}
    </div>,
    document.body,
  );
}
