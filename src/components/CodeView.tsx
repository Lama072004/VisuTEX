/** LaTeX-Code-Ansicht (Monaco, lokal) mit Fehlermarkern aus dem Kompilierlog. */
import { useEffect, useRef, type MutableRefObject } from "react";
import type { TexMessage } from "../api";
import { explain } from "../latex/texErrors";
import { useT } from "../i18n";
import { monaco, registerLatex } from "../monaco/setup";
import { ValueEcho } from "../monaco/valueEcho";

/** Schreibmarke und sichtbarer Ausschnitt – für den Cursor-Sync beim Ansichtswechsel */
export type CodeAnchor = { line: number; column: number; cursorVisible: boolean; topLine: number };
/** Bearbeitung in UTF-16-Versätzen des Modelltexts (Add-ons, `src/addons/hostBridge.ts`). */
export type CodeEdit = { from: number; to: number; text: string };
export type CodeViewHandle = {
  anchor: () => CodeAnchor | null;
  /** Aktueller Text (synchron, auch vor dem nächsten Rendern) */
  getValue: () => string;
  /** Bearbeitungen als genau ein Undo-Schritt; `false`, wenn kein Modell da ist */
  applyEdits: (edits: CodeEdit[]) => boolean;
  /** Auswahl als Versätze (from ≤ to) */
  getSelection: () => { from: number; to: number };
  /** Auswahl setzen und hinscrollen */
  setSelection: (from: number, to: number) => void;
};

type Props = {
  value: string;
  onChange: (value: string) => void;
  theme: "light" | "dark";
  messages: TexMessage[];
  /** Zeile (und Spalte, sonst 1) zentrieren und dort die Schreibmarke setzen */
  reveal: { line: number; column?: number; token: number } | null;
  handleRef?: MutableRefObject<CodeViewHandle | null>;
  onCompile: () => void;
  onSave: () => void;
  /** Zeile des Cursors (für „Im PDF zeigen“) */
  onCursorLine?: (line: number) => void;
};

