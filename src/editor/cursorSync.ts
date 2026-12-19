/**
 * Cursor-Sync visuell ↔ Code (Frontend-Seite, ohne DOM): Position im ProseMirror-Dokument ↔ Block +
 * Texthinweis. Die Rechenregeln (Normalisierung, Suchkette, Rückfall auf Bruchteil/Blockanfang)
 * entsprechen `src-tauri/src/core/cursor.rs`. Atome (Formeln, Bilder …) zählen nicht als Text.
 */
import type { Node as PMNode } from "@tiptap/pm/model";
import type { BlockCursor, CursorHint } from "../api";

const HINT_LEN = 40;

type BlockText = {
  /** normalisierter Klartext des obersten Blocks */
  chars: string[];
  /** Dokumentposition vor jedem Zeichen */
  pos: number[];
  /** Position hinter dem letzten Zeichen bzw. Blockanfang (leerer Text) */
  end: number;
  /** Dokumentposition des Blockanfangs */
  start: number;
};

function blockStart(doc: PMNode, block: number): number {
  let pos = 0;
  for (let index = 0; index < block; index += 1) pos += doc.child(index).nodeSize;
  return pos;
}

/** Klartext eines obersten Blocks: Textblöcke durch ein Leerzeichen getrennt, Leerraum zusammengefasst. */
function blockText(doc: PMNode, block: number): BlockText {
  const start = blockStart(doc, block);
  const node = doc.child(block);
  const chars: string[] = [];
  const pos: number[] = [];
  let end = start;
  const push = (char: string, at: number) => {
    if (/[{}[\]$]/.test(char)) return;
    const next = /\s|~|&/.test(char) ? " " : char;
    if (next === " " && (chars.length === 0 || chars[chars.length - 1] === " ")) return;
    chars.push(next);
    pos.push(at);
    end = at + char.length;
  };
  const textblock = (child: PMNode, childPos: number) => {
    let separated = false;
    child.forEach((part, offset) => {
      if (!part.isText) return; // Atome und Zeilenumbrüche: kein Text
      const value = part.text ?? "";
      const base = childPos + 1 + offset;
      if (!separated && chars.length > 0) {
        push(" ", Math.max(end, childPos));
      }
      separated = true;
      // nach Codepunkten (Surrogatpaare bleiben ganz); Position = UTF-16-Offset des Zeichens
      let at = base;
      for (const char of value) {
        push(char, at);
        at += char.length;
      }
    });
  };
  if (node.isTextblock) textblock(node, start);
  else if (!node.isAtom) {
    node.descendants((child, offset) => {
      if (child.isTextblock) {
        textblock(child, start + 1 + offset);
        return false;
      }
      return true;
    });
  }
  return { chars, pos, end, start };
}

/** Oberster Block und Texthinweis an einer Dokumentposition. */
export function hintAt(doc: PMNode, position: number): { block: number; hint: CursorHint } {
  if (doc.childCount === 0) return { block: 0, hint: { before: "", after: "", fraction: 0 } };
  const clamped = Math.max(0, Math.min(position, doc.content.size));
  const block = Math.min(doc.resolve(clamped).index(0), doc.childCount - 1);
  const text = blockText(doc, block);
  let index = 0;
  while (index < text.pos.length && text.pos[index] < clamped) index += 1;
  return {
    block,
    hint: {
      before: text.chars.slice(Math.max(0, index - HINT_LEN), index).join(""),
      after: text.chars.slice(index, index + HINT_LEN).join(""),
      fraction: text.chars.length ? index / text.chars.length : 0,
    },
  };
}

function normalize(value: string): string[] {
  const result: string[] = [];
  for (const char of value) {
    if (/[{}[\]$]/.test(char) || char === "￼") continue;
    const next = /\s|~|&/.test(char) ? " " : char;
    if (next === " " && result[result.length - 1] === " ") continue;
    result.push(next);
  }
  return result;
}

function findAll(hay: string[], needle: string[]): number[] {
  const found: number[] = [];
  if (needle.length === 0 || needle.length > hay.length) return found;
  for (let start = 0; start + needle.length <= hay.length; start += 1) {
    let same = true;
    for (let index = 0; index < needle.length; index += 1) {
      if (hay[start + index] !== needle[index]) {
        same = false;
        break;
      }
    }
    if (same) found.push(start);
  }
  return found;
}

const isWord = (char: string) => /[\p{L}\p{N}]/u.test(char);

/** Suchkette wie in Rust: ganzer Hinweis → nur danach → nur davor → 20/10 Zeichen → Wort an der Marke. */
function candidates(before: string[], after: string[]): Array<[string[], string[]]> {
  const list: Array<[string[], string[]]> = [];
  const add = (b: string[], a: string[]) => {
    if (b.length === 0 && a.length === 0) return;
    if (list.some(([lb, la]) => lb.join("") === b.join("") && la.join("") === a.join(""))) return;
    list.push([b, a]);
  };
  const tail = (chars: string[], count: number) => chars.slice(Math.max(0, chars.length - count));
  add(before, after);
  add([], after);
  add(before, []);
  for (const len of [20, 10]) {
    add(tail(before, len), after.slice(0, len));
    add([], after.slice(0, len));
    add(tail(before, len), []);
  }
  let wordBefore = 0;
  while (wordBefore < before.length && isWord(before[before.length - 1 - wordBefore])) wordBefore += 1;
  let wordAfter = 0;
  while (wordAfter < after.length && isWord(after[wordAfter])) wordAfter += 1;
  if (wordBefore + wordAfter >= 2) add(tail(before, wordBefore), after.slice(0, wordAfter));
  return list;
}

/** Position (Dokument) für ein Ziel aus dem Code; `node: true` bei Atomblöcken (NodeSelection). */
export function posFor(doc: PMNode, target: BlockCursor): { pos: number; node: boolean } {
  if (doc.childCount === 0) return { pos: 0, node: false };
  const block = Math.max(0, Math.min(target.block, doc.childCount - 1));
  const text = blockText(doc, block);
  const start = text.start;
  if (doc.child(block).isAtom) return { pos: start, node: true };
  const toPos = (index: number) => (index >= text.pos.length ? text.end : text.pos[index]);
  const total = Math.max(1, text.chars.length);
  const fraction = Number.isFinite(target.hint.fraction) ? Math.min(1, Math.max(0, target.hint.fraction)) : 0;
  const before = normalize(target.hint.before);
  const after = normalize(target.hint.after);
  if (before[before.length - 1] === " " && after[0] === " ") after.shift();
  for (const [b, a] of candidates(before, after)) {
    const hits = findAll(text.chars, [...b, ...a]).map((hit) => hit + b.length);
    if (hits.length === 0) continue;
    const best = hits.reduce((x, y) => (Math.abs(y / total - fraction) < Math.abs(x / total - fraction) ? y : x));
    return { pos: toPos(best), node: false };
  }
  if (text.chars.length === 0) return { pos: Math.min(start + 1, doc.content.size), node: false };
  return { pos: toPos(Math.round(fraction * text.chars.length)), node: false };
}
