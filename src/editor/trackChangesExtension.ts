/**
 * Editor-Anbindung für „Änderungen nachverfolgen“ (R2.1): schreibt Benutzertransaktionen über
 * `trackTransaction` um (Tiptap-Hook `dispatchTransaction`), fügt aus der Zwischenablage nur die Endfassung
 * ein (gelöschter Text entfällt), markiert Eingaben aus einer Komposition (IME, tote Tasten) nachträglich und
 * stellt Annehmen/Ablehnen bereit. Logik: `trackChanges.ts`.
 */
import { Extension } from "@tiptap/core";
import type { Editor } from "@tiptap/core";
import { Plugin, PluginKey, TextSelection } from "@tiptap/pm/state";
import {
  changesAt,
  extendRange,
  finalSlice,
  listChanges,
  markInserted,
  neighbourChange,
  reconcileChanges,
  resolveChanges,
  trackTransaction,
} from "./trackChanges";
import type { Range, TrackedChangeEntry } from "./trackChanges";

export type TrackChangesStorage = {
  /** Nachverfolgung an */
  enabled: boolean;
  /** Kürzel des aktuellen Autors */
  author: string;
  /** Hinweis bei Absatz-/Objektänderungen, die nicht markiert werden können (je Vorfall) */
  onStructural: (() => void) | null;
  /** Während einer Komposition eingefügter Bereich (wird nach `compositionend` markiert) */
  composed: Range | null;
};

const pasteKey = new PluginKey("trackChangesPaste");

export const TrackChanges = Extension.create<Record<string, never>, TrackChangesStorage>({
  name: "trackChanges",
  addStorage() {
    return { enabled: false, author: "", onStructural: null, composed: null };
  },
  dispatchTransaction({ transaction, next }) {
    const storage = this.storage;
    const view = this.editor.view as { composing?: boolean } | undefined;
    if (!storage.enabled || !storage.author) {
      next(transaction);
      return;
    }
    // Während einer IME-Eingabe (Akzente, Zeichenauswahl) nicht umschreiben – das DOM gehört dem Browser.
    // Der eingefügte Bereich wird gemerkt und nach `compositionend` als Einfügung markiert.
    if (view?.composing) {
      if (transaction.docChanged) storage.composed = extendRange(storage.composed, transaction);
      next(transaction);
      return;
    }
    if (storage.composed && transaction.docChanged) storage.composed = extendRange(storage.composed, transaction);
    const result = trackTransaction(this.editor.state, transaction, { author: storage.author, date: new Date().toISOString() });
    if (result.structural) storage.onStructural?.();
    next(result.transaction ?? transaction);
  },
  addProseMirrorPlugins() {
    const editor = this.editor;
    const storage = this.storage;
    const markComposed = () => {
      const range = storage.composed;
      storage.composed = null;
      if (!range || !storage.enabled || !storage.author || editor.isDestroyed) return;
      const tr = markInserted(editor.state, range, { author: storage.author, date: new Date().toISOString() });
      if (tr) editor.view.dispatch(tr);
    };
    return [
      new Plugin({
        key: pasteKey,
        props: {
          // Eingefügter Inhalt bringt keine Änderungen mit: nur die Endfassung (gelöschter Text entfällt,
          // Einfügungen werden normaler Text); bei aktiver Nachverfolgung wird er neu markiert. Ausnahme:
          // internes Verschieben ohne Nachverfolgung behält die Marken (nichts geht verloren).
          transformPasted: (slice, view) => {
            const type = editor.schema.marks.trackedChange;
            if (!type) return slice;
            const dragging = (view as unknown as { dragging?: { move?: boolean } | null }).dragging;
            if (dragging?.move && !storage.enabled) return slice;
            return finalSlice(slice, type);
          },
          // Text für andere Programme: Endfassung
          clipboardTextSerializer: (slice) => {
            const type = editor.schema.marks.trackedChange;
            const content = type ? finalSlice(slice, type).content : slice.content;
            return content.textBetween(0, content.size, "\n\n");
          },
          handleDOMEvents: {
            compositionend: () => {
              // ProseMirror übernimmt die Komposition erst nach diesem Ereignis ins Dokument.
              window.setTimeout(markComposed, 0);
              return false;
            },
          },
        },
      }),
    ];
  },
});

function storageOf(editor: Editor): TrackChangesStorage | undefined {
  return (editor.storage as unknown as Record<string, TrackChangesStorage | undefined>).trackChanges;
}

export function setTrackChanges(editor: Editor, enabled: boolean, author: string, onStructural: (() => void) | null): void {
  const storage = storageOf(editor);
  if (!storage) return;
  storage.enabled = enabled;
  storage.author = author;
  storage.onStructural = onStructural;
  if (!enabled) storage.composed = null;
}

export function documentChanges(editor: Editor): TrackedChangeEntry[] {
  const type = editor.schema.marks.trackedChange;
  return type ? listChanges(editor.state.doc, type) : [];
}

/**
 * Annehmen/Ablehnen der Einträge (eine Transaktion, rückgängig machbar). Einträge werden im aktuellen Dokument
 * wiedergefunden (`reconcileChanges`); liefert die Zahl der tatsächlich bearbeiteten Einträge.
 */
export function resolveDocumentChanges(editor: Editor, entries: TrackedChangeEntry[], accept: boolean): number {
  const type = editor.schema.marks.trackedChange;
  if (!type) return 0;
  const count = reconcileChanges(editor.state.doc, type, entries).length;
  const tr = resolveChanges(editor.state, entries, accept);
  if (!tr) return 0;
  editor.view.dispatch(tr);
  return count;
}

/** Änderung an der Schreibmarke (genau eine) bzw. alle im markierten Bereich. */
export function changesAtSelection(editor: Editor): TrackedChangeEntry[] {
  const { from, to } = editor.state.selection;
  return changesAt(documentChanges(editor), from, to);
}

/**
 * Springt zur nächsten (`1`) bzw. vorherigen (`-1`) Änderung bzw. zu `entry` (im aktuellen Dokument
 * wiedergefunden) und markiert sie. `null` = nicht (mehr) vorhanden.
 */
export function gotoChange(editor: Editor, direction: 1 | -1, entry?: TrackedChangeEntry): TrackedChangeEntry | null {
  const type = editor.schema.marks.trackedChange;
  const target = entry
    ? type
      ? (reconcileChanges(editor.state.doc, type, [entry])[0] ?? null)
      : null
    : neighbourChange(documentChanges(editor), editor.state.selection.from, direction);
  if (!target) return null;
  const tr = editor.state.tr.setSelection(TextSelection.create(editor.state.doc, target.from, target.to)).scrollIntoView();
  editor.view.dispatch(tr);
  editor.view.focus();
  return target;
}
