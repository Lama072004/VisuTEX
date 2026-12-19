/**
 * Änderungen nachverfolgen (R2.1) – reine Transaktionslogik, ohne DOM testbar
 * (`tests/track-changes.test.mjs`).
 *
 * Bei aktiver Nachverfolgung wird jede Texteingabe/-löschung innerhalb eines Absatzes umgeschrieben:
 * - eingefügter Text → Marke `trackedChange{kind: "added"}`;
 * - gelöschter Text bleibt stehen und wird `deleted` (eigener neuer Text wird wirklich gelöscht);
 * - Markieren + Tippen → `replacedNew` (neu, davor) + `replacedOld` (alt) mit gemeinsamer `group`
 *   → im Export `\replaced[id=…]{neu}{alt}`;
 * - in gelöschten Text wird nicht geschrieben (Eingabe hinter die Löschung).
 * Absatz-/Objektänderungen (Absatz teilen, Blöcke, Tabellen) sind in LaTeX nicht als Änderung
 * darstellbar → werden unverändert ausgeführt (`structural: true`, die Oberfläche zeigt einmal einen Hinweis).
 *
 * Export/Import der Marke: Rust `core/export.rs` (`tracked_marks`) und `core/import.rs`.
 */
import { Fragment, Mark, Slice } from "@tiptap/pm/model";
import type { MarkType, Node as PMNode } from "@tiptap/pm/model";
import { EditorState, Selection, TextSelection } from "@tiptap/pm/state";
import type { Transaction } from "@tiptap/pm/state";
import { ReplaceStep } from "@tiptap/pm/transform";
import type { TrackedChangeKind } from "./schema";

/** Meta-Schlüssel: `"resolve"` (Annehmen/Ablehnen) und `"tracked"` (schon umgeschrieben) werden nicht verfolgt. */
export const TRACK_META = "trackChanges";

export type TrackOptions = {
  /** Kürzel des Autors (`id` in `changes`) */
  author: string;
  /** Zeitpunkt (ISO), nur Anzeige */
  date?: string;
  /** neue Paarkennung für Ersetzungen */
  newGroup?: () => string;
};

export type TrackResult = {
  /** umgeschriebene Transaktion; `null` = unverändert ausführen */
  transaction: Transaction | null;
  /** Struktur-Änderung, die nicht markiert werden kann (Hinweis anzeigen) */
  structural: boolean;
};

const REMOVAL = new Set(["deleted", "replacedOld"]);
const INSERTION = new Set(["added", "replacedNew"]);

function changeType(state: EditorState): MarkType | undefined {
  return state.schema.marks.trackedChange;
}

function changeMark(type: MarkType, node: PMNode | null | undefined): Mark | undefined {
  return node ? type.isInSet(node.marks) : undefined;
}

export function isRemoval(mark: Mark | undefined): boolean {
  return !!mark && REMOVAL.has(String(mark.attrs.kind));
}

export function isInsertion(mark: Mark | undefined): boolean {
  return !!mark && INSERTION.has(String(mark.attrs.kind));
}

let groupCounter = 0;
function defaultGroup(): string {
  groupCounter += 1;
  return `g${Date.now().toString(36)}${groupCounter.toString(36)}`;
}

/** Inhalt eines Einfüge-Slice als Inline-Fragment; `null` = Struktur (Absätze, Blöcke). */
function inlineContent(slice: Slice): Fragment | null {
  const content = slice.content;
  if (content.size === 0) return Fragment.empty;
  let inline = true;
  content.forEach((node) => {
    if (!node.isInline) inline = false;
  });
  if (inline && slice.openStart === 0 && slice.openEnd === 0) return content;
  if (slice.openStart === 1 && slice.openEnd === 1 && content.childCount === 1 && content.firstChild!.isTextblock) {
    return content.firstChild!.content;
  }
  return null;
}

/** Entfernt `trackedChange` aus allen Knoten eines Fragments (rekursiv). */
export function stripChanges(fragment: Fragment, type: MarkType): Fragment {
  const nodes: PMNode[] = [];
  fragment.forEach((node) => {
    const marks = type.removeFromSet(node.marks);
    const content = node.content.size ? stripChanges(node.content, type) : node.content;
    nodes.push(node.isText ? node.mark(marks) : node.type.create(node.attrs, content, marks));
  });
  return Fragment.fromArray(nodes);
}

