// Einfügen und Bearbeiten: Bilder, Literaturdatei, Zitat, Diagramm, Formulare und Bearbeitungsanfragen aus NodeViews
// (Doppelklick auf Chips). Aus App.tsx ausgelagert; Reihenfolge der Hooks/Effekte unverändert.
import { useCallback, useEffect } from "react";
import type { Dispatch, MutableRefObject, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import type { Analysis } from "../api";
import type { ChartInitial, ChartResult } from "../components/ChartDialog";
import type { CitationTab, CitationValue } from "../components/CitationDialog";
import type { DialogApi } from "../components/Dialogs";
import { environmentArgs } from "../latex/commandForm";
import type { DocumentSettings } from "../latex/settings";
import { getRuntime, setRuntime } from "../state/runtime";
import type { EditRequest } from "../state/runtime";
import type { Sketch } from "../sketch/SketchPad";
import { fileName } from "./documentState";
import type { DocState } from "./documentState";
import { createInsertForms } from "./insertForms";
import { useCommandForms } from "./useCommandForms";

export type NodeEditingContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  docState: DocState | null;
  analysis: Analysis | null;
  customPreamble: string | null;
  settings: DocumentSettings;
  stateRef: { current: { settings: DocumentSettings } };
  updateSettings: (patch: Partial<DocumentSettings>) => void;
  insertImageRef: MutableRefObject<(files: File[]) => Promise<void>>;
  setCitationDialog: Dispatch<SetStateAction<{ initial: CitationValue | null; pos: number | null; tab?: CitationTab } | null>>;
  setSketch: Dispatch<SetStateAction<{ initial: Sketch | null; pos: number | null } | null>>;
  setChart: Dispatch<SetStateAction<{ initial: ChartInitial | null; pos: number | null } | null>>;
  editDataValue: (pos: number) => void;
};

