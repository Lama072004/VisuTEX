// Tastenkürzel: Befehle ausführen (`createShortcutRunner`, auch für Schnellzugriff und Befehlspalette F42) und der
// globale Tasten-Listener in der Capture-Phase (`useGlobalShortcuts`). Aus App.tsx ausgelagert.
import { useEffect, useMemo, useRef } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { isTauri } from "../api";
import type { BackstageView } from "../components/Backstage";
import type { RibbonActions, ViewState } from "../components/Ribbon";
import { EDITOR_NATIVE_COMBOS, SHORTCUT_COMMANDS, comboFromEvent, resolveBindings } from "../shortcuts/shortcuts";
import type { ShortcutCommand, ShortcutOverrides } from "../shortcuts/shortcuts";

const NO_COMMANDS: ShortcutCommand[] = [];

export type ShortcutRunnerContext = {
  editor: Editor | null;
  actions: RibbonActions;
  stateRef: { current: { mode: "visual" | "code" } };
  saveRef: { current: () => Promise<boolean> };
  setView: Dispatch<SetStateAction<ViewState>>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  setShareOpen: Dispatch<SetStateAction<boolean>>;
  setPaletteOpen: Dispatch<SetStateAction<boolean>>;
  setSearch: Dispatch<SetStateAction<{ replace: boolean } | null>>;
  setMode: (next: "visual" | "code") => Promise<unknown>;
  openDocument: () => Promise<void>;
  saveAs: () => Promise<boolean>;
  exportTex: () => Promise<void>;
  exportPdf: () => Promise<void>;
  showInPdf: () => Promise<void>;
  openNewWindow: () => Promise<void>;
  cycleWindow: (step: 1 | -1) => Promise<void>;
  /** Befehl eines Add-ons (`addon:<id>:<befehl>`) ausführen; `false`, wenn es ihn nicht gibt */
  runAddonCommand?: (key: string) => boolean;
  /** Änderungen nachverfolgen ein/aus (R2.1) */
  toggleTrackChanges?: () => void;
};

export function createShortcutRunner(context: ShortcutRunnerContext): (id: string) => boolean {
  const { editor, actions, stateRef, saveRef, setView, setBackstage, setShareOpen, setPaletteOpen, setSearch, setMode, openDocument, saveAs, exportTex, exportPdf, showInPdf, openNewWindow, cycleWindow, runAddonCommand, toggleTrackChanges } = context;
  /** Führt einen Befehl aus; `false`, wenn er im aktuellen Zustand nicht anwendbar ist. */
  const runShortcut = (id: string): boolean => {
    const zoom = (delta: number | null) =>
      setView((value) => ({ ...value, zoom: delta === null ? 100 : Math.min(200, Math.max(50, value.zoom + delta)) }));
    if (id.startsWith("addon:")) return runAddonCommand?.(id) ?? false;
    switch (id) {
      case "file.new": setBackstage("home"); return true;
      case "file.open": void openDocument(); return true;
      case "file.save": void saveRef.current(); return true;
      case "file.saveAs": void saveAs(); return true;
      case "file.share": setShareOpen(true); return true;
      case "file.exportTex": void exportTex(); return true;
      case "file.exportPdf": void exportPdf(); return true;
      case "file.compile": actions.compile(); return true;
      case "file.options": setBackstage("options"); return true;
      case "file.shortcuts": setBackstage("shortcuts"); return true;
      case "view.palette": setPaletteOpen(true); return true;
      case "view.toggleCode": void setMode(stateRef.current.mode === "visual" ? "code" : "visual"); return true;
      case "view.togglePdf": setView((value) => ({ ...value, showPdf: !value.showPdf })); return true;
      case "view.showInPdf": void showInPdf(); return true;
      case "view.toggleOutline": setView((value) => ({ ...value, showOutline: !value.showOutline })); return true;
      case "view.togglePaged": setView((value) => ({ ...value, paged: !value.paged })); return true;
      case "view.focus": setView((value) => ({ ...value, focus: !value.focus })); return true;
      case "view.toggleRuler": setView((value) => ({ ...value, showRuler: !value.showRuler })); return true;
      case "view.formattingMarks": setView((value) => ({ ...value, showMarks: !value.showMarks })); return true;
      case "view.zoomIn": zoom(10); return true;
      case "view.zoomOut": zoom(-10); return true;
      case "window.new": void openNewWindow(); return isTauri;
      case "window.next": void cycleWindow(1); return isTauri;
      case "window.previous": void cycleWindow(-1); return isTauri;
      case "view.zoomReset": zoom(null); return true;
      case "view.slides": actions.openSlides(); return true;
    }
    if (id.startsWith("slides.")) return false; // im Folien-Editor selbst behandelt
    if (stateRef.current.mode !== "visual" || !editor) return false;
    const chain = () => editor.chain().focus();
    switch (id) {
      case "edit.undo": return chain().undo().run();
      case "edit.redo": return chain().redo().run();
      case "edit.find": setSearch({ replace: false }); return true;
      case "edit.replace": setSearch({ replace: true }); return true;
      case "edit.formatPainter": actions.formatPainter(false); return true;
      case "review.trackChanges": toggleTrackChanges?.(); return Boolean(toggleTrackChanges);
      case "format.bold": return chain().toggleBold().run();
      case "format.italic": return chain().toggleItalic().run();
      case "format.underline": return chain().toggleUnderline().run();
      case "format.strike": return chain().toggleStrike().run();
      case "format.subscript": return chain().toggleSubscript().run();
      case "format.superscript": return chain().toggleSuperscript().run();
      case "format.code": return chain().toggleCode().run();
      case "format.clear": return chain().unsetAllMarks().run();
      case "paragraph.normal": return chain().setParagraph().run();
      case "paragraph.heading1": return chain().toggleHeading({ level: 1 }).run();
      case "paragraph.heading2": return chain().toggleHeading({ level: 2 }).run();
      case "paragraph.heading3": return chain().toggleHeading({ level: 3 }).run();
      case "paragraph.alignLeft": return chain().setTextAlign("left").run();
      case "paragraph.alignCenter": return chain().setTextAlign("center").run();
      case "paragraph.alignRight": return chain().setTextAlign("right").run();
      case "paragraph.alignJustify": return chain().setTextAlign("justify").run();
      case "paragraph.bulletList": return chain().toggleBulletList().run();
      case "paragraph.orderedList": return chain().toggleOrderedList().run();
      case "paragraph.quote": return chain().toggleBlockquote().run();
      case "paragraph.codeBlock": return chain().toggleCodeBlock().run();
      case "insert.pageBreak": actions.insertPageBreak(); return true;
      case "insert.inlineMath": actions.insertMath(true); return true;
      case "insert.blockMath": actions.insertMath(false); return true;
      case "insert.link": actions.insertLink(); return true;
      case "insert.footnote": actions.insertFootnote(); return true;
      case "insert.citation": actions.insertCitation(); return true;
      case "insert.crossReference": actions.insertCrossReference(); return true;
      case "insert.table": actions.insertTable(); return true;
      case "insert.image": actions.insertImage(); return true;
      case "insert.sketch": actions.openSketch(); return true;
      case "insert.rawLatex": actions.insertRawLatex(); return true;
      case "insert.quantity": actions.insertQuantity(); return true;
      case "insert.codeListing": actions.insertCodeListing(); return true;
    }
    return false;
  };
  return runShortcut;
}