/**
 * Endfassung eines Fragments: gelöschter Inhalt (`deleted`/`replacedOld`) entfällt, Einfügungen
 * verlieren ihre Marke (rekursiv). So erweckt Kopieren/Einfügen gelöschten Text nicht wieder.
 */
export function finalContent(fragment: Fragment, type: MarkType): Fragment {
  const nodes: PMNode[] = [];
  fragment.forEach((node) => {
    if (node.isInline && isRemoval(changeMark(type, node))) return;
    const marks = type.removeFromSet(node.marks);
    const content = node.content.size ? finalContent(node.content, type) : node.content;
    nodes.push(node.isText ? node.mark(marks) : node.type.create(node.attrs, content, marks));
  });
  return Fragment.fromArray(nodes);
}

/**
 * Endfassung für eingefügtes HTML in Editoren ohne Änderungsmarke (Folien-Textfelder): Elemente gelöschter
 * Änderungen (`span.vtx-change-removed`, siehe `schema.ts`) entfallen. Ohne DOM (Tests) unverändert.
 */
export function dropRemovedChangesHtml(html: string): string {
  if (!html.includes("vtx-change-removed") || typeof DOMParser === "undefined") return html;
  const parsed = new DOMParser().parseFromString(html, "text/html");
  parsed.querySelectorAll("span.vtx-change-removed").forEach((element) => element.remove());
  return parsed.body.innerHTML;
}

/** `finalContent` für einen Slice (Zwischenablage, Ziehen). */
export function finalSlice(slice: Slice, type: MarkType): Slice {
  return new Slice(finalContent(slice.content, type), slice.openStart, slice.openEnd);
}

type Segment = { from: number; to: number; mark: Mark | undefined };

function segments(doc: PMNode, from: number, to: number, type: MarkType): Segment[] {
  const result: Segment[] = [];
  doc.nodesBetween(from, to, (node, pos) => {
    if (!node.isInline) return true;
    const start = Math.max(pos, from);
    const end = Math.min(pos + node.nodeSize, to);
    if (end > start) result.push({ from: start, to: end, mark: changeMark(type, node) });
    return false;
  });
  return result;
}

/**
 * Wandelt Ersetzungen ohne Partner in den Absätzen von `[from, to]` um: `replacedNew` ohne direkt folgendes
 * `replacedOld` derselben Gruppe → `added`, `replacedOld` ohne direkt vorangehendes `replacedNew` → `deleted`.
 */
export function fixOrphans(tr: Transaction, type: MarkType, from: number, to: number): void {
  const doc = tr.doc;
  const start = Math.max(0, Math.min(from, doc.content.size));
  const end = Math.max(start, Math.min(to, doc.content.size));
  const blocks: Array<{ node: PMNode; pos: number }> = [];
  doc.nodesBetween(start, end, (node, pos) => {
    if (node.isTextblock) {
      blocks.push({ node, pos });
      return false;
    }
    return true;
  });
  for (const { node, pos } of blocks) {
    const runs: Array<{ from: number; to: number; mark: Mark }> = [];
    node.forEach((child, offset) => {
      const mark = changeMark(type, child);
      const childFrom = pos + 1 + offset;
      const last = runs[runs.length - 1];
      if (mark && last && last.to === childFrom && last.mark.eq(mark)) last.to = childFrom + child.nodeSize;
      else if (mark) runs.push({ from: childFrom, to: childFrom + child.nodeSize, mark });
    });
    runs.forEach((run, index) => {
      const kind = String(run.mark.attrs.kind);
      const group = run.mark.attrs.group;
      const next = runs[index + 1];
      const previous = runs[index - 1];
      const pairedNext = !!next && next.from === run.to && next.mark.attrs.kind === "replacedOld" && next.mark.attrs.group === group;
      const pairedPrevious = !!previous && previous.to === run.from && previous.mark.attrs.kind === "replacedNew" && previous.mark.attrs.group === group;
      if ((kind === "replacedNew" && !pairedNext) || (kind === "replacedOld" && !pairedPrevious)) {
        const replacement = type.create({ ...run.mark.attrs, kind: kind === "replacedNew" ? "added" : "deleted", group: "" });
        tr.addMark(run.from, run.to, replacement);
      }
    });
  }
}