export default function CodeView({ value, onChange, theme, messages, reveal, handleRef, onCompile, onSave, onCursorLine }: Props) {
  const t = useT();
  const hostRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const echo = useRef(new ValueEcho());
  const callbacks = useRef({ onChange, onCompile, onSave, onCursorLine });
  callbacks.current = { onChange, onCompile, onSave, onCursorLine };

  useEffect(() => {
    registerLatex();
    const host = hostRef.current;
    if (!host) return;
    const editor = monaco.editor.create(host, {
      value,
      language: "latex",
      theme: theme === "dark" ? "visutex-dark" : "visutex-light",
      automaticLayout: true,
      minimap: { enabled: false },
      wordWrap: "on",
      fontSize: 14,
      lineNumbers: "on",
      renderWhitespace: "selection",
      scrollBeyondLastLine: false,
      tabSize: 2,
      unicodeHighlight: { ambiguousCharacters: false },
      padding: { top: 12 },
      fixedOverflowWidgets: true,
    });
    editorRef.current = editor;
    if (handleRef) {
      handleRef.current = {
        anchor: () => {
          const position = editor.getPosition();
          const range = editor.getVisibleRanges()[0];
          if (!position) return null;
          const topLine = range?.startLineNumber ?? position.lineNumber;
          const bottom = range?.endLineNumber ?? position.lineNumber;
          return {
            line: position.lineNumber,
            column: position.column,
            cursorVisible: position.lineNumber >= topLine && position.lineNumber <= bottom,
            topLine,
          };
        },
        getValue: () => editor.getValue(),
        applyEdits: (edits) => {
          const model = editor.getModel();
          if (!model) return false;
          editor.pushUndoStop();
          editor.executeEdits(
            "visutex-addon",
            edits.map((edit) => ({
              range: monaco.Range.fromPositions(model.getPositionAt(edit.from), model.getPositionAt(edit.to)),
              text: edit.text,
              forceMoveMarkers: true,
            })),
          );
          editor.pushUndoStop();
          return true;
        },
        getSelection: () => {
          const model = editor.getModel();
          const selection = editor.getSelection();
          if (!model || !selection) return { from: 0, to: 0 };
          const from = model.getOffsetAt(selection.getStartPosition());
          const to = model.getOffsetAt(selection.getEndPosition());
          return { from, to };
        },
        setSelection: (from, to) => {
          const model = editor.getModel();
          if (!model) return;
          const start = model.getPositionAt(from);
          const end = model.getPositionAt(to);
          editor.setSelection(monaco.Range.fromPositions(start, end));
          editor.revealPositionInCenterIfOutsideViewport(start);
          editor.focus();
        },
      };
    }
    const subscription = editor.onDidChangeModelContent(() => {
      const text = editor.getValue();
      echo.current.report(text);
      callbacks.current.onChange(text);
    });
    const cursor = editor.onDidChangeCursorPosition((event) => callbacks.current.onCursorLine?.(event.position.lineNumber));
    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => callbacks.current.onCompile());
    editor.addCommand(monaco.KeyCode.F5, () => callbacks.current.onCompile());
    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => callbacks.current.onSave());
    editor.focus();
    return () => {
      subscription.dispose();
      cursor.dispose();
      editor.getModel()?.dispose();
      editor.dispose();
      editorRef.current = null;
      if (handleRef) handleRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const editor = editorRef.current;
    if (editor && echo.current.isForeign(value, editor.getValue())) {
      const model = editor.getModel();
      if (model) {
        editor.pushUndoStop();
        model.pushEditOperations([], [{ range: model.getFullModelRange(), text: value }], () => null);
        editor.pushUndoStop();
      }
    }
  }, [value]);

  useEffect(() => {
    monaco.editor.setTheme(theme === "dark" ? "visutex-dark" : "visutex-light");
  }, [theme]);

  useEffect(() => {
    const model = editorRef.current?.getModel();
    if (!model) return;
    const lineCount = model.getLineCount();
    monaco.editor.setModelMarkers(
      model,
      "tex",
      messages
        // Meldungen aus Paketen/Fremddateien gehören nicht zu einer Zeile dieses Dokuments
        .filter((message) => message.line !== null && message.line >= 1 && message.line <= lineCount && !message.file)
        .map((message) => {
          const line = message.line as number;
          const maxColumn = model.getLineMaxColumn(line);
          const text = explain(message, t);
          // Mit Spalte: ab der Stelle bis zum Ende des Wortes bzw. Befehls
          let startColumn = 1;
          let endColumn = maxColumn;
          if (message.column && message.column >= 1 && message.column < maxColumn) {
            startColumn = message.column;
            const word = model.getWordAtPosition({ lineNumber: line, column: startColumn });
            const lineText = model.getLineContent(line);
            const command = /^\\[A-Za-z@]+\*?/.exec(lineText.slice(startColumn - 1));
            endColumn = command ? startColumn + command[0].length : word && word.endColumn > startColumn ? word.endColumn : Math.min(maxColumn, startColumn + 1);
          }
          return {
            severity: message.severity === "error" ? monaco.MarkerSeverity.Error : monaco.MarkerSeverity.Warning,
            message: text.known ? `${text.title} – ${message.message}` : message.message,
            startLineNumber: line,
            endLineNumber: line,
            startColumn,
            endColumn,
          };
        }),
    );
    // nur bei neuen Meldungen (Kompilieren) – nicht bei jedem Tastendruck; Monaco verschiebt Markierungen selbst
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [messages]);

  useEffect(() => {
    const editor = editorRef.current;
    if (!editor || !reveal) return;
    const position = { lineNumber: reveal.line, column: reveal.column ?? 1 };
    editor.setPosition(position);
    editor.revealPositionInCenter(position);
    editor.focus();
  }, [reveal]);

  return <div className="code-view" ref={hostRef} />;
}