export function useNodeEditing({ editor, dialogs, t, notify, docState, analysis, customPreamble, settings, stateRef, updateSettings, insertImageRef, setCitationDialog, setSketch, setChart, editDataValue }: NodeEditingContext) {
  const projectRoot = docState?.root ?? null;

  const insertImageFiles = useCallback(
    async (files: File[]) => {
      const root = getRuntime().projectRoot;
      if (!editor || !root) return;
      for (const file of files) {
        const dataUrl = await new Promise<string>((resolve, reject) => {
          const reader = new FileReader();
          reader.onload = () => resolve(String(reader.result));
          reader.onerror = () => reject(reader.error);
          reader.readAsDataURL(file);
        });
        try {
          const imported = await api.importImageData(dataUrl, root);
          editor.chain().focus().insertContent({ type: "image", attrs: { latexPath: imported.latexPath, widthPercent: 80 } }).run();
          if (imported.convertedFrom) notify(`${t("Bild wurde nach")} ${imported.latexPath.split(".").pop()?.toUpperCase()} ${t("konvertiert.")}`);
        } catch (error) {
          notify(errorText(error), "error");
        }
      }
    },
    [editor, notify, t],
  );
  insertImageRef.current = insertImageFiles;

  const chooseImage = useCallback(async (): Promise<{ latexPath: string; widthPercent: number } | null> => {
    if (!projectRoot) return null;
    const path = await open({
      title: t("Bild einfügen"),
      multiple: false,
      filters: [{ name: t("Bilder"), extensions: ["png", "jpg", "jpeg", "pdf", "svg", "gif", "webp", "bmp", "tif", "tiff"] }],
    });
    if (!path || Array.isArray(path)) return null;
    try {
      const imported = await api.importImage(path, projectRoot);
      if (imported.convertedFrom) notify(`${imported.convertedFrom.toUpperCase()} ${t("wurde für LaTeX konvertiert:")} ${imported.latexPath}`);
      const widthPercent = imported.width ? Math.max(10, Math.min(100, Math.round((imported.width / 605) * 100))) : 80;
      return { latexPath: imported.latexPath, widthPercent };
    } catch (error) {
      await dialogs.alert(t("Bild einfügen"), errorText(error));
      return null;
    }
  }, [dialogs, notify, projectRoot, t]);

  const nodeAt = (pos: number) => editor?.state.doc.nodeAt(pos) ?? null;
  const setNodeAttrs = (pos: number, attrs: Record<string, unknown>) => {
    if (!editor) return;
    const node = editor.state.doc.nodeAt(pos);
    if (!node) return;
    editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...attrs }));
    editor.commands.focus();
  };

  const { footnoteForm, acronymForm, glossaryForm, crossReferenceForm, sectionBreakForm, quantityForm, verticalSpaceForm, insertEnvironment } = createInsertForms({
    editor,
    dialogs,
    t,
    analysis,
    customPreamble,
    settings,
  });

  const ensureBibFile = useCallback(async (): Promise<string | null> => {
    const current = stateRef.current.settings.bibliography.file;
    if (current) return current;
    const values = await dialogs.form({
      title: t("Literaturdatei"),
      description: t("Für Zitate wird eine BibTeX-Datei im Projektordner verwendet."),
      fields: [{ kind: "text", name: "file", label: t("Dateiname"), value: "literatur.bib", pattern: /^[A-Za-z0-9_\-/]+\.bib$/, patternMessage: t("Bitte einen Dateinamen mit Endung .bib angeben.") }],
    });
    if (!values) return null;
    const file = String(values.file);
    updateSettings({ bibliography: { ...stateRef.current.settings.bibliography, file } });
    return file;
  }, [dialogs, t, updateSettings]);

  const chooseBibliography = useCallback(async () => {
    if (!projectRoot) return;
    const path = await open({ title: t("Literaturdatei wählen"), multiple: false, filters: [{ name: "BibTeX", extensions: ["bib"] }] });
    if (!path || Array.isArray(path)) return;
    const normalizedRoot = projectRoot.replace(/\\/g, "/").replace(/\/$/, "").toLowerCase();
    const normalizedPath = path.replace(/\\/g, "/");
    let relative = normalizedPath.toLowerCase().startsWith(`${normalizedRoot}/`) ? normalizedPath.slice(normalizedRoot.length + 1) : null;
    if (!relative) {
      // Datei liegt außerhalb des Projekts: Einträge in eine Projekt-.bib gleichen Namens übernehmen.
      relative = fileName(path).replace(/[^A-Za-z0-9_.-]/g, "-");
      try {
        const text = await api.readTextFile(path);
        const merged = await api.addBibEntries(projectRoot, relative, text);
        notify(`${merged.added.length} ${t("Einträge in den Projektordner übernommen:")} ${relative}`);
      } catch (error) {
        await dialogs.alert(t("Literaturdatei"), errorText(error));
        return;
      }
    }
    updateSettings({ bibliography: { ...stateRef.current.settings.bibliography, file: relative } });
  }, [dialogs, notify, projectRoot, t, updateSettings]);

  const insertCitationValue = (value: CitationValue, pos: number | null) => {
    if (!editor) return;
    const attrs = { keys: value.keys, prenote: value.prenote, postnote: value.postnote, command: value.command };
    if (pos !== null) setNodeAttrs(pos, attrs);
    else editor.chain().focus().insertContent({ type: "citation", attrs }).run();
  };

  /** Diagramm als TikZ-Block einfügen bzw. den Block an `pos` ersetzen (Vorschau folgt automatisch). */
  const insertChart = (result: ChartResult, pos: number | null) => {
    if (!editor) return;
    const previewCode = result.preview ? `tikzpicture||${result.code}` : "";
    const attrs = { code: result.code, environment: "tikzpicture", options: "", caption: result.caption, label: result.label, preview: result.preview, previewCode };
    const node = pos !== null ? editor.state.doc.nodeAt(pos) : null;
    if (pos !== null && node?.type.name === "tikzBlock") {
      editor.view.dispatch(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...attrs }));
    } else {
      editor.chain().focus().insertContent({ type: "tikzBlock", attrs }).run();
    }
    notify(pos !== null ? t("Diagramm aktualisiert.") : t("Diagramm eingefügt."));
  };

  // Argumente unbekannter Befehle/Umgebungen (R4)
  const { commandDialog, documentCommands, openCommandForNode, insertDocumentCommand } = useCommandForms({ editor, t, notify, analysis, customPreamble, settings });

  // Bearbeitungsanfragen aus NodeViews (Doppelklick auf Chips)
  const editNode = useCallback(
    async (request: EditRequest) => {
      if (!editor || request.type === "insertImage") return;
      const pos = request.pos;
      const node = nodeAt(pos);
      if (!node) return;
      const attrs = node.attrs as Record<string, unknown>;
      switch (request.type) {
        case "citation":
          setCitationDialog({
            initial: { keys: String(attrs.keys ?? ""), prenote: String(attrs.prenote ?? ""), postnote: String(attrs.postnote ?? ""), command: (attrs.command as CitationValue["command"]) || "cite" },
            pos,
          });
          break;
        case "footnote": {
          const values = await footnoteForm(String(attrs.text ?? ""));
          if (values) setNodeAttrs(pos, { text: String(values.text) });
          break;
        }
        case "acronym": {
          const value = await acronymForm({ key: String(attrs.key ?? ""), short: String(attrs.short ?? ""), long: String(attrs.long ?? ""), command: String(attrs.command ?? "ac") });
          if (value) setNodeAttrs(pos, value);
          break;
        }
        case "glossaryTerm": {
          const value = await glossaryForm({ key: String(attrs.key ?? ""), name: String(attrs.name ?? ""), description: String(attrs.description ?? ""), command: String(attrs.command ?? "gls"), symbol: attrs.symbol === true });
          if (value) setNodeAttrs(pos, value);
          break;
        }
        case "crossReference": {
          const value = await crossReferenceForm({ label: String(attrs.label ?? ""), kind: String(attrs.kind ?? "ref") });
          if (value) setNodeAttrs(pos, value);
          break;
        }
        case "rawLatexInline": {
          const asCode = async (draft?: string) => {
            const current = nodeAt(pos);
            const values = await dialogs.form({ title: t("LaTeX im Text"), fields: [{ kind: "text", name: "latex", label: "LaTeX", value: draft ?? String(current?.attrs.latex ?? attrs.latex ?? ""), mono: true, required: true }] });
            if (values) setNodeAttrs(pos, { latex: String(values.latex) });
          };
          // Felder für die Argumente (R4); nicht zerlegbar → Code-Dialog
          if (!(await openCommandForNode(pos, asCode))) await asCode();
          break;
        }
        case "pageBreak": {
          if (attrs.breakType !== "section") return;
          const values = await sectionBreakForm({ columns: Number(attrs.columns) || 1, orientation: String(attrs.orientation ?? "keep") });
          if (values) setNodeAttrs(pos, { columns: Number(values.columns), orientation: String(values.orientation) });
          break;
        }
        case "dataValue":
          editDataValue(pos);
          break;
        case "quantity": {
          const value = await quantityForm(attrs);
          if (value) setNodeAttrs(pos, { command: value.command, value: value.value, value2: value.value2, unit: value.unit });
          break;
        }
        case "verticalSpace": {
          const values = await verticalSpaceForm(attrs);
          if (values) setNodeAttrs(pos, { command: String(values.command), size: String(values.size).trim() });
          break;
        }
        case "sketch": {
          const model = await api.sketchFromCode(String(attrs.code ?? "")).catch(() => null);
          setSketch({ initial: model, pos });
          break;
        }
        case "chart": {
          const model = await api.chartFromCode(String(attrs.code ?? "")).catch(() => null);
          setChart({ initial: { chart: model, caption: String(attrs.caption ?? ""), label: String(attrs.label ?? "") }, pos });
          break;
        }
        case "environmentBlock": {
          const asCode = async (draft?: string) => {
            const current = nodeAt(pos);
            const currentAttrs = (current?.attrs ?? attrs) as Record<string, unknown>;
            const draftArgs = draft === undefined ? String(currentAttrs.args ?? "") : environmentArgs(draft, String(currentAttrs.name ?? ""));
            const values = await dialogs.form({
              title: t("Umgebung"),
              fields: [
                { kind: "text", name: "name", label: t("Name"), value: String(currentAttrs.name ?? ""), required: true, pattern: /^[A-Za-z]+\*?$/, patternMessage: t("Nur Buchstaben (optional *)") },
                { kind: "text", name: "args", label: t("Argumente/Optionen"), value: draftArgs, mono: true, multiline: true },
                { kind: "checkbox", name: "remove", label: t("Umgebung entfernen (Inhalt behalten)"), value: false },
              ],
            });
            if (!values) return;
            if (values.remove) {
              const latest = nodeAt(pos);
              if (latest) editor.view.dispatch(editor.state.tr.replaceWith(pos, pos + latest.nodeSize, latest.content));
            } else {
              setNodeAttrs(pos, { name: String(values.name), args: String(values.args).trim() });
            }
          };
          // Felder für die Argumente (R4); ohne Argumente/nicht zerlegbar → Code-Dialog
          if (!(await openCommandForNode(pos, asCode))) await asCode();
          break;
        }
        default:
          break;
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [editor, analysis, dialogs, t, openCommandForNode],
  );
  useEffect(() => {
    setRuntime({ editNode: (request) => void editNode(request), chooseImage });
  }, [editNode, chooseImage]);

  return {
    projectRoot,
    chooseImage,
    footnoteForm,
    acronymForm,
    glossaryForm,
    crossReferenceForm,
    sectionBreakForm,
    quantityForm,
    verticalSpaceForm,
    insertEnvironment,
    ensureBibFile,
    chooseBibliography,
    insertCitationValue,
    insertChart,
    commandDialog,
    documentCommands,
    insertDocumentCommand,
  };
}