/** Überträgt alle Meta-Angaben (Verlauf, Einfügen, Add-ons …) und das Scrollen auf die umgeschriebene Transaktion. */
function copyMeta(from: Transaction, to: Transaction): void {
  const meta = (from as unknown as { meta?: Record<string, unknown> }).meta ?? {};
  for (const key of Object.keys(meta)) {
    if (key !== TRACK_META) to.setMeta(key, meta[key]);
  }
  if (from.scrolledIntoView) to.scrollIntoView();
}

/** Gleiche Änderung (ohne Zeitpunkt): benachbarte Stücke bilden einen Eintrag. */
function sameChange(a: Mark, b: Mark): boolean {
  return a.attrs.kind === b.attrs.kind && a.attrs.author === b.attrs.author && a.attrs.comment === b.attrs.comment && a.attrs.group === b.attrs.group;
}

/** Eigene, einfache Löschung (`deleted` desselben Autors) – wird beim Weiterlöschen wiederverwendet. */
function ownDeletion(mark: Mark | undefined, author: string): mark is Mark {
  return !!mark && mark.attrs.kind === "deleted" && mark.attrs.author === author;
}

/**
 * Löschen/Ersetzen über Absatzgrenzen (z. B. Alles markieren + Entf/Tippen, mehrere Absätze markiert): Text je
 * Absatz als `deleted` markieren, **ohne** Absätze zu verbinden; eigener neuer Text wird wirklich gelöscht;
 * Eingetipptes landet als `added` am Anfang des Bereichs. Objekte (Bild, Formelblock …) bleiben stehen
 * (`structural`). `null` = nicht darstellbar (Struktur-Einfügung).
 */
function trackSpanning(state: EditorState, step: ReplaceStep, type: MarkType, options: TrackOptions): TrackResult | null {
  const { from, to, slice } = step;
  let inserted = inlineContent(slice);
  if (inserted === null && slice.content.childCount === 1 && slice.content.firstChild!.isTextblock) {
    inserted = slice.content.firstChild!.content;
  }
  if (inserted === null) return null;
  const parts: Segment[] = [];
  let objects = false;
  let firstInline: number | null = null;
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.isTextblock) {
      if (node.type.spec.code) {
        objects = true;
        return false;
      }
      const start = pos + 1;
      if (firstInline === null) firstInline = Math.max(start, Math.min(from, start + node.content.size));
      node.forEach((child, offset) => {
        const childFrom = start + offset;
        const begin = Math.max(childFrom, from);
        const end = Math.min(childFrom + child.nodeSize, to);
        if (end > begin) parts.push({ from: begin, to: end, mark: changeMark(type, child) });
      });
      return false;
    }
    if (node.isLeaf || node.isAtom) {
      objects = true;
      return false;
    }
    return true;
  });
  if (firstInline === null) return null;
  const out = state.tr;
  const date = options.date ?? "";
  const own = parts.filter((part) => isInsertion(part.mark) && part.mark!.attrs.author === options.author);
  const removal = type.create({ kind: "deleted", author: options.author, comment: "", group: "", options: "", date });
  for (const part of parts) {
    if (isRemoval(part.mark) || own.includes(part)) continue;
    out.addMark(part.from, part.to, removal);
  }
  for (const part of [...own].reverse()) out.delete(part.from, part.to);
  let insertAt = out.mapping.map(firstInline, -1);
  let $insert = out.doc.resolve(insertAt);
  while (isRemoval(changeMark(type, $insert.nodeBefore)) && isRemoval(changeMark(type, $insert.nodeAfter))) {
    insertAt += $insert.nodeAfter!.nodeSize;
    $insert = out.doc.resolve(insertAt);
  }
  if (inserted.size > 0) {
    const mark = type.create({ kind: "added", author: options.author, comment: "", group: "", options: "", date });
    const nodes: PMNode[] = [];
    stripChanges(inserted, type).forEach((node) => nodes.push(node.mark(mark.addToSet(node.marks))));
    out.replace(insertAt, insertAt, new Slice(Fragment.fromArray(nodes), 0, 0));
  }
  try {
    out.setSelection(TextSelection.create(out.doc, insertAt + inserted.size));
  } catch {
    out.setSelection(Selection.near(out.doc.resolve(Math.min(insertAt, out.doc.content.size))));
  }
  return { transaction: out, structural: objects };
}