/** Globaler Tasten-Listener (Capture-Phase) für die frei belegbaren Kürzel. */
export function useGlobalShortcuts(shortcuts: ShortcutOverrides, editor: Editor | null, runShortcut: (id: string) => boolean, extra: ShortcutCommand[] = NO_COMMANDS) {
  const bindings = useMemo(() => resolveBindings(shortcuts, extra), [shortcuts, extra]);
  const runShortcutRef = useRef(runShortcut);
  runShortcutRef.current = runShortcut;
  useEffect(() => {
    const scopes = new Map([...SHORTCUT_COMMANDS, ...extra].map((command) => [command.id, command.scope]));
    // Capture-Phase: vor ProseMirror/Monaco, damit umbelegte Standardkürzel nicht doppelt wirken.
    const listener = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) return;
      // Offene Dialoge, Datei-Bereich, Skizze und Folien-Editor behandeln Tasten selbst.
      if (document.querySelector('[role="dialog"]')) return;
      const combo = comboFromEvent(event);
      if (!combo) return;
      const target = event.target instanceof Element ? event.target : null;
      const inMainEditor = Boolean(target && editor && editor.view.dom.contains(target));
      // Formelfelder (MathLive) haben eigene Tasten (Strg+Z, Pfeile …)
      const inField = Boolean(target?.closest("input, textarea, select, .monaco-editor, math-field"));
      const editorContext = !inField && (inMainEditor || !target || target === document.body || Boolean(target.closest(".ribbon, .statusbar")));
      const id = bindings.get(combo);
      if (id && (scopes.get(id) === "global" || editorContext)) {
        if (runShortcutRef.current(id)) {
          event.preventDefault();
          event.stopPropagation();
        }
        return;
      }
      // Nicht (mehr) belegte Standardkürzel des Editors abfangen.
      if (!id && inMainEditor && !inField && EDITOR_NATIVE_COMBOS.includes(combo)) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("keydown", listener, true);
    return () => window.removeEventListener("keydown", listener, true);
  }, [bindings, editor, extra]);
}
