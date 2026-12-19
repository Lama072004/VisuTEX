// Unterstreichungen der Rechtschreibprüfung: die Funde kommen von außen (`SpellCheck.tsx`), hier
// werden sie angezeigt und bei Änderungen mitgeschoben. Das Dokument selbst bleibt unberührt.
import { Extension } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";

export type SpellRange = { from: number; to: number; word: string };

export const spellingKey = new PluginKey<DecorationSet>("vtxSpelling");

/** Prüftext eines Blocks: Code wird zu Leerzeichen, andere Elemente zu `￼` – Positionen bleiben gleich. */
export function blockText(node: PMNode): string {
  let text = "";
  node.forEach((child) => {
    if (!child.isText) text += "￼".repeat(child.nodeSize);
    else if (child.marks.some((mark) => mark.type.name === "code")) text += " ".repeat(child.nodeSize);
    else text += child.text ?? "";
  });
  return text;
}

/** Alle prüfbaren Blöcke mit ihrer Position (ohne Code-Blöcke). */
export function spellBlocks(doc: PMNode): Array<{ pos: number; text: string }> {
  const blocks: Array<{ pos: number; text: string }> = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    if (!node.type.spec.code) {
      const text = blockText(node);
      if (/\p{L}{2}/u.test(text)) blocks.push({ pos, text });
    }
    return false;
  });
  return blocks;
}

export const Spelling = Extension.create({
  name: "vtxSpelling",
  addProseMirrorPlugins() {
    return [
      new Plugin<DecorationSet>({
        key: spellingKey,
        state: {
          init: () => DecorationSet.empty,
          apply(tr, current) {
            const next = tr.getMeta(spellingKey) as SpellRange[] | undefined;
            if (next) {
              return DecorationSet.create(
                tr.doc,
                next.map((range) => Decoration.inline(range.from, range.to, { class: "spell-miss" }, { word: range.word })),
              );
            }
            return tr.docChanged ? current.map(tr.mapping, tr.doc) : current;
          },
        },
        props: {
          decorations(state) {
            return spellingKey.getState(state);
          },
        },
      }),
    ];
  },
});