/**
 * Schreibt eine Transaktion für „Änderungen nachverfolgen“ um (siehe Dateikopf). Rein: liest nur `state`
 * und `tr`, liefert eine neue Transaktion auf `state`.
 */
export function trackTransaction(state: EditorState, tr: Transaction, options: TrackOptions): TrackResult {
  const type = changeType(state);
  const untouched: TrackResult = { transaction: null, structural: false };
  if (!type || !tr.docChanged || !options.author) return untouched;
  const meta = tr.getMeta(TRACK_META);
  if (meta === "resolve" || meta === "tracked" || meta === "ignore") return untouched;
  // Rückgängig/Wiederholen stellt einen früheren Stand her – nicht erneut verfolgen.
  if (tr.getMeta("history$")) return untouched;
  if (!tr.steps.some((step) => step instanceof ReplaceStep)) return untouched;
  // Ganzes Dokument per `setContent` ersetzt (Laden, Wechsel aus der Code-Ansicht, Versionen) – kein
  // Bearbeitungsschritt. Tiptap setzt dabei immer `preventUpdate`; „Alles markieren + Entf“ dagegen nicht.
  const whole = tr.steps.some((step, index) => step instanceof ReplaceStep && step.from === 0 && step.to === tr.docs[index].content.size);
  if (whole && tr.getMeta("preventUpdate") !== undefined) return untouched;
  if (!tr.steps.every((step) => step instanceof ReplaceStep)) return { transaction: null, structural: true };

  // Ein Schritt über Absatzgrenzen: je Absatz markieren statt verbinden.
  if (tr.steps.length === 1) {
    const step = tr.steps[0] as ReplaceStep;
    const $from = state.doc.resolve(step.from);
    const $to = state.doc.resolve(step.to);
    if (step.from < step.to && (!$from.parent.isTextblock || $from.parent !== $to.parent)) {
      const spanning = trackSpanning(state, step, type, options);
      if (!spanning) return { transaction: null, structural: true };
      if (spanning.transaction) {
        copyMeta(tr, spanning.transaction);
        spanning.transaction.setMeta(TRACK_META, "tracked");
      }
      return spanning;
    }
  }

  const out = state.tr;
  const newGroup = options.newGroup ?? defaultGroup;
  // Abbildung von Positionen in tr.docs[i] auf out.doc (stückweise je Schritt aufgebaut).
  let map: (pos: number, assoc: number) => number = (pos) => pos;
  let deletionCursor: number | null = null;
  let touchedFrom = Infinity;
  let touchedTo = -Infinity;

  for (let index = 0; index < tr.steps.length; index++) {
    const step = tr.steps[index] as ReplaceStep;
    const { from, to, slice } = step;
    const inserted = inlineContent(slice);
    if (inserted === null) return { transaction: null, structural: true };
    const F = map(from, -1);
    const T = Math.max(F, map(to, 1));
    const $from = out.doc.resolve(F);
    const $to = out.doc.resolve(T);
    if (!$from.parent.isTextblock || $from.parent !== $to.parent || $from.parent.type.spec.code) {
      return { transaction: null, structural: true };
    }
    // Inline-Atome innerhalb eines Knotens (z. B. Fußnotentext) gibt es nicht; Bereich liegt auf Kindgrenzen.
    const parts = F < T ? segments(out.doc, F, T, type) : [];
    const own = parts.filter((part) => isInsertion(part.mark) && part.mark!.attrs.author === options.author);
    const toMark = parts.filter((part) => !isRemoval(part.mark) && !own.includes(part));
    const insertedSize = inserted.size;
    const isReplace = toMark.length > 0 && insertedSize > 0;
    const group = isReplace ? newGroup() : "";
    // Weiterlöschen (Rücktaste/Entf neben eigener Löschung) setzt dieselbe Löschung fort – ein Eintrag statt vieler.
    const continued = isReplace
      ? undefined
      : [changeMark(type, $from.nodeBefore), changeMark(type, $to.nodeAfter)].find((mark) => ownDeletion(mark, options.author));
    const removalMark = continued ?? type.create({
      kind: (isReplace ? "replacedOld" : "deleted") as TrackedChangeKind,
      author: options.author,
      comment: "",
      group,
      options: "",
      date: options.date ?? "",
    });
    for (const part of toMark) out.addMark(part.from, part.to, removalMark);
    let removedOwn = 0;
    for (const part of [...own].reverse()) {
      out.delete(part.from, part.to);
      removedOwn += part.to - part.from;
    }
    const kept = T - F - removedOwn;
    // Einfügeposition: bei Ersetzung vor dem alten Text, sonst dahinter; nie mitten in eine Löschung.
    let insertAt = isReplace ? F : F + kept;
    if (!isReplace && insertedSize > 0) {
      let $insert = out.doc.resolve(insertAt);
      while (isRemoval(changeMark(type, $insert.nodeBefore)) && isRemoval(changeMark(type, $insert.nodeAfter))) {
        insertAt += $insert.nodeAfter!.nodeSize;
        $insert = out.doc.resolve(insertAt);
      }
    }
    if (insertedSize > 0) {
      const $insert = out.doc.resolve(insertAt);
      const before = changeMark(type, $insert.nodeBefore);
      const after = changeMark(type, $insert.nodeAfter);
      const continues = (mark: Mark | undefined) => isInsertion(mark) && mark!.attrs.author === options.author;
      const insertionMark = isReplace
        ? type.create({ kind: "replacedNew", author: options.author, comment: "", group, options: "", date: options.date ?? "" })
        : continues(before)
          ? before!
          : continues(after) && after!.attrs.kind === "added"
            ? after!
            : type.create({ kind: "added", author: options.author, comment: "", group: "", options: "", date: options.date ?? "" });
      const nodes: PMNode[] = [];
      stripChanges(inserted, type).forEach((node) => nodes.push(node.mark(insertionMark.addToSet(node.marks))));
      out.replace(insertAt, insertAt, new Slice(Fragment.fromArray(nodes), 0, 0));
    }
    touchedFrom = Math.min(touchedFrom, F);
    touchedTo = Math.max(touchedTo, F + kept + insertedSize);
    if (tr.steps.length === 1 && insertedSize === 0) {
      // Rücktaste (Schreibmarke stand hinten) → vor die Löschung, Entf/Auswahl → dahinter (wie Word).
      const selection = state.selection;
      deletionCursor = selection.empty && selection.head === to ? F : F + kept;
    }

    const previous = map;
    const n = insertedSize;
    const width = to - from;
    // tr.docs[i+1]: […from) [eingefügt n] [Rest ab altem `to`]
    // out.doc:     […F) Ersetzung: [neu n][alt kept] [Rest] · sonst: [kept …][neu n bei insertAt] [Rest]
    map = (pos, assoc) => {
      if (pos < from) return previous(pos, assoc);
      if (pos === from && assoc < 0) return F;
      if (pos <= from + n) {
        if (pos === from + n && assoc > 0 && isReplace) return F + n + kept;
        return insertAt + (pos - from);
      }
      const shifted = previous(pos - n + width, assoc) - removedOwn;
      return shifted >= insertAt ? shifted + n : shifted;
    };
  }

  fixOrphans(out, type, touchedFrom - 1, touchedTo + 1);
  copyMeta(tr, out);
  out.setMeta(TRACK_META, "tracked");
  try {
    if (deletionCursor !== null) {
      out.setSelection(TextSelection.create(out.doc, deletionCursor));
    } else {
      // Auch ohne `selectionSet`: tr.selection ist die abgebildete Auswahl (z. B. hinter getipptem Text).
      const anchor = map(tr.selection.anchor, -1);
      const head = map(tr.selection.head, -1);
      out.setSelection(TextSelection.create(out.doc, anchor, head));
    }
  } catch {
    out.setSelection(Selection.near(out.doc.resolve(Math.min(touchedTo, out.doc.content.size))));
  }
  if (tr.storedMarksSet && tr.storedMarks) out.setStoredMarks(type.removeFromSet(tr.storedMarks));
  return { transaction: out, structural: false };
}

