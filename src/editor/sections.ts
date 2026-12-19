// Gliederung: Abschnitte (Überschrift samt Inhalt) zählen und verschieben – ohne DOM, testbar.
import type { Node as PMNode } from "@tiptap/pm/model";
import type { Transaction } from "@tiptap/pm/state";

export type Section = {
  /** Index des obersten Blocks mit der Überschrift */
  block: number;
  /** erster Block nach dem Abschnitt */
  end: number;
  level: number;
  /** Wörter des Abschnitts einschließlich Unterabschnitten */
  words: number;
};

function countWords(node: PMNode): number {
  const text = node.textBetween(0, node.content.size, " ", " ");
  return text.split(/\s+/).filter((word) => /[\p{L}\p{N}]/u.test(word)).length;
}

export function sections(doc: PMNode): Section[] {
  const result: Section[] = [];
  const open: Section[] = [];
  doc.forEach((node, _offset, index) => {
    if (node.type.name === "heading") {
      const level = Number(node.attrs.level ?? 1);
      while (open.length && open[open.length - 1].level >= level) open.pop()!.end = index;
      const section = { block: index, end: doc.childCount, level, words: 0 };
      result.push(section);
      open.push(section);
    }
    const words = countWords(node);
    for (const section of open) section.words += words;
  });
  return result;
}

function positionOf(doc: PMNode, block: number): number {
  let pos = 0;
  for (let index = 0; index < block && index < doc.childCount; index += 1) pos += doc.child(index).nodeSize;
  return pos;
}

/**
 * Verschiebt den Abschnitt ab Block `from` vor den Block `before` (`doc.childCount`: ans Ende).
 * `null`, wenn sich nichts ändert (Ziel liegt im Abschnitt selbst).
 */
export function moveSection(tr: Transaction, from: number, before: number): Transaction | null {
  const doc = tr.doc;
  const section = sections(doc).find((item) => item.block === from);
  if (!section || (before >= section.block && before <= section.end)) return null;
  const start = positionOf(doc, section.block);
  const end = positionOf(doc, section.end);
  const target = positionOf(doc, before);
  const content = doc.slice(start, end).content;
  tr.delete(start, end);
  return tr.insert(target > start ? target - (end - start) : target, content);
}
