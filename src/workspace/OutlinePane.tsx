// Gliederung (Navigation) links: Klick springt, Ziehen oder Alt+Pfeil verschiebt den Abschnitt
// samt Inhalt; rechts die Wörter je Abschnitt. Aus App.tsx ausgelagert.
import { useState } from "react";
import type { Editor } from "@tiptap/core";
import type { Analysis } from "../api";
import { moveSection, sections } from "../editor/sections";

export type OutlinePaneProps = {
  analysis: Analysis | null;
  editor: Editor | null;
  mode: "visual" | "code";
  t: (text: string) => string;
};

export function OutlinePane({ analysis, editor, mode, t }: OutlinePaneProps) {
  const [dragged, setDragged] = useState<number | null>(null);
  const movable = Boolean(editor) && mode === "visual";
  const bySection = new Map(editor ? sections(editor.state.doc).map((item) => [item.block, item]) : []);

  const jump = (block: number) => {
    if (!editor || mode !== "visual") return;
    let pos = 0;
    for (let child = 0; child < block; child += 1) pos += editor.state.doc.child(child).nodeSize;
    const dom = editor.view.nodeDOM(pos);
    if (dom instanceof HTMLElement) dom.scrollIntoView({ block: "start", behavior: "smooth" });
    editor.commands.setTextSelection(pos + 1);
  };

  const move = (from: number, before: number) => {
    if (!editor) return;
    const tr = moveSection(editor.state.tr, from, before);
    if (tr) editor.view.dispatch(tr);
  };

  /** Alt+Pfeil: vor den vorigen bzw. hinter den nächsten Abschnitt derselben Ebene. */
  const step = (block: number, down: boolean) => {
    if (!editor) return;
    const all = sections(editor.state.doc);
    const own = all.find((item) => item.block === block);
    if (!own) return;
    const sibling = down
      ? all.find((item) => item.block === own.end && item.level === own.level)
      : all.find((item) => item.level === own.level && item.end === block);
    if (sibling) move(block, down ? sibling.end : sibling.block);
  };

  const entries = analysis?.outline ?? [];
  return (
    <aside className="outline-pane" aria-label={t("Navigation")}>
      <div className="pane-title">{t("Navigation")}</div>
      <ul>
        {entries.map((entry, index) => (
          <li
            key={index}
            className={`level-${entry.level}${dragged !== null && dragged !== entry.blockIndex ? " drop-target" : ""}`}
            draggable={movable}
            onDragStart={() => setDragged(entry.blockIndex)}
            onDragEnd={() => setDragged(null)}
            onDragOver={(event) => dragged !== null && event.preventDefault()}
            onDrop={(event) => {
              event.preventDefault();
              if (dragged !== null) move(dragged, entry.blockIndex);
              setDragged(null);
            }}
          >
            <button
              type="button"
              title={movable ? t("Ziehen oder Alt+Pfeiltasten verschiebt den Abschnitt") : undefined}
              onClick={() => jump(entry.blockIndex)}
              onKeyDown={(event) => {
                if (!event.altKey || !movable || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
                event.preventDefault();
                step(entry.blockIndex, event.key === "ArrowDown");
              }}
            >
              <span className="outline-title">{entry.title || t("(ohne Titel)")}</span>
              {bySection.has(entry.blockIndex) && <small>{bySection.get(entry.blockIndex)!.words}</small>}
            </button>
          </li>
        ))}
        {entries.length === 0 && <li className="muted">{t("Keine Überschriften.")}</li>}
      </ul>
    </aside>
  );
}