// ------------------------------------------------------------------ Liste, Annehmen, Ablehnen

export type TrackedChangeEntry = {
  /** eindeutig im aktuellen Dokument: Startposition */
  id: string;
  kind: "added" | "deleted" | "replaced";
  author: string;
  comment: string;
  date: string;
  from: number;
  to: number;
  /** eingefügter bzw. gelöschter Text (bei Ersetzung: neu) */
  text: string;
  /** bei Ersetzung: alter Text */
  oldText: string;
  /** Teilbereiche mit Art (für Annehmen/Ablehnen) */
  parts: Array<{ from: number; to: number; removal: boolean }>;
};

function inlineText(doc: PMNode, from: number, to: number): string {
  return doc.textBetween(from, to, " ", (node) => (node.isText ? "" : node.attrs.latex ? String(node.attrs.latex) : `[${node.type.name}]`));
}

/** Alle Änderungen in Dokumentreihenfolge; Ersetzung (neu + alt) als ein Eintrag. */
export function listChanges(doc: PMNode, type: MarkType): TrackedChangeEntry[] {
  const entries: TrackedChangeEntry[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const runs: Array<{ from: number; to: number; mark: Mark }> = [];
    node.forEach((child, offset) => {
      const mark = changeMark(type, child);
      const childFrom = pos + 1 + offset;
      const last = runs[runs.length - 1];
      if (mark && last && last.to === childFrom && sameChange(last.mark, mark)) last.to = childFrom + child.nodeSize;
      else if (mark) runs.push({ from: childFrom, to: childFrom + child.nodeSize, mark });
    });
    for (let index = 0; index < runs.length; index++) {
      const run = runs[index];
      const attrs = run.mark.attrs;
      const next = runs[index + 1];
      const base = { author: String(attrs.author ?? ""), comment: String(attrs.comment ?? ""), date: String(attrs.date ?? "") };
      if (attrs.kind === "replacedNew" && next && next.from === run.to && next.mark.attrs.kind === "replacedOld" && next.mark.attrs.group === attrs.group) {
        entries.push({
          ...base,
          id: String(run.from),
          kind: "replaced",
          from: run.from,
          to: next.to,
          text: inlineText(doc, run.from, run.to),
          oldText: inlineText(doc, next.from, next.to),
          parts: [{ from: run.from, to: run.to, removal: false }, { from: next.from, to: next.to, removal: true }],
        });
        index += 1;
        continue;
      }
      const removal = isRemoval(run.mark);
      entries.push({
        ...base,
        id: String(run.from),
        kind: removal ? "deleted" : "added",
        from: run.from,
        to: run.to,
        text: inlineText(doc, run.from, run.to),
        oldText: "",
        parts: [{ from: run.from, to: run.to, removal }],
      });
    }
    return false;
  });
  return entries;
}

