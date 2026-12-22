// Befehlstabelle des Menübands (`RibbonActions`). Aus App.tsx ausgelagert; wird wie bisher bei jedem Render neu gebaut.
import type { Dispatch, SetStateAction } from "react";
import type { Editor, JSONContent } from "@tiptap/core";
import { NodeSelection } from "@tiptap/pm/state";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import type { CommandSignature, Snippet } from "../api";
import type { BackstageView } from "../components/Backstage";
import type { ChartInitial } from "../components/ChartDialog";
import type { DataLinks } from "../data/useDataLinks";
import type { CitationTab, CitationValue } from "../components/CitationDialog";
import type { DialogApi } from "../components/Dialogs";
import type { RibbonActions, ViewState, WindowEntry } from "../components/Ribbon";
import { newComment } from "../editor/comments";
import type { FormatPainter } from "../editor/formatPainter";
import { frontmatterKinds, frontmatterTitles, subfigureDefaultPercent } from "../editor/schema";
import type { FrontmatterKind } from "../editor/schema";
import { documentLanguage } from "../latex/languages";
import type { DocumentSettings } from "../latex/settings";
import { setPendingMath } from "../math/mathBridge";
import type { Sketch } from "../sketch/SketchPad";
import { LATEX_TABLE_TEMPLATE, TIKZ_TEMPLATES, labelPattern } from "./documentState";
import type { createInsertForms } from "./insertForms";
import { WINDOW_LABEL } from "./windowContext";

/**
 * Fügt Inhalt an der Schreibmarke ein. Ist ein Block markiert (z. B. der eben eingefügte), kommt der
 * neue Inhalt dahinter, statt den markierten Block zu ersetzen.
 */
function insertContent(editor: Editor | null | undefined, content: JSONContent): void {
  if (!editor) return;
  const { selection } = editor.state;
  const chain = editor.chain().focus();
  if (selection instanceof NodeSelection && selection.node.isBlock) chain.insertContentAt(selection.to, content);
  else chain.insertContent(content);
  chain.run();
}

export type RibbonActionsContext = ReturnType<typeof createInsertForms> & {
  insertDocumentCommand: (signature: CommandSignature) => void;
  editor: Editor | null;
  mode: "visual" | "code";
  settings: DocumentSettings;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  painter: FormatPainter | null;
  setMode: (next: "visual" | "code") => Promise<unknown>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  setSearch: Dispatch<SetStateAction<{ replace: boolean } | null>>;
  setView: Dispatch<SetStateAction<ViewState>>;
  setSketch: Dispatch<SetStateAction<{ initial: Sketch | null; pos: number | null } | null>>;
  setChart: Dispatch<SetStateAction<{ initial: ChartInitial | null; pos: number | null } | null>>;
  dataLinks: DataLinks;
  openLiterature: () => void;
  setCitationDialog: Dispatch<SetStateAction<{ initial: CitationValue | null; pos: number | null; tab?: CitationTab } | null>>;
  setSettingsDialog: Dispatch<SetStateAction<{ section?: string } | null>>;
  updateSettings: (patch: Partial<DocumentSettings>) => void;
  chooseImage: () => Promise<{ latexPath: string; widthPercent: number } | null>;
  ensureBibFile: () => Promise<string | null>;
  chooseBibliography: () => Promise<void>;
  compile: () => Promise<number | null>;
  showInPdf: () => Promise<void>;
  runReview: () => Promise<void>;
  loadHistory: () => Promise<void>;
  saveVersion: () => Promise<void>;
  compareWithFile: () => Promise<void>;
  showSlides: () => void;
  listWindows: () => Promise<WindowEntry[]>;
  openNewWindow: () => Promise<void>;
};

