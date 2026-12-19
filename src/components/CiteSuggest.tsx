/**
 * Vorschläge beim Tippen von `\cite{`, `[@` (Literatur aus der .bib) und `\ref{` (Labels des
 * Dokuments). Enter fügt ein, Tab nimmt einen Schlüssel und lässt weitertippen, Esc bricht ab.
 */
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Editor } from "@tiptap/core";
import { api } from "../api";
import type { BibHit, LabelInfo } from "../api";
import { continueWith, detectTrigger } from "../editor/citeTrigger";
import type { Trigger } from "../editor/citeTrigger";
import { useT } from "../i18n";

type Active = Trigger & { from: number; to: number; left: number; top: number; caretTop: number };
type Item = { key: string; main: string; detail: string };

function readTrigger(editor: Editor): Active | null {
  const { selection } = editor.state;
  const { $from } = selection;
  if (!selection.empty || !$from.parent.isTextblock || $from.parent.type.spec.code || editor.isActive("code")) return null;
  const start = Math.max(0, $from.parentOffset - 160);
  const before = $from.parent.textBetween(start, $from.parentOffset, undefined, "￼");
  const trigger = detectTrigger(before);
  if (!trigger) return null;
  const coords = editor.view.coordsAtPos(selection.from);
  return { ...trigger, from: selection.from - trigger.length, to: selection.from, left: coords.left, top: coords.bottom, caretTop: coords.top };
}

export function CiteSuggest({
  editor,
  projectRoot,
  bibFile,
  labels,
  onOpenDialog,
}: {
  editor: Editor | null;
  projectRoot: string | null;
  bibFile: string;
  labels: LabelInfo[];
  onOpenDialog: () => void;
}) {
  const t = useT();
  const [active, setActive] = useState<Active | null>(null);
  const [hits, setHits] = useState<BibHit[]>([]);
  const [selected, setSelected] = useState(0);
  const dismissed = useRef<number | null>(null);

  useEffect(() => {
    if (!editor) return;
    const update = () => {
      const next = readTrigger(editor);
      if (next?.from !== dismissed.current) dismissed.current = null;
      setActive(next && next.from !== dismissed.current ? next : null);
    };
    const hide = () => setActive(null);
    editor.on("update", update);
    editor.on("selectionUpdate", update);
    editor.on("blur", hide);
    return () => {
      editor.off("update", update);
      editor.off("selectionUpdate", update);
      editor.off("blur", hide);
    };
  }, [editor]);

  const query = active?.query ?? "";
  const citing = active?.kind === "cite";
  useEffect(() => {
    setSelected(0);
    if (!citing || !projectRoot || !bibFile) return setHits([]);
    let cancelled = false;
    void api
      .bibSearch(projectRoot, bibFile, query)
      .then((result) => !cancelled && setHits(result))
      .catch(() => !cancelled && setHits([]));
    return () => {
      cancelled = true;
    };
  }, [citing, query, projectRoot, bibFile]);

  const items: Item[] = !active
    ? []
    : active.kind === "cite"
      ? hits.map((hit) => ({ key: hit.key, main: `${hit.author.split(";")[0] || hit.key}${hit.year ? ` (${hit.year})` : ""}`, detail: hit.title }))
      : labels
          .filter((label) => `${label.label} ${label.title}`.toLowerCase().includes(query.trim().toLowerCase()))
          .slice(0, 8)
          .map((label) => ({ key: label.label, main: label.label, detail: label.title }));

  const insert = (keys: string[]) => {
    if (!editor || !active || keys.length === 0) return;
    const node =
      active.kind === "cite"
        ? { type: "citation", attrs: { keys: keys.join(","), command: ["cite", "citep", "citet"].includes(active.command) ? active.command : "cite" } }
        : { type: "crossReference", attrs: { label: keys[0], kind: active.command } };
    setActive(null);
    editor.chain().focus().insertContentAt({ from: active.from, to: active.to }, node).run();
  };

  // Tasten vor dem Editor abfangen, solange die Liste offen ist
  const state = useRef({ active, items, selected, insert });
  state.current = { active, items, selected, insert };
  useEffect(() => {
    if (!editor) return;
    const onKey = (event: KeyboardEvent) => {
      const current = state.current;
      if (!current.active || event.ctrlKey || event.metaKey || event.altKey) return;
      if (!(event.target instanceof Node) || !editor.view.dom.contains(event.target)) return;
      const chosen = current.items[current.selected];
      const handled = () => {
        event.preventDefault();
        event.stopPropagation();
      };
      if (event.key === "Escape") {
        handled();
        dismissed.current = current.active.from;
        setActive(null);
      } else if (event.key === "ArrowDown" && current.items.length) {
        handled();
        setSelected((value) => (value + 1) % current.items.length);
      } else if (event.key === "ArrowUp" && current.items.length) {
        handled();
        setSelected((value) => (value - 1 + current.items.length) % current.items.length);
      } else if (event.key === "Enter" && chosen) {
        handled();
        current.insert([...current.active.keys, chosen.key]);
      } else if (event.key === "Tab" && chosen && current.active.kind === "cite") {
        handled();
        const text = continueWith(current.active, chosen.key);
        editor.chain().focus().insertContentAt({ from: current.active.from, to: current.active.to }, { type: "text", text }).run();
      } else if (event.key === (current.active.bracket ? "]" : "}")) {
        // schließende Klammer: was dasteht, übernehmen
        const exact = current.items.find((item) => item.key === current.active!.query.trim());
        const keys = [...current.active.keys, ...(exact ? [exact.key] : [])];
        if (keys.length && (exact || !current.active.query.trim())) {
          handled();
          current.insert(keys);
        }
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [editor]);

  if (!active) return null;
  // ans Fenster hängen: in einem transformierten Vorfahren wäre `position: fixed` falsch verankert
  return createPortal(
    <div
      className="cite-suggest"
      // unten kein Platz: über der Schreibmarke zeigen
      style={{
        left: Math.min(active.left, window.innerWidth - 380),
        ...(active.top + 380 > window.innerHeight && active.caretTop > window.innerHeight / 2 ? { bottom: window.innerHeight - active.caretTop + 4 } : { top: active.top + 4 }),
      }}
      onMouseDown={(event) => event.preventDefault()}
    >
      {items.length > 0 ? (
        <ul role="listbox" aria-label={active.kind === "cite" ? t("Literatur") : t("Querverweise")}>
          {items.map((item, index) => (
            <li
              key={item.key}
              role="option"
              aria-selected={index === selected}
              className={index === selected ? "selected" : undefined}
              onMouseEnter={() => setSelected(index)}
              onClick={() => insert([...active.keys, item.key])}
            >
              <strong>{item.main}</strong>
              <span>{item.detail}</span>
              {active.kind === "cite" && <small>{item.key}</small>}
            </li>
          ))}
        </ul>
      ) : active.kind === "cite" ? (
        <p>
          {bibFile ? t("Keine passende Quelle.") : t("Noch keine Literaturdatei.")}{" "}
          <button type="button" onClick={onOpenDialog}>
            {t("Literatur hinzufügen …")}
          </button>
        </p>
      ) : (
        <p>{t("Kein passendes Label.")}</p>
      )}
      <footer>{active.kind === "cite" ? t("Enter einfügen · Tab weiterer Eintrag · Esc abbrechen") : t("Enter einfügen · Esc abbrechen")}</footer>
    </div>,
    document.body,
  );
}
