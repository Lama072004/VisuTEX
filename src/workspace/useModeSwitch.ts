// Ansicht wechseln (visuell ↔ Code) mit Cursor-Sync (K2): `setMode` und das Setzen der Auswahl nach dem Wechsel
// Code → visuell (`usePendingReveal`). Aus App.tsx ausgelagert; beide Hooks stehen an der bisherigen Stelle.
import { useCallback, useEffect } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { NodeSelection, Selection } from "@tiptap/pm/state";
import { api, errorText } from "../api";
import type { BlockCursor } from "../api";
import type { CodeViewHandle } from "../components/CodeView";
import type { DialogApi } from "../components/Dialogs";
import { hintAt, posFor } from "../editor/cursorSync";
import type { FormatPainter } from "../editor/formatPainter";
import { documentJson } from "./documentState";
import { isPartialDocument, wrapPartial } from "./partialFile";
import type { CodeBase, StateSnapshot } from "./documentState";

export type PendingReveal = { target: BlockCursor; token: number };
export type RevealLine = { line: number; column?: number; token: number };

export type ModeSwitchContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  painter: FormatPainter | null;
  stateRef: { current: StateSnapshot };
  docCode: { current: string | null };
  codeBase: { current: CodeBase | null };
  codeViewHandle: { current: CodeViewHandle | null };
  syncFromCode: (locate?: boolean) => Promise<boolean>;
  setCode: Dispatch<SetStateAction<string>>;
  setSearch: Dispatch<SetStateAction<{ replace: boolean } | null>>;
  setRevealLine: Dispatch<SetStateAction<RevealLine | null>>;
  setModeState: Dispatch<SetStateAction<"visual" | "code">>;
  setPendingReveal: Dispatch<SetStateAction<PendingReveal | null>>;
};

export function useModeSwitch({ editor, dialogs, t, painter, stateRef, docCode, codeBase, codeViewHandle, syncFromCode, setCode, setSearch, setRevealLine, setModeState, setPendingReveal }: ModeSwitchContext) {
  /** Cursor-Sync: Anker im visuellen Editor – die Schreibmarke, wenn sichtbar, sonst der oberste sichtbare Block. */
  const visualAnchor = useCallback((): number => {
    if (!editor) return 0;
    const caret = editor.state.selection.from;
    try {
      const scroller = editor.view.dom.closest(".document-scroller");
      if (!(scroller instanceof HTMLElement)) return caret;
      const box = scroller.getBoundingClientRect();
      const coords = editor.view.coordsAtPos(caret);
      if (coords.top >= box.top && coords.bottom <= box.bottom) return caret;
      const dom = editor.view.dom.getBoundingClientRect();
      const top = editor.view.posAtCoords({ left: dom.left + Math.min(60, dom.width / 2), top: box.top + 12 });
      return top?.pos ?? caret;
    } catch {
      return caret;
    }
  }, [editor]);

  const setMode = useCallback(
    async (next: "visual" | "code", options?: { syncCursor?: boolean; reveal?: { line: number; column?: number } }) => {
      const current = stateRef.current;
      if (!editor) return;
      if (next === current.mode) {
        if (next === "code" && options?.reveal) setRevealLine({ line: options.reveal.line, column: options.reveal.column, token: Date.now() });
        return;
      }
      if (next === "code") {
        try {
          const anchor = hintAt(editor.state.doc, visualAnchor());
          // Teildatei ohne Präambel: Code-Ansicht zeigt das vollständige Dokument (gespeichert wird nur der Inhalt)
          const partial = isPartialDocument(current);
          const exported = await api.exportDocument(documentJson(editor), current.settings, current.customPreamble, partial ? null : docCode.current, partial);
          // Unveränderte Teildatei: die Originalzeilen zeigen, nicht den neu erzeugten Export
          const original = docCode.current === null ? null : partial ? wrapPartial(docCode.current, exported.generatedPreamble) : docCode.current;
          const text = original ?? exported.latex;
          // Zielzeile vor dem Einhängen bestimmen, damit die Code-Ansicht nur einmal springt
          let reveal: { line: number; column?: number; token: number } | null = options?.reveal ? { line: options.reveal.line, column: options.reveal.column, token: Date.now() } : null;
          if (!reveal && options?.syncCursor !== false) {
            // Feinposition: nie ein Grund, den Wechsel scheitern zu lassen (Rückfall: oben im Code)
            try {
              const cursor = await api.cursorToCode(text, exported.blockLines, anchor.block, anchor.hint);
              reveal = { line: cursor.line, column: cursor.column, token: Date.now() };
            } catch {
              /* ohne Position wechseln */
            }
          }
          codeBase.current = { code: text, generatedPreamble: exported.generatedPreamble, assets: exported.assets, blockLines: exported.blockLines };
          setCode(text);
          setSearch(null);
          painter?.stop();
          setRevealLine(reveal);
          setModeState("code");
        } catch (error) {
          await dialogs.alert(t("Code-Ansicht"), errorText(error));
        }
        return;
      }
      // Anker lesen, solange die Code-Ansicht noch eingehängt ist
      const anchor = options?.syncCursor === false ? null : (codeViewHandle.current?.anchor() ?? null);
      if (await syncFromCode(anchor !== null)) {
        const base = codeBase.current;
        let target: Awaited<ReturnType<typeof api.cursorToBlock>> = null;
        if (anchor && base?.blockLines) {
          try {
            const line = anchor.cursorVisible ? anchor.line : anchor.topLine;
            const column = anchor.cursorVisible ? anchor.column : 1;
            target = await api.cursorToBlock(stateRef.current.code, base.blockLines, line, column);
          } catch {
            /* ohne Position wechseln */
          }
        }
        setRevealLine(null);
        setPendingReveal(target ? { target, token: Date.now() } : null);
        setModeState("visual");
        // ohne Ziel: nur neu vermessen (mit Ziel übernimmt das der Effekt unten nach der Paginierung)
        if (!target) window.setTimeout(() => editor.storage.pagination.remeasure(), 50);
      }
    },
    [dialogs, editor, painter, syncFromCode, t, visualAnchor],
  );

  return { setMode };
}

export function usePendingReveal({ editor, mode, pendingReveal, setPendingReveal }: { editor: Editor | null; mode: "visual" | "code"; pendingReveal: PendingReveal | null; setPendingReveal: Dispatch<SetStateAction<PendingReveal | null>> }) {
  // Cursor-Sync Code → visuell: Auswahl erst setzen, wenn der visuelle Editor gerendert und die Paginierung fertig ist.
  useEffect(() => {
    if (!pendingReveal || !editor || mode !== "visual") return;
    let cancelled = false;
    void editor.storage.pagination.settled().then(() => {
      if (cancelled) return;
      try {
        const doc = editor.state.doc;
        const { pos, node } = posFor(doc, pendingReveal.target);
        const selection = node ? NodeSelection.create(doc, pos) : Selection.near(doc.resolve(Math.min(pos, doc.content.size)));
        editor.view.dispatch(editor.state.tr.setSelection(selection).setMeta("addToHistory", false));
        editor.view.focus();
        const scroller = editor.view.dom.closest(".document-scroller");
        if (scroller instanceof HTMLElement) {
          const box = scroller.getBoundingClientRect();
          const coords = editor.view.coordsAtPos(selection.from);
          scroller.scrollTop += coords.top - box.top - box.height / 2;
        }
      } catch {
        /* Position nicht mehr gültig – Ansicht bleibt, wo sie ist */
      }
      setPendingReveal(null);
    });
    return () => {
      cancelled = true;
    };
  }, [editor, mode, pendingReveal]);
}