/**
 * Annehmen (`accept = true`) bzw. Ablehnen der Einträge in **einer** Transaktion (ein Rückgängig-Schritt):
 * Annehmen entfernt die Marke bei Einfügungen und löscht gelöschten Text; Ablehnen umgekehrt.
 */
export function resolveChanges(state: EditorState, entries: TrackedChangeEntry[], accept: boolean): Transaction | null {
  const type = changeType(state);
  if (!type || entries.length === 0) return null;
  // Nie mit veralteten Positionen arbeiten (Liste aus einem früheren Stand, anderes Dokument): jeden Eintrag
  // im aktuellen Dokument wiederfinden, sonst auslassen.
  const current = reconcileChanges(state.doc, type, entries);
  if (current.length === 0) return null;
  const tr = state.tr;
  const deletions: Array<{ from: number; to: number }> = [];
  for (const entry of current) {
    for (const part of entry.parts) {
      const remove = part.removal === accept;
      if (remove) deletions.push(part);
      else tr.removeMark(part.from, part.to, type);
    }
  }
  deletions.sort((a, b) => b.from - a.from);
  for (const range of deletions) tr.delete(range.from, range.to);
  tr.setMeta(TRACK_META, "resolve");
  return tr;
}

function sameEntry(a: TrackedChangeEntry, b: TrackedChangeEntry): boolean {
  return a.kind === b.kind && a.author === b.author && a.comment === b.comment && a.text === b.text && a.oldText === b.oldText;
}

/**
 * Findet Einträge (z. B. aus der Seitenleiste, möglicherweise veraltet) im aktuellen Dokument wieder: zuerst an
 * derselben Stelle mit gleicher Art, Autor und gleichem Text, sonst als **einzige** gleiche Änderung im Dokument.
 * Nicht (eindeutig) auffindbare Einträge fallen weg – lieber nichts tun als falschen Text löschen.
 */