export function createRibbonActions(context: RibbonActionsContext): RibbonActions {
  const {
    editor,
    mode,
    settings,
    dialogs,
    t,
    notify,
    painter,
    setMode,
    setBackstage,
    setSearch,
    setView,
    setSketch,
    setChart,
    dataLinks,
    openLiterature,
    setCitationDialog,
    setSettingsDialog,
    updateSettings,
    chooseImage,
    ensureBibFile,
    chooseBibliography,
    compile,
    showInPdf,
    runReview,
    loadHistory,
    saveVersion,
    compareWithFile,
    showSlides,
    listWindows,
    openNewWindow,
    footnoteForm,
    acronymForm,
    glossaryForm,
    crossReferenceForm,
    sectionBreakForm,
    quantityForm,
    verticalSpaceForm,
    insertEnvironment,
    insertDocumentCommand,
  } = context;
  const actions: RibbonActions = {
    openBackstage: () => setBackstage("home"),
    setMode: (next) => void setMode(next),
    formatPainter: (sticky) => painter?.start(sticky),
    openSearch: (replace) => {
      if (mode === "code") {
        notify(t("In der Code-Ansicht: Strg+F (Suchen) bzw. Strg+H (Ersetzen) im Editor."));
        return;
      }
      setSearch({ replace });
    },
    insertTitlePage: () => {
      if (!editor) return;
      let exists = false;
      editor.state.doc.forEach((node) => {
        if (node.type.name === "titlePage") exists = true;
      });
      if (exists) {
        notify(t("Das Dokument hat bereits eine Titelseite."));
        return;
      }
      editor
        .chain()
        .focus()
        .insertContentAt(0, {
          type: "titlePage",
          attrs: {
            title: settings.metadata.title || documentLanguage(settings.language).labels.title,
            author: settings.metadata.author,
            institution: documentLanguage(settings.language).labels.institution,
            placeDate: new Date().toLocaleDateString(documentLanguage(settings.language).bcp47, { month: "long", year: "numeric" }),
            authorLabel: documentLanguage(settings.language).labels.author,
            supervisorLabel: documentLanguage(settings.language).labels.supervisor,
          },
        })
        .run();
    },
    insertFrontmatter: async () => {
      const values = await dialogs.form({
        title: t("Vorspann- oder Anhangteil"),
        fields: [
          { kind: "select", name: "kind", label: t("Art"), value: "abstract", options: frontmatterKinds.map((kind) => ({ value: kind, label: t(frontmatterTitles[kind]) })) },
          { kind: "checkbox", name: "inToc", label: t("Im Inhaltsverzeichnis aufführen"), value: false },
        ],
      });
      if (!values || !editor) return;
      const kind = String(values.kind) as FrontmatterKind;
      const title = kind === "summary" ? documentLanguage(settings.language).labels.summary : settings.language === "ngerman" || settings.language === "naustrian" || settings.language === "nswissgerman" ? frontmatterTitles[kind] : t(frontmatterTitles[kind]);
      insertContent(editor, { type: "frontmatterBlock", attrs: { kind, title, inToc: Boolean(values.inToc) }, content: [{ type: "paragraph" }] });
    },
    insertPageBreak: () => insertContent(editor, { type: "pageBreak", attrs: { breakType: "page" } }),
    insertSectionBreak: async () => {
      const values = await sectionBreakForm();
      if (!values) return;
      insertContent(editor, { type: "pageBreak", attrs: { breakType: "section", columns: Number(values.columns), orientation: String(values.orientation) } });
    },
    insertTable: async () => {
      const values = await dialogs.form({
        title: t("Tabelle einfügen"),
        fields: [
          { kind: "number", name: "rows", label: t("Zeilen"), value: 3, min: 1, max: 60 },
          { kind: "number", name: "cols", label: t("Spalten"), value: 3, min: 1, max: 20 },
          { kind: "checkbox", name: "header", label: t("Kopfzeile"), value: true },
          { kind: "text", name: "caption", label: t("Beschriftung (optional)"), value: "" },
          { kind: "text", name: "label", label: t("Label (optional)"), value: "", pattern: labelPattern, placeholder: "tab:messwerte" },
        ],
        validate: (input) => (Number(input.rows) < 1 || Number(input.cols) < 1 || Number(input.rows) > 60 || Number(input.cols) > 20 ? t("Zeilen 1–60, Spalten 1–20.") : null),
      });
      if (!values || !editor) return;
      editor.chain().focus().insertTable({ rows: Number(values.rows), cols: Number(values.cols), withHeaderRow: Boolean(values.header) }).run();
      if (values.caption || values.label) editor.chain().updateAttributes("table", { caption: String(values.caption), label: String(values.label) }).run();
    },
    insertLatexTable: () => insertContent(editor, { type: "rawLatexBlock", attrs: { rawLatex: LATEX_TABLE_TEMPLATE } }),
    insertImage: async () => {
      const image = await chooseImage();
      if (image) insertContent(editor, { type: "image", attrs: { ...image, placement: "htbp" } });
    },
    insertSubfigures: () => {
      const item = (letter: string) => ({ latexPath: "", src: null, caption: "", label: `fig:teil-${letter}`, widthPercent: 100, boxPercent: subfigureDefaultPercent(2) });
      insertContent(editor, { type: "subfigures", attrs: { items: [item("a"), item("b")], caption: "", label: "fig:vergleich", placement: "htbp" } });
    },
    insertSvgDrawing: async () => {
      if (!editor) return;
      try {
        const path = await open({ title: t("SVG-Grafik wählen"), multiple: false, filters: [{ name: "SVG", extensions: ["svg", "svgz"] }] });
        if (typeof path !== "string") return;
        const drawing = await api.svgToTikz(path);
        insertContent(editor, { type: "tikzBlock", attrs: { code: drawing.code, options: drawing.options, environment: "tikzpicture" } });
        const widthCm = Math.round(drawing.widthMm / 10);
        notify(drawing.warnings.length ? `${t("SVG eingefügt")} (${widthCm} cm) – ${drawing.warnings.map((warning) => t(warning)).join(" ")}` : `${t("SVG eingefügt")} (${widthCm} cm).`);
      } catch (error) {
        notify(errorText(error), "error");
      }
    },
    insertTikz: (environment) =>
      insertContent(editor, { type: "tikzBlock", attrs: { code: TIKZ_TEMPLATES[environment], environment } }),
    insertChemistry: async () => {
      if (!editor) return;
      const values = await dialogs.form({
        title: t("Chemische Formel"),
        fields: [
          { kind: "text", name: "formula", label: t("Formel oder Reaktion, z. B. H2SO4 oder 2 H2 + O2 -> 2 H2O"), value: "", required: true, autoFocus: true, mono: true },
          { kind: "checkbox", name: "block", label: t("Als eigene Zeile (abgesetzt)"), value: false },
        ],
      });
      if (!values) return;
      // unpaarige Klammern würden das ganze Dokument zerlegen
      const formula = String(values.formula).trim();
      let depth = 0;
      for (const c of formula) depth += c === "{" ? 1 : c === "}" ? -1 : 0;
      if (depth !== 0 || !formula) return notify(t("Die Klammern { } passen nicht zusammen."));
      insertContent(editor, { type: values.block ? "mathBlock" : "inlineMath", attrs: { latex: `\\ce{${formula}}` } });
    },
    insertMath: (inline, template) => {
      if (!editor) return;
      const { from, to, empty } = editor.state.selection;
      const selected = empty ? "" : editor.state.doc.textBetween(from, to, " ");
      const type = inline ? "inlineMath" : "mathBlock";
      // Wie in Word: neue Formel leer (bzw. markierter Text) und sofort zum Bearbeiten geöffnet;
      // eine Vorlage („Häufige Formeln“, Strukturen) fügt das Formelfeld beim Öffnen ein.
      setPendingMath(template ?? null);
      insertContent(editor, { type, attrs: inline ? { latex: selected } : { latex: selected, numbered: true } });
      const doc = editor.state.doc;
      let found = -1;
      doc.nodesBetween(Math.max(0, from - 1), Math.min(doc.content.size, from + 4), (node, pos) => {
        if (found < 0 && node.type.name === type && String(node.attrs.latex ?? "") === selected) found = pos;
        return found < 0;
      });
      if (found >= 0) editor.chain().setNodeSelection(found).run();
    },
    insertLink: async () => {
      if (!editor) return;
      const current = String(editor.getAttributes("link").href ?? "");
      const empty = editor.state.selection.empty;
      const values = await dialogs.form({
        title: t("Hyperlink"),
        fields: [
          { kind: "text", name: "url", label: t("Adresse (URL)"), value: current || "https://", required: true },
          ...(empty && !current ? [{ kind: "text" as const, name: "text", label: t("Anzuzeigender Text"), value: "" }] : []),
        ],
        validate: (input) => {
          try {
            const url = new URL(String(input.url));
            return ["http:", "https:", "mailto:"].includes(url.protocol) ? null : t("Nur http-, https- und mailto-Links sind erlaubt.");
          } catch {
            return t("Ungültige URL.");
          }
        },
      });
      if (!values) return;
      const href = new URL(String(values.url)).href;
      if (empty && !current) {
        const text = String(values.text ?? "").trim() || href;
        insertContent(editor, { type: "text", text, marks: [{ type: "link", attrs: { href } }] });
      } else {
        editor.chain().focus().extendMarkRange("link").setLink({ href }).run();
      }
    },
    insertCrossReference: async () => {
      const value = await crossReferenceForm();
      if (value) insertContent(editor, { type: "crossReference", attrs: value });
    },
    insertFootnote: async () => {
      const values = await footnoteForm();
      if (values) insertContent(editor, { type: "footnote", attrs: { text: String(values.text) } });
    },
    insertAcronym: async () => {
      const value = await acronymForm();
      if (value) insertContent(editor, { type: "acronym", attrs: value });
    },
    insertGlossaryTerm: async () => {
      const value = await glossaryForm();
      if (value) insertContent(editor, { type: "glossaryTerm", attrs: value });
    },
    insertRawLatex: () => insertContent(editor, { type: "rawLatexBlock", attrs: { rawLatex: "" } }),
    insertComment: () => {
      if (!editor) return;
      // nach dem aktuellen Block einfügen (nicht mitten im Absatz – das würde ihn teilen)
      const { $from } = editor.state.selection;
      const pos = $from.depth > 0 ? $from.after(1) : editor.state.selection.to;
      editor.chain().focus().insertContentAt(pos, { type: "rawLatexBlock", attrs: { rawLatex: newComment(t("Kommentar")) } }).run();
    },
    insertQuantity: async () => {
      const value = await quantityForm();
      if (value) insertContent(editor, { type: "quantity", attrs: { command: value.command, value: value.value, value2: value.value2, unit: value.unit } });
    },
    insertVerticalSpace: async () => {
      const values = await verticalSpaceForm();
      if (values) insertContent(editor, { type: "verticalSpace", attrs: { command: String(values.command), size: String(values.size).trim() } });
    },
    insertEnvironment: (kind) => void insertEnvironment(kind),
    insertDocumentCommand: (signature) => void insertDocumentCommand(signature),
    insertMaketitle: async () => {
      if (!editor) return;
      if (!settings.metadata.title) {
        const values = await dialogs.form({
          title: t("Titel (\\maketitle)"),
          fields: [
            { kind: "text", name: "title", label: t("Titel"), value: "", required: true, autoFocus: true },
            { kind: "text", name: "author", label: t("Autor/in"), value: settings.metadata.author },
          ],
        });
        if (!values) return;
        updateSettings({ metadata: { ...settings.metadata, title: String(values.title), author: String(values.author) } });
      }
      insertContent(editor, { type: "maketitle" });
    },
    insertAppendix: () => insertContent(editor, { type: "appendixMarker" }),
    openSketch: () => setSketch({ initial: null, pos: null }),
    openChart: () => setChart({ initial: null, pos: null }),
    insertData: dataLinks.insert,
    manageData: () => dataLinks.setManaging(true),
    refreshData: () => void dataLinks.update(dataLinks.items),
    insertCodeListing: async () => {
      if (!editor) return;
      const inCode = editor.isActive("codeBlock");
      const current = inCode ? editor.getAttributes("codeBlock") : {};
      const values = await dialogs.form({
        title: t("Code-Listing"),
        fields: [
          {
            kind: "select",
            name: "language",
            label: t("Sprache"),
            value: String(current.language ?? "python"),
            options: [
              { value: "", label: t("(keine)") },
              ...["python", "c", "c++", "java", "matlab", "javascript", "bash", "sql", "html", "xml", "vhdl", "verilog", "r", "tex"].map((value) => ({ value, label: value })),
            ],
          },
          { kind: "text", name: "caption", label: t("Beschriftung (optional)"), value: "" },
          {
            kind: "select",
            name: "environment",
            label: t("Umgebung"),
            value: String(current.environment ?? "lstlisting"),
            options: [
              { value: "lstlisting", label: t("lstlisting (mit Hervorhebung)") },
              { value: "verbatim", label: t("verbatim (einfach)") },
            ],
          },
        ],
      });
      if (!values) return;
      const language = String(values.language) || null;
      const caption = String(values.caption).trim().replace(/[{}]/g, "");
      const environment = String(values.environment) === "verbatim" ? null : "lstlisting";
      const listingOptions = environment ? [language ? `language=${language}` : "", caption ? `caption={${caption}}` : ""].filter(Boolean).join(", ") : null;
      if (inCode) editor.chain().focus().updateAttributes("codeBlock", { language, environment, listingOptions }).run();
      else insertContent(editor, { type: "codeBlock", attrs: { language, environment, listingOptions }, content: [{ type: "text", text: "# Code" }] });
    },
    setTableStyle: (style) => {
      if (!editor) return;
      const attrs = editor.getAttributes("table");
      const spec = typeof attrs.columnSpec === "string" ? attrs.columnSpec : null;
      editor
        .chain()
        .focus()
        .updateAttributes("table", {
          tableStyle: style,
          rowRules: null,
          // Gitter: Spalten von VisuTeX (mit Linien); sonst die übernommene Definition ohne |
          columnSpec: style === "grid" ? null : spec?.replace(/\|/g, "") ?? null,
          tableEnvironment: style === "grid" ? null : attrs.tableEnvironment ?? null,
        })
        .run();
    },
    setListFormat: (label) => {
      if (!editor) return;
      const type = editor.isActive("orderedList") ? "orderedList" : editor.isActive("bulletList") ? "bulletList" : null;
      if (!type) {
        notify(t("Bitte zuerst den Cursor in eine Liste setzen."));
        return;
      }
      const options = String(editor.getAttributes(type).listOptions ?? "");
      const rest = options
        .split(",")
        .map((part) => part.trim())
        .filter((part) => part && !part.startsWith("label"));
      const next = label ? [`label=${label}`, ...rest].join(", ") : rest.join(", ");
      editor.chain().focus().updateAttributes(type, { listOptions: next || null }).run();
    },
    insertSnippet: (snippet: Snippet) => {
      if (!editor) return;
      switch (snippet.kind) {
        case "block":
          insertContent(editor, { type: "rawLatexBlock", attrs: { rawLatex: snippet.latex } });
          break;
        case "math":
          insertContent(editor, { type: "mathBlock", attrs: { latex: snippet.latex, numbered: false } });
          break;
        case "inlineMath":
          insertContent(editor, { type: "inlineMath", attrs: { latex: snippet.latex } });
          break;
        case "tikz":
          insertContent(editor, { type: "tikzBlock", attrs: { code: snippet.latex, environment: /to\[/.test(snippet.latex) ? "circuitikz" : "tikzpicture" } });
          break;
        default:
          insertContent(editor, { type: "rawLatexInline", attrs: { latex: snippet.latex } });
      }
    },
    insertDirectory: (kind) => {
      if (kind === "bibliography" && !settings.bibliography.file) void ensureBibFile();
      insertContent(editor, { type: "directoryBlock", attrs: { kind } });
    },
    insertCitation: () => setCitationDialog({ initial: null, pos: null }),
    insertCitationByIdentifier: () => setCitationDialog({ initial: null, pos: null, tab: "doi" }),
    openLiterature,
    chooseBibliography: () => void chooseBibliography(),
    updateSettings,
    openDocumentSettings: (section) => setSettingsDialog({ section }),
    editTableCaption: async () => {
      if (!editor) return;
      const attrs = editor.getAttributes("table");
      const values = await dialogs.form({
        title: t("Tabellenbeschriftung"),
        fields: [
          { kind: "text", name: "caption", label: t("Beschriftung"), value: String(attrs.caption ?? ""), mono: attrs.captionLatex === true },
          { kind: "checkbox", name: "captionLatex", label: t("Beschriftung enthält LaTeX (Formeln, Befehle)"), value: attrs.captionLatex === true },
          { kind: "text", name: "label", label: t("Label"), value: String(attrs.label ?? ""), placeholder: "tab:messwerte" },
          { kind: "checkbox", name: "captionAbove", label: t("Beschriftung über der Tabelle"), value: attrs.captionAbove === true },
          {
            kind: "select",
            name: "placement",
            label: t("Platzierung"),
            value: String(attrs.placement || "htbp"),
            options: [
              { value: "htbp", label: t("Automatisch (Gleitumgebung)") },
              { value: "H", label: t("Genau hier (H)") },
              { value: "h", label: t("Möglichst hier (h)") },
              { value: "t", label: t("Seitenanfang") },
              { value: "b", label: t("Seitenende") },
            ],
          },
        ],
      });
      if (values)
        editor
          .chain()
          .focus()
          .updateAttributes("table", {
            caption: String(values.caption),
            label: String(values.label).trim(),
            captionLatex: values.captionLatex ? true : null,
            captionAbove: values.captionAbove ? true : null,
            placement: String(values.placement),
          })
          .run();
    },
    cropImage: async () => {
      if (!editor) return;
      const position = selectedBlock(editor, "image");
      const [left, bottom, right, top] = String(editor.getAttributes("image").crop ?? "").split(/\s+/).map((part) => Number(part) || 0);
      const field = (name: string, label: string, value: number) => ({ kind: "number" as const, name, label, value, min: 0, max: 500, step: 0.5, unit: "mm" });
      const values = await dialogs.form({
        title: t("Bild zuschneiden"),
        description: t("Schneidet Ränder des Bildes ab (nur im PDF; die Bilddatei bleibt unverändert)."),
        fields: [field("left", t("Links"), left ?? 0), field("bottom", t("Unten"), bottom ?? 0), field("right", t("Rechts"), right ?? 0), field("top", t("Oben"), top ?? 0)],
      });
      if (!values) return;
      const parts = ["left", "bottom", "right", "top"].map((key) => Math.max(0, Number(values[key]) || 0));
      updateBlock(editor, "image", position, { crop: parts.some((part) => part > 0) ? parts.join(" ") : "" });
    },
    editImage: async () => {
      if (!editor) return;
      const attrs = editor.getAttributes("image");
      const position = selectedBlock(editor, "image");
      const values = await dialogs.form({
        title: t("Bild"),
        fields: [
          { kind: "text", name: "caption", label: t("Beschriftung"), value: String(attrs.caption ?? "") },
          { kind: "text", name: "label", label: t("Label"), value: String(attrs.label ?? ""), pattern: labelPattern, placeholder: "fig:aufbau" },
          {
            kind: "select",
            name: "placement",
            label: t("Platzierung"),
            value: String(attrs.placement || "htbp"),
            options: [
              { value: "htbp", label: t("Automatisch (Gleitumgebung)") },
              { value: "H", label: t("Genau hier (H)") },
              { value: "t", label: t("Seitenanfang") },
              { value: "b", label: t("Seitenende") },
              { value: "here", label: t("Ohne Gleitumgebung (zentriert)") },
            ],
          },
          { kind: "number", name: "widthPercent", label: t("Breite"), value: Number(attrs.widthPercent) || 80, min: 5, max: 100, unit: "%" },
          { kind: "text", name: "latexPath", label: t("Datei im Projekt"), value: String(attrs.latexPath ?? ""), mono: true },
        ],
      });
      if (values) {
        updateBlock(editor, "image", position, {
          caption: String(values.caption),
          label: String(values.label),
          placement: String(values.placement),
          widthPercent: Math.min(100, Math.max(5, Number(values.widthPercent))),
          latexPath: String(values.latexPath).replace(/\\/g, "/"),
        });
      }
    },
    replaceImage: async () => {
      if (!editor) return;
      const position = selectedBlock(editor, "image");
      const image = await chooseImage();
      if (image) updateBlock(editor, "image", position, { latexPath: image.latexPath, src: null });
    },
    compile: () => {
      setView((value) => ({ ...value, showPdf: true }));
      void compile();
    },
    showInPdf: () => void showInPdf(),
    openReview: () => void runReview(),
    openHistory: () => void loadHistory(),
    saveVersion: () => void saveVersion(),
    compareWithFile: () => void compareWithFile(),
    openAddons: () => setBackstage("addons"),
    openShortcuts: () => setBackstage("shortcuts"),
    openSlides: showSlides,
    listWindows,
    focusWindow: (label) => void api.windowFocus(label).catch((error) => notify(errorText(error), "error")),
    newWindow: () => void openNewWindow(),
    arrangeWithWindow: (label) => void api.windowsSideBySide(WINDOW_LABEL, label).catch((error) => notify(errorText(error), "error")),
  };
  return actions;
}
