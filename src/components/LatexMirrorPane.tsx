/**
 * LaTeX-Spiegel (F41, geteilte Ansicht): nur lesbarer Code des Dokuments neben der visuellen
 * Ansicht (Monaco, gleiche Darstellung wie die Code-Ansicht). Folgt der Schreibmarke, nimmt
 * ihr aber nie den Fokus. Bearbeitet wird ausschließlich in der Code-Ansicht.
 */
import { useEffect, useRef } from "react";
import { useT } from "../i18n";
import { monaco, registerLatex } from "../monaco/setup";

type Props = {
  value: string;
  theme: "light" | "dark";
  /** Stelle der Schreibmarke im Code (Zeile/Spalte ab 1) */
  cursor: { line: number; column: number } | null;
  /** Wird gerade neu erzeugt (Anzeige „aktualisiere …“) */
  busy: boolean;
  onEditInCode: () => void;
};

export default function LatexMirrorPane({ value, theme, cursor, busy, onEditInCode }: Props) {
  const t = useT();
  const hostRef = useRef<HTMLDivElement>(null);
  const editorRef = useRef<monaco.editor.IStandaloneCodeEditor | null>(null);
  const decorations = useRef<monaco.editor.IEditorDecorationsCollection | null>(null);

  useEffect(() => {
    registerLatex();
    const host = hostRef.current;
    if (!host) return;
    const editor = monaco.editor.create(host, {
      value,
      language: "latex",
      theme: theme === "dark" ? "visutex-dark" : "visutex-light",
      readOnly: true,
      domReadOnly: true,
      automaticLayout: true,
      minimap: { enabled: false },
      wordWrap: "on",
      fontSize: 13,
      lineNumbers: "on",
      scrollBeyondLastLine: false,
      unicodeHighlight: { ambiguousCharacters: false },
      padding: { top: 8 },
      renderLineHighlight: "none",
      fixedOverflowWidgets: true,
    });
    editorRef.current = editor;
    decorations.current = editor.createDecorationsCollection();
    return () => {
      decorations.current?.clear();
      editor.getModel()?.dispose();
      editor.dispose();
      editorRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    const editor = editorRef.current;
    if (editor && editor.getValue() !== value) editor.setValue(value);
  }, [value]);

  useEffect(() => {
    monaco.editor.setTheme(theme === "dark" ? "visutex-dark" : "visutex-light");
  }, [theme]);

  useEffect(() => {
    const editor = editorRef.current;
    const model = editor?.getModel();
    if (!editor || !model || !cursor) return;
    const line = Math.min(Math.max(1, cursor.line), model.getLineCount());
    const column = Math.min(Math.max(1, cursor.column), model.getLineMaxColumn(line));
    // Zeile markieren und ins Bild holen – ohne Fokus (die Schreibmarke bleibt im visuellen Editor)
    decorations.current?.set([
      { range: new monaco.Range(line, 1, line, 1), options: { isWholeLine: true, className: "mirror-cursor-line" } },
      { range: new monaco.Range(line, column, line, column), options: { beforeContentClassName: "mirror-cursor" } },
    ]);
    editor.revealLineInCenterIfOutsideViewport(line);
  }, [cursor, value]);

  return (
    <div className="latex-mirror">
      <div className="latex-mirror-bar">
        <span>{t("Nur Ansicht – zum Bearbeiten in die Code-Ansicht wechseln")}</span>
        {busy && <span className="latex-mirror-busy">{t("aktualisiere …")}</span>}
        <button type="button" className="ribbon-text-button" onClick={onEditInCode}>
          {t("Im Code bearbeiten")}
        </button>
      </div>
      <div className="latex-mirror-editor" ref={hostRef} />
    </div>
  );
}