export function reconcileChanges(doc: PMNode, type: MarkType, entries: TrackedChangeEntry[]): TrackedChangeEntry[] {
  const current = listChanges(doc, type);
  const result: TrackedChangeEntry[] = [];
  for (const entry of entries) {
    let match = current.find((candidate) => candidate.from === entry.from && candidate.to === entry.to && sameEntry(candidate, entry));
    if (!match) {
      const candidates = current.filter((candidate) => sameEntry(candidate, entry));
      if (candidates.length === 1) match = candidates[0];
    }
    if (match && !result.includes(match)) result.push(match);
  }
  return result;
}

/**
 * Änderungen an der Schreibmarke bzw. in der Auswahl. Bei leerer Auswahl genau **eine**: die, in der die Marke
 * steht, sonst die links angrenzende (eben getippte), sonst die rechts angrenzende.
 */
export function changesAt(entries: TrackedChangeEntry[], from: number, to: number): TrackedChangeEntry[] {
  if (from !== to) return entries.filter((entry) => entry.from < to && entry.to > from);
  const inside = entries.find((entry) => entry.from < from && from < entry.to);
  const left = entries.find((entry) => entry.to === from);
  const right = entries.find((entry) => entry.from === from);
  const chosen = inside ?? left ?? right;
  return chosen ? [chosen] : [];
}

/** Eintrag an bzw. nach (`direction` 1) / vor (`-1`) einer Position – für „Nächste“/„Vorherige“. */
export function neighbourChange(entries: TrackedChangeEntry[], position: number, direction: 1 | -1): TrackedChangeEntry | null {
  if (entries.length === 0) return null;
  if (direction > 0) return entries.find((entry) => entry.from > position) ?? entries[0];
  const before = entries.filter((entry) => entry.to < position);
  return before[before.length - 1] ?? entries[entries.length - 1];
}

// ------------------------------------------------------------------ IME-Eingabe (Komposition)

export type Range = { from: number; to: number };

/**
 * Bereich, den eine (nicht verfolgte) Transaktion eingefügt hat, vereinigt mit einem bisherigen Bereich
 * (auf das neue Dokument abgebildet). Für Eingaben während einer Komposition (tote Tasten, IME).
 */
export function extendRange(range: Range | null, tr: Transaction): Range | null {
  let result: Range | null = range ? { from: tr.mapping.map(range.from, -1), to: tr.mapping.map(range.to, 1) } : null;
  tr.steps.forEach((step, index) => {
    const rest = tr.mapping.slice(index + 1);
    step.getMap().forEach((_oldStart, _oldEnd, newStart, newEnd) => {
      if (newEnd <= newStart) return;
      const from = rest.map(newStart, -1);
      const to = rest.map(newEnd, 1);
      result = result ? { from: Math.min(result.from, from), to: Math.max(result.to, to) } : { from, to };
    });
  });
  if (result && (result as Range).to <= (result as Range).from) return null;
  return result;
}

/**
 * Markiert nachträglich unmarkierten Text in `range` als eigene Einfügung (nach dem Ende einer Komposition).
 * Schließt an eine angrenzende eigene Einfügung an. `null` = nichts zu tun.
 */
export function markInserted(state: EditorState, range: Range, options: TrackOptions): Transaction | null {
  const type = changeType(state);
  if (!type || !options.author) return null;
  const from = Math.max(0, Math.min(range.from, state.doc.content.size));
  const to = Math.max(from, Math.min(range.to, state.doc.content.size));
  const parts = segments(state.doc, from, to, type).filter((part) => !part.mark);
  if (parts.length === 0) return null;
  const tr = state.tr;
  for (const part of parts) {
    const $at = state.doc.resolve(part.from);
    const before = changeMark(type, $at.nodeBefore);
    const mark =
      before && before.attrs.kind === "added" && before.attrs.author === options.author
        ? before
        : type.create({ kind: "added", author: options.author, comment: "", group: "", options: "", date: options.date ?? "" });
    tr.addMark(part.from, part.to, mark);
  }
  tr.setMeta(TRACK_META, "tracked");
  tr.setMeta("addToHistory", false);
  return tr;
}

/** Entfernt Änderungsmarken aus eingefügtem Inhalt (Zwischenablage). */
export function stripChangesFromSlice(slice: Slice, type: MarkType): Slice {
  return new Slice(stripChanges(slice.content, type), slice.openStart, slice.openEnd);
}
