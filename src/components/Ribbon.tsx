/**
 * Vereinfachtes Menüband (ohne Drag&Drop-Anpassungsmodus): feste Tabs,
 * kontextuelle Tabs für Tabelle und Bild, Add-on-Tab, Überlaufmenü „Weitere“.
 * Bausteine in `RibbonParts.tsx`, Kurzbeschreibungen (`tip`) in `commandHints.ts`.
 * Aktivzustände über `useEditorState` (aktualisieren auch bei Cursorbewegung).
 */
import type { Editor } from "@tiptap/core";
import { useEditorState } from "@tiptap/react";
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { TrackChangesUi } from "../workspace/useTrackChanges";
import {
  AlignCenter,
  AlignJustify,
  AlignLeft,
  AlignRight,
  AppWindow,
  ArrowDownToLine,
  ArrowLeftToLine,
  ArrowRightToLine,
  ArrowUpToLine,
  Asterisk,
  Baseline,
  Bold,
  BookA,
  BookOpen,
  BookPlus,
  BookText,
  BookmarkPlus,
  Braces,
  Captions,
  ChartColumn,
  CheckCheck,
  ChevronLeft,
  ChevronRight,
  CircleX,
  CircuitBoard,
  ClipboardCheck,
  Code2,
  Columns2,
  Columns3,
  Crop,
  Eraser,
  Eye,
  FileCode,
  FileDiff,
  FilePen,
  FilePenLine,
  FileSpreadsheet,
  FileText,
  FlaskConical,
  Frame,
  Gauge,
  Grid2x2,
  Hash,
  Heading,
  Highlighter,
  History,
  House,
  Image,
  ImagePlus,
  Images,
  IndentDecrease,
  IndentIncrease,
  Italic,
  Keyboard,
  LayoutTemplate,
  Library,
  Link2,
  List,
  ListOrdered,
  ListTree,
  LocateFixed,
  Maximize2,
  MessageSquare,
  Monitor,
  Omega,
  PaintBucket,
  Paintbrush,
  PanelLeft,
  PanelRight,
  PanelTop,
  PanelsTopLeft,
  Paperclip,
  PenTool,
  PencilRuler,
  Pilcrow,
  Play,
  Plus,
  Presentation,
  Puzzle,
  Quote,
  Radical,
  RectangleHorizontal,
  RectangleVertical,
  RefreshCw,
  Replace,
  RotateCcw,
  RotateCw,
  Ruler,
  Scaling,
  ScanSearch,
  ScrollText,
  Search,
  SeparatorHorizontal,
  Settings,
  Sigma,
  Signpost,
  SpellCheck2,
  Square,
  SquareDashed,
  SquareFunction,
  SquarePlus,
  SquareSplitVertical,
  SquareTerminal,
  Strikethrough,
  Subscript,
  Superscript,
  Table2,
  TableCellsMerge,
  TableCellsSplit,
  TableProperties,
  Trash2,
  Type,
  Underline,
  UnfoldVertical,
  WholeWord,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import type { DocumentSettings } from "../latex/settings";
import type { CommandSignature, InstalledAddon, RibbonEntry, Snippet, WindowDoc } from "../api";
import { AddonIcon } from "./AddonIcon";
import { Button, ColorGrid, Dropdown, MenuItem, RibbonGroups, RibbonNumber, RibbonTabs, Row, Stack, keepEllipsis } from "./RibbonParts";
import type { RibbonGroupSpec, RibbonTabSpec, RibbonTone } from "./RibbonParts";
import { groupCommands, inPlace } from "../addons/addonCommands";
import { useAddonCommandsContext } from "../addons/useAddonCommands";
import { useT } from "../i18n";
import { DOCUMENT_LANGUAGES } from "../latex/languages";
import { useMathRibbonGroups } from "../math/MathRibbon";

export type RibbonActions = {
  openBackstage: () => void;
  setMode: (mode: "visual" | "code") => void;
  formatPainter: (sticky: boolean) => void;
  openSearch: (replace: boolean) => void;
  insertTitlePage: () => void;
  insertFrontmatter: () => void;
  insertPageBreak: () => void;
  insertSectionBreak: () => void;
  insertTable: () => void;
  insertLatexTable: () => void;
  insertImage: () => void;
  insertSubfigures: () => void;
  insertTikz: (environment: "tikzpicture" | "circuitikz") => void;
  /** Neue Formel (leer, sofort zum Bearbeiten geöffnet; optional mit Vorlage) */
  insertChemistry: () => void;
  insertMath: (inline: boolean, template?: string) => void;
  insertLink: () => void;
  insertCrossReference: () => void;
  insertFootnote: () => void;
  insertAcronym: () => void;
  insertGlossaryTerm: () => void;
  insertRawLatex: () => void;
  insertComment: () => void;
  insertQuantity: () => void;
  insertVerticalSpace: () => void;
  insertEnvironment: (kind: "box" | "columns" | "abstract" | "center" | "minipage" | "custom") => void;
  /** Eigener Befehl/eigene Umgebung aus der Präambel (R4): Dialog mit leeren Feldern, dann einfügen */
  insertDocumentCommand: (signature: CommandSignature) => void;
  insertMaketitle: () => void;
  insertAppendix: () => void;
  openSketch: () => void;
  openChart: () => void;
  insertData: () => void;
  manageData: () => void;
  refreshData: () => void;
  insertCodeListing: () => void;
  setTableStyle: (style: "grid" | "booktabs" | "plain") => void;
  /** enumitem-Marke, z. B. `\alph*)`; null = Standard */
  setListFormat: (label: string | null) => void;
  insertSnippet: (snippet: Snippet) => void;
  insertDirectory: (kind: "contents" | "figures" | "tables" | "acronyms" | "glossary" | "symbols" | "bibliography") => void;
  insertCitation: () => void;
  chooseBibliography: () => void;
  updateSettings: (patch: Partial<DocumentSettings>) => void;
  openDocumentSettings: (section?: string) => void;
  editTableCaption: () => void;
  editImage: () => void;
  insertSvgDrawing: () => void;
  cropImage: () => void;
  replaceImage: () => void;
  compile: () => void;
  /** Cursorstelle im PDF zeigen (SyncTeX) */
  showInPdf: () => void;
  /** Abgabe-Check öffnen bzw. aktualisieren */
  openReview: () => void;
  openHistory: () => void;
  saveVersion: () => void;
  compareWithFile: () => void;
  /** Zitat-Dialog mit DOI/ISBN-Suche */
  insertCitationByIdentifier: () => void;
  openLiterature: () => void;
  openAddons: () => void;
  openShortcuts: () => void;
  openSlides: () => void;
  /** Fenster (F41): offene Dokumentfenster (`current` = dieses) */
  listWindows: () => Promise<WindowEntry[]>;
  focusWindow: (label: string) => void;
  newWindow: () => void;
  /** Dieses und das gewählte Fenster je auf eine Bildschirmhälfte */
  arrangeWithWindow: (label: string) => void;
};

export type WindowEntry = WindowDoc & { current: boolean };

export type ViewState = {
  zoom: number;
  paged: boolean;
  showPdf: boolean;
  showOutline: boolean;
  showRuler: boolean;
  /** Formatierungszeichen (¶, ·, ↵) wie „Alle anzeigen“ in Word */
  showMarks: boolean;
  compiling: boolean;
  /** Fokus-Modus: nur das Dokument */
  focus?: boolean;
};

type Props = {
  /** Dokument enthält verknüpfte Daten */
  hasDataLinks: boolean;
  /** Rechtschreibprüfung (System-Wörterbücher) */
  spelling: { enabled: boolean; available: boolean; toggle: () => void; addDictionary: () => void };
  editor: Editor | null;
  mode: "visual" | "code";
  actions: RibbonActions;
  settings: DocumentSettings;
  view: ViewState;
  onViewChange: (patch: Partial<ViewState>) => void;
  addons: InstalledAddon[];
  availableFonts: string[];
  formatPainterActive: boolean;
  /** Eigene Befehle/Umgebungen des Dokuments (leer: Gruppe „Dokumentbefehle“ entfällt) */
  documentCommands: CommandSignature[];
  /** Änderungen nachverfolgen (Registerkarte Überprüfen) */
  trackChanges?: TrackChangesUi;
  /** PDF-Notizen eines kommentierten PDFs als Kommentare übernehmen (R2.3) */
  openPdfNotes?: () => void;
};

type TabId = "start" | "insert" | "layout" | "references" | "review" | "view" | "table" | "image" | "addons" | "math";

const FONT_SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 72];
const LINE_SPACINGS = ["1", "1.15", "1.5", "2", "2.5", "3"];
const TEXT_COLORS = [
  "#000000", "#404040", "#7f7f7f", "#c00000", "#ff0000", "#ffc000", "#ffff00", "#92d050",
  "#00b050", "#00b0f0", "#0070c0", "#002060", "#7030a0", "#1f4e79", "#833c0b", "#375623",
];
const MATH_TEMPLATES = [
  { label: "Bruch", latex: "\\frac{a}{b}" },
  { label: "Wurzel", latex: "\\sqrt{x}" },
  { label: "n-te Wurzel", latex: "\\sqrt[n]{x}" },
  { label: "Summe", latex: "\\sum_{i=1}^{n} x_i" },
  { label: "Produkt", latex: "\\prod_{i=1}^{n} x_i" },
  { label: "Integral", latex: "\\int_{a}^{b} f(x)\\,\\mathrm{d}x" },
  { label: "Grenzwert", latex: "\\lim_{x \\to \\infty} f(x)" },
  { label: "Ableitung", latex: "\\frac{\\mathrm{d}f}{\\mathrm{d}x}" },
  { label: "Partielle Ableitung", latex: "\\frac{\\partial f}{\\partial x}" },
  { label: "Matrix", latex: "\\begin{bmatrix} a & b \\\\ c & d \\end{bmatrix}" },
  { label: "Determinante", latex: "\\begin{vmatrix} a & b \\\\ c & d \\end{vmatrix}" },
  { label: "Fallunterscheidung", latex: "f(x) = \\begin{cases} 1 & x > 0 \\\\ 0 & \\text{sonst} \\end{cases}" },
  { label: "Vektor", latex: "\\vec{v} = \\begin{pmatrix} x \\\\ y \\\\ z \\end{pmatrix}" },
  { label: "Komplexe Zahl", latex: "\\underline{Z} = R + \\mathrm{j}X" },
];
const GREEK: Array<[string, string]> = [
  ["α", "\\alpha"], ["β", "\\beta"], ["γ", "\\gamma"], ["δ", "\\delta"], ["ε", "\\varepsilon"], ["ζ", "\\zeta"],
  ["η", "\\eta"], ["θ", "\\theta"], ["λ", "\\lambda"], ["μ", "\\mu"], ["ν", "\\nu"], ["π", "\\pi"],
  ["ρ", "\\rho"], ["σ", "\\sigma"], ["τ", "\\tau"], ["φ", "\\varphi"], ["χ", "\\chi"], ["ψ", "\\psi"],
  ["ω", "\\omega"], ["Γ", "\\Gamma"], ["Δ", "\\Delta"], ["Θ", "\\Theta"], ["Λ", "\\Lambda"], ["Π", "\\Pi"],
  ["Σ", "\\Sigma"], ["Φ", "\\Phi"], ["Ψ", "\\Psi"], ["Ω", "\\Omega"], ["∞", "\\infty"], ["±", "\\pm"],
  ["≤", "\\leq"], ["≥", "\\geq"], ["≠", "\\neq"], ["≈", "\\approx"], ["→", "\\rightarrow"], ["∂", "\\partial"],
];
const HIGHLIGHT_COLORS = ["#ffff00", "#00ff00", "#00ffff", "#ff00ff", "#fff2cc", "#ddebf7", "#e2efda", "#fce4d6", "#d9d9d9", "#f8cbad"];

/** Fensterliste (Ansicht › Fenster): beim Öffnen des Menüs frisch abgefragt. */
function WindowMenu({ actions, close }: { actions: RibbonActions; close: () => void }) {
  const t = useT();
  const [windows, setWindows] = useState<WindowEntry[] | null>(null);
  // nur beim Öffnen abfragen (die Aktionen werden bei jedem Zeichnen neu erzeugt)
  const list = useRef(actions.listWindows);
  useEffect(() => {
    let cancelled = false;
    void list
      .current()
      .then((list) => !cancelled && setWindows(list))
      .catch(() => !cancelled && setWindows([]));
    return () => {
      cancelled = true;
    };
  }, []);
  const title = (entry: WindowEntry) => `${entry.dirty ? "● " : ""}${entry.name || t("Unbenannt")}`;
  const others = (windows ?? []).filter((entry) => !entry.current);
  return (
    <div className="menu-list window-menu">
      <div className="menu-heading">{t("Offene Fenster")}</div>
      {windows === null && <div className="menu-heading">{t("Wird geladen …")}</div>}
      {(windows ?? []).map((entry) => (
        <button
          key={entry.label}
          type="button"
          className={`menu-item${entry.current ? " active" : ""}`}
          aria-current={entry.current ? "true" : undefined}
          title={entry.path ?? entry.slidesPath ?? undefined}
          onClick={() => {
            if (!entry.current) actions.focusWindow(entry.label);
            close();
          }}
        >
          <AppWindow size={16} />
          <span>{title(entry)}</span>
        </button>
      ))}
      <MenuItem label={t("Neues Fenster")} icon={<Plus size={16} />} onClick={() => { actions.newWindow(); close(); }} />
      {others.length > 0 && <div className="menu-heading">{t("Nebeneinander anordnen mit")}</div>}
      {others.map((entry) => (
        <MenuItem
          key={`neben-${entry.label}`}
          label={title(entry)}
          icon={<Columns2 size={16} />}
          onClick={() => {
            actions.arrangeWithWindow(entry.label);
            close();
          }}
        />
      ))}
    </div>
  );
}

// ---------------------------------------------------------------- Ribbon

export function Ribbon({ editor, mode, actions, settings, view, onViewChange, addons, availableFonts, formatPainterActive, documentCommands, trackChanges, openPdfNotes, hasDataLinks, spelling }: Props) {
  const t = useT();
  const [tab, setTab] = useState<TabId>("start");
  const state = useEditorState({
    editor,
    selector: ({ editor: current }) => {
      if (!current) return null;
      const textStyle = current.getAttributes("textStyle");
      const paragraph = current.isActive("heading") ? current.getAttributes("heading") : current.getAttributes("paragraph");
      return {
        bold: current.isActive("bold"),
        italic: current.isActive("italic"),
        underline: current.isActive("underline"),
        strike: current.isActive("strike"),
        sub: current.isActive("subscript"),
        sup: current.isActive("superscript"),
        bullet: current.isActive("bulletList"),
        ordered: current.isActive("orderedList"),
        quote: current.isActive("blockquote"),
        code: current.isActive("codeBlock"),
        link: current.isActive("link"),
        heading: ([1, 2, 3, 4, 5, 6].find((level) => current.isActive("heading", { level })) ?? 0) as number,
        headingNumbered: current.getAttributes("heading").numbered !== false,
        align: (["left", "center", "right", "justify"].find((value) => current.isActive({ textAlign: value })) ?? "left") as string,
        fontFamily: String(textStyle.fontFamily ?? ""),
        fontSize: String(textStyle.fontSize ?? ""),
        color: String(textStyle.color ?? ""),
        highlight: String(textStyle.backgroundColor ?? ""),
        lineHeight: String(paragraph.lineHeight ?? ""),
        indent: Number(paragraph.indent ?? 0),
        border: Boolean(paragraph.border),
        shading: String(paragraph.paragraphShading ?? ""),
        inTable: current.isActive("table"),
        tableStyle: String(current.getAttributes("table").tableStyle || "grid"),
        tableBreaks: current.getAttributes("table").breakAcrossPages === true,
        listOptions: String(current.getAttributes(current.isActive("orderedList") ? "orderedList" : "bulletList").listOptions ?? ""),
        imageSelected: current.isActive("image"),
        mathSelected: current.isActive("inlineMath") || current.isActive("mathBlock"),
        canUndo: current.can().undo(),
        canRedo: current.can().redo(),
      };
    },
  });

  // Befehle aktiver Code-Add-ons (Plan R1 A.4.5): Reiter „Add-ons“, Gruppe = `group`
  const addonCommands = useAddonCommandsContext();
  const ribbonCommands = addonCommands.commands.filter((command) => inPlace(command, "ribbon"));
  const addonEntries = addons
    .filter((addon) => addon.enabled)
    .flatMap((addon) =>
      addon.manifest.ribbon
        .map((entry: RibbonEntry) => ({ entry, icons: addon.icons, snippet: addon.manifest.snippets.find((snippet) => snippet.id === entry.snippet) }))
        .filter((item): item is { entry: RibbonEntry; icons: Record<string, string>; snippet: Snippet } => Boolean(item.snippet)),
    );

  const tabs: Array<RibbonTabSpec<TabId>> = [
    { id: "start", label: t("Start"), tip: "tab.start", icon: <House size={15} /> },
    { id: "insert", label: t("Einfügen"), tip: "tab.insert", icon: <SquarePlus size={15} /> },
    { id: "layout", label: t("Layout"), tip: "tab.layout", icon: <PanelsTopLeft size={15} /> },
    { id: "references", label: t("Referenzen"), tip: "tab.references", icon: <Library size={15} /> },
    { id: "review", label: t("Überprüfen"), tip: "tab.review", icon: <SpellCheck2 size={15} /> },
    { id: "view", label: t("Ansicht"), tip: "tab.view", icon: <Monitor size={15} /> },
    ...(addonEntries.length || ribbonCommands.length ? [{ id: "addons" as TabId, label: t("Add-ons"), tip: "tab.addons", icon: <Puzzle size={15} /> }] : []),
    ...(state?.inTable && mode === "visual" ? [{ id: "table" as TabId, label: t("Tabelle"), tip: "tab.table", icon: <Table2 size={15} />, contextual: true }] : []),
    ...(state?.imageSelected && mode === "visual" ? [{ id: "image" as TabId, label: t("Bild"), tip: "tab.image", icon: <Image size={15} />, contextual: true }] : []),
    ...(state?.mathSelected && mode === "visual" ? [{ id: "math" as TabId, label: t("Formel"), tip: "tab.math", icon: <Sigma size={15} />, contextual: true }] : []),
  ];
  const activeTab = tabs.some((entry) => entry.id === tab) ? tab : "start";

  // Kontextuelle Tabs automatisch anzeigen, wenn eine Tabelle/ein Bild ausgewählt wird.
  const previousContext = useRef({ table: false, image: false, math: false });
  useEffect(() => {
    const table = Boolean(state?.inTable);
    const image = Boolean(state?.imageSelected);
    const math = Boolean(state?.mathSelected);
    if (image && !previousContext.current.image) setTab("image");
    // Formel ausgewählt → Registerkarte „Formel“ (wie in Word)
    if (math && !previousContext.current.math) setTab("math");
    previousContext.current = { table, image, math };
  }, [state?.inTable, state?.imageSelected, state?.mathSelected]);
  const mathGroups = useMathRibbonGroups({ newFormula: (inline, template) => actions.insertMath(inline, template) });

  const chain = () => editor?.chain().focus();
  const visual = mode === "visual" && Boolean(editor);
  const setParagraphAttr = (attrs: Record<string, unknown>) => {
    if (!editor) return;
    const type = editor.isActive("heading") ? "heading" : "paragraph";
    editor.chain().focus().updateAttributes(type, attrs).run();
  };

  const groups: RibbonGroupSpec[] = [];
  const add = (id: string, label: string, icon: ReactNode, content: ReactNode, tone?: RibbonTone) => groups.push({ id, label, icon, content, tone, collapseFirst: id === "clipboard" });

  if (activeTab === "start") {
    add("clipboard", t("Format"), <Paintbrush size={24} />, (
      <Stack>
        <Button
          label={t("Format übertragen")}
          tip="edit.formatPainter"
          icon={<Paintbrush size={16} />}
          active={formatPainterActive}
          disabled={!visual}
          onClick={() => actions.formatPainter(false)}
          onDoubleClick={() => actions.formatPainter(true)}
        />
        <Button label={t("Formatierung löschen")} tip="format.clear" icon={<Eraser size={16} />} disabled={!visual} onClick={() => chain()?.unsetAllMarks().run()} />
      </Stack>
    ));
    add("font", t("Schriftart"), <Type size={24} />, (
      <Stack>
        <Row>
          <select
            className="ribbon-select font-select"
            data-tip="format.fontFamily"
            aria-label={t("Schriftart")}
            disabled={!visual}
            value={state?.fontFamily ?? ""}
            onChange={(event) => {
              const value = event.currentTarget.value;
              if (value) chain()?.setFontFamily(value).run();
              else chain()?.unsetFontFamily().run();
            }}
          >
            <option value="">{`${t("Standard")} (${settings.defaultFontFamily})`}</option>
            {[...new Set([...availableFonts, state?.fontFamily ?? ""])].filter(Boolean).map((font) => (
              <option key={font} value={font} style={{ fontFamily: font }}>{font}</option>
            ))}
          </select>
          <select
            className="ribbon-select size-select"
            data-tip="format.fontSize"
            aria-label={t("Schriftgröße")}
            disabled={!visual}
            value={state?.fontSize?.replace(/pt$/, "") ?? ""}
            onChange={(event) => {
              const value = event.currentTarget.value;
              if (value) chain()?.setFontSize(`${value}pt`).run();
              else chain()?.unsetFontSize().run();
            }}
          >
            <option value="">{settings.defaultFontSize}</option>
            {FONT_SIZES.map((size) => (
              <option key={size} value={String(size)}>{size}</option>
            ))}
          </select>
        </Row>
        <Row>
          <Button label={t("Fett")} tip="format.bold" iconOnly icon={<Bold size={16} />} active={state?.bold} disabled={!visual} onClick={() => chain()?.toggleBold().run()} />
          <Button label={t("Kursiv")} tip="format.italic" iconOnly icon={<Italic size={16} />} active={state?.italic} disabled={!visual} onClick={() => chain()?.toggleItalic().run()} />
          <Button label={t("Unterstrichen")} tip="format.underline" iconOnly icon={<Underline size={16} />} active={state?.underline} disabled={!visual} onClick={() => chain()?.toggleUnderline().run()} />
          <Button label={t("Durchgestrichen")} tip="format.strike" iconOnly icon={<Strikethrough size={16} />} active={state?.strike} disabled={!visual} onClick={() => chain()?.toggleStrike().run()} />
          <Button label={t("Tiefgestellt")} tip="format.subscript" iconOnly icon={<Subscript size={16} />} active={state?.sub} disabled={!visual} onClick={() => chain()?.toggleSubscript().run()} />
          <Button label={t("Hochgestellt")} tip="format.superscript" iconOnly icon={<Superscript size={16} />} active={state?.sup} disabled={!visual} onClick={() => chain()?.toggleSuperscript().run()} />
          <Dropdown label={t("Schriftfarbe")} tip="format.color" iconOnly icon={<Baseline size={16} />} swatch={state?.color || "#c00000"}>
            {(close) => (
              <ColorGrid
                colors={TEXT_COLORS}
                automaticLabel={t("Automatisch")}
                onPick={(color) => {
                  if (color) chain()?.setColor(color).updateAttributes("textStyle", { userSetColor: true }).run();
                  else chain()?.unsetColor().run();
                  close();
                }}
              />
            )}
          </Dropdown>
          <Dropdown label={t("Hervorheben")} tip="format.highlight" iconOnly icon={<Highlighter size={16} />} swatch={state?.highlight || "#ffff00"}>
            {(close) => (
              <ColorGrid
                colors={HIGHLIGHT_COLORS}
                automaticLabel={t("Keine Farbe")}
                onPick={(color) => {
                  if (color) chain()?.setBackgroundColor(color).run();
                  else chain()?.unsetBackgroundColor().run();
                  close();
                }}
              />
            )}
          </Dropdown>
        </Row>
      </Stack>
    ));
    add("paragraph", t("Absatz"), <AlignLeft size={24} />, (
      <Stack>
        <Row>
          <Button label={t("Aufzählung")} tip="paragraph.bulletList" iconOnly icon={<List size={16} />} active={state?.bullet} disabled={!visual} onClick={() => chain()?.toggleBulletList().run()} />
          <Button label={t("Nummerierung")} tip="paragraph.orderedList" iconOnly icon={<ListOrdered size={16} />} active={state?.ordered} disabled={!visual} onClick={() => chain()?.toggleOrderedList().run()} />
          <Dropdown label={t("Listenformat")} tip="paragraph.listFormat" iconOnly icon={<span className="list-format-icon">a)</span>}>
            {(close) => (
              <div className="menu-list">
                {[
                  { label: t("Standard"), value: null },
                  { label: "1.  2.  3.", value: "\\arabic*." },
                  { label: "1)  2)  3)", value: "\\arabic*)" },
                  { label: "a)  b)  c)", value: "\\alph*)" },
                  { label: "(a)  (b)  (c)", value: "(\\alph*)" },
                  { label: "A.  B.  C.", value: "\\Alph*." },
                  { label: "i.  ii.  iii.", value: "\\roman*." },
                  { label: "(i)  (ii)  (iii)", value: "(\\roman*)" },
                  { label: "–", value: "--" },
                  { label: "•", value: "\\textbullet" },
                ].map((entry) => (
                  <MenuItem
                    key={entry.label}
                    label={entry.label}
                    hint={entry.value ?? undefined}
                    onClick={() => {
                      actions.setListFormat(entry.value);
                      close();
                    }}
                  />
                ))}
              </div>
            )}
          </Dropdown>
          <Button
            label={t("Alle anzeigen")}
            tip="view.formattingMarks"
            iconOnly
            icon={<Pilcrow size={16} />}
            active={view.showMarks}
            disabled={!visual}
            onClick={() => onViewChange({ showMarks: !view.showMarks })}
          />
          <Button
            label={t("Einzug verkleinern")}
            tip="paragraph.indentLess"
            iconOnly
            icon={<IndentDecrease size={16} />}
            disabled={!visual}
            onClick={() => {
              if (editor?.isActive("listItem")) chain()?.liftListItem("listItem").run();
              else setParagraphAttr({ indent: Math.max(0, (state?.indent ?? 0) - 1) });
            }}
          />
          <Button
            label={t("Einzug vergrößern")}
            tip="paragraph.indentMore"
            iconOnly
            icon={<IndentIncrease size={16} />}
            disabled={!visual}
            onClick={() => {
              if (editor?.isActive("listItem")) chain()?.sinkListItem("listItem").run();
              else setParagraphAttr({ indent: Math.min(8, (state?.indent ?? 0) + 1) });
            }}
          />
          <select
            className="ribbon-select spacing-select"
            data-tip="paragraph.lineSpacing"
            aria-label={t("Zeilenabstand")}
            disabled={!visual}
            value={state?.lineHeight ?? ""}
            onChange={(event) => setParagraphAttr({ lineHeight: event.currentTarget.value || null })}
          >
            <option value="">{t("Zeilenabstand")}</option>
            {LINE_SPACINGS.map((value) => (
              <option key={value} value={value}>{value.replace(".", ",")}</option>
            ))}
          </select>
        </Row>
        <Row>
          <Button label={t("Linksbündig")} tip="paragraph.alignLeft" iconOnly icon={<AlignLeft size={16} />} active={state?.align === "left"} disabled={!visual} onClick={() => chain()?.setTextAlign("left").run()} />
          <Button label={t("Zentriert")} tip="paragraph.alignCenter" iconOnly icon={<AlignCenter size={16} />} active={state?.align === "center"} disabled={!visual} onClick={() => chain()?.setTextAlign("center").run()} />
          <Button label={t("Rechtsbündig")} tip="paragraph.alignRight" iconOnly icon={<AlignRight size={16} />} active={state?.align === "right"} disabled={!visual} onClick={() => chain()?.setTextAlign("right").run()} />
          <Button label={t("Blocksatz")} tip="paragraph.alignJustify" iconOnly icon={<AlignJustify size={16} />} active={state?.align === "justify"} disabled={!visual} onClick={() => chain()?.setTextAlign("justify").run()} />
          <Button label={t("Rahmen")} tip="paragraph.border" iconOnly icon={<Square size={16} />} active={state?.border} disabled={!visual} onClick={() => setParagraphAttr({ border: state?.border ? null : "single" })} />
          <Dropdown label={t("Schattierung")} tip="paragraph.shading" iconOnly icon={<PaintBucket size={16} />} swatch={state?.shading || "#ddebf7"}>
            {(close) => (
              <ColorGrid
                colors={HIGHLIGHT_COLORS}
                automaticLabel={t("Keine Farbe")}
                onPick={(color) => {
                  setParagraphAttr({ paragraphShading: color });
                  close();
                }}
              />
            )}
          </Dropdown>
        </Row>
      </Stack>
    ));
    add("styles", t("Formatvorlagen"), <Heading size={24} />, (
      <div className="style-gallery">
        {[
          { label: t("Standard"), tip: "paragraph.normal", active: !state?.heading && !state?.quote && !state?.code, run: () => chain()?.setParagraph().run(), className: "style-normal" },
          ...[1, 2, 3, 4].map((level) => ({
            label: `${t("Überschrift")} ${level}`,
            tip: `paragraph.heading${level}`,
            active: state?.heading === level,
            run: () => chain()?.toggleHeading({ level: level as 1 | 2 | 3 | 4 }).run(),
            className: `style-h${level}`,
          })),
          { label: t("Zitat"), tip: "paragraph.quote", active: state?.quote, run: () => chain()?.toggleBlockquote().run(), className: "style-quote" },
          { label: t("Code"), tip: "paragraph.codeBlock", active: state?.code, run: () => chain()?.toggleCodeBlock().run(), className: "style-code" },
        ].map((style) => (
          <button
            key={style.label}
            type="button"
            className={`style-item ${style.className}${style.active ? " active" : ""}`}
            data-tip={style.tip}
            disabled={!visual}
            onMouseDown={(event) => event.preventDefault()}
            onClick={style.run}
          >
            {style.label}
          </button>
        ))}
        <button
          type="button"
          className={`style-item style-flag${state?.heading && !state?.headingNumbered ? " active" : ""}`}
          data-tip="paragraph.unnumbered"
          disabled={!visual || !state?.heading}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => editor?.chain().focus().updateAttributes("heading", { numbered: !state?.headingNumbered }).run()}
        >
          <Hash size={14} /> {t("Ohne Nummer")}
        </button>
      </div>
    ));
    add("edit", t("Bearbeiten"), <Search size={24} />, (
      <Stack>
        <Button label={t("Suchen")} tip="edit.find" icon={<Search size={16} />} onClick={() => actions.openSearch(false)} />
        <Button label={t("Ersetzen")} tip="edit.replace" icon={<Replace size={16} />} disabled={!visual} onClick={() => actions.openSearch(true)} />
      </Stack>
    ));
  }

  if (activeTab === "insert") {
    add("pages", t("Seiten"), <LayoutTemplate size={24} />, (
      <>
        <Button large label={t("Titelseite")} tip="insert.titlePage" icon={<LayoutTemplate size={24} />} disabled={!visual} onClick={actions.insertTitlePage} />
        <Stack>
          <Button label={t("Vorspann/Anhang")} tip="insert.frontmatter" icon={<ScrollText size={16} />} disabled={!visual} onClick={actions.insertFrontmatter} />
          <Button label={t("Seitenumbruch")} tip="insert.pageBreak" icon={<SeparatorHorizontal size={16} />} disabled={!visual} onClick={actions.insertPageBreak} />
          <Button label={t("Abschnittsumbruch")} tip="insert.sectionBreak" icon={<SquareSplitVertical size={16} />} disabled={!visual} onClick={actions.insertSectionBreak} />
        </Stack>
      </>
    ), "blue");
    add("tables", t("Tabellen"), <Table2 size={24} />, (
      <>
        <Button large label={t("Tabelle")} tip="insert.table" icon={<Table2 size={24} />} disabled={!visual} onClick={actions.insertTable} />
        <Stack>
          <Button label={t("LaTeX-Tabelle")} tip="insert.latexTable" icon={<TableProperties size={16} />} disabled={!visual} onClick={actions.insertLatexTable} />
          <Button label={t("Aus Datei")} tip="insert.data" icon={<FileSpreadsheet size={16} />} disabled={!visual} onClick={actions.insertData} />
        </Stack>
      </>
    ), "green");
    add("illustrations", t("Illustrationen"), <ImagePlus size={24} />, (
      <>
        <Button large label={t("Bild")} tip="insert.image" icon={<ImagePlus size={24} />} disabled={!visual} onClick={actions.insertImage} />
        <Stack>
          <Button label={t("Bilder nebeneinander")} tip="insert.subfigures" icon={<Images size={16} />} disabled={!visual} onClick={actions.insertSubfigures} />
          <Button label={t("Diagramm")} tip="insert.chart" icon={<ChartColumn size={16} />} disabled={!visual} onClick={actions.openChart} />
          <Button label={t("Skizze")} tip="insert.sketch" icon={<PencilRuler size={16} />} disabled={!visual} onClick={actions.openSketch} />
        </Stack>
        <Stack>
          <Button label={t("Zeichnung")} tip="insert.tikz" icon={<PenTool size={16} />} disabled={!visual} onClick={() => actions.insertTikz("tikzpicture")} />
          <Button label={t("Schaltung")} tip="insert.circuit" icon={<CircuitBoard size={16} />} disabled={!visual} onClick={() => actions.insertTikz("circuitikz")} />
          <Button label={t("SVG als Zeichnung")} name="SVG" tip="insert.svg" icon={<FileCode size={16} />} disabled={!visual} onClick={actions.insertSvgDrawing} />
        </Stack>
      </>
    ), "orange");
    add("math", t("Formeln"), <Sigma size={24} />, (
      <>
        <Button large label={t("Formel")} tip="insert.blockMath" icon={<Sigma size={24} />} disabled={!visual} onClick={() => actions.insertMath(false)} />
        <Stack>
          <Button label={t("Inline-Formel")} tip="insert.inlineMath" icon={<Radical size={16} />} disabled={!visual} onClick={() => actions.insertMath(true)} />
          <Button label={t("Chemie")} tip="insert.chemistry" icon={<FlaskConical size={16} />} disabled={!visual} onClick={actions.insertChemistry} />
          <Dropdown label={t("Vorlagen")} tip="insert.mathTemplates" icon={<SquareFunction size={16} />}>
            {(close) => (
              <div className="math-template-menu">
                <div className="menu-heading">{t("Formel einfügen")}</div>
                {MATH_TEMPLATES.map((template) => (
                  <button
                    key={template.label}
                    type="button"
                    className="menu-item"
                    title={template.latex}
                    disabled={!visual}
                    onClick={() => {
                      actions.insertSnippet({ id: template.label, name: template.label, group: "", kind: "math", latex: template.latex });
                      close();
                    }}
                  >
                    <span>{t(template.label)}</span>
                    <small><code>{template.latex.length > 34 ? `${template.latex.slice(0, 34)}…` : template.latex}</code></small>
                  </button>
                ))}
                <div className="menu-heading">{t("Griechische Buchstaben")}</div>
                <div className="symbol-grid">
                  {GREEK.map(([symbol, command]) => (
                    <button
                      key={command}
                      type="button"
                      className="symbol-cell"
                      title={command}
                      disabled={!visual}
                      onClick={() => {
                        actions.insertSnippet({ id: command, name: command, group: "", kind: "inlineMath", latex: command });
                        close();
                      }}
                    >
                      {symbol}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </Dropdown>
        </Stack>
      </>
    ), "violet");
    add("links", t("Verweise"), <Link2 size={24} />, (
      <Stack>
        <Button label={t("Hyperlink")} tip="insert.link" icon={<Link2 size={16} />} active={state?.link ?? false} disabled={!visual} onClick={actions.insertLink} />
        <Button label={t("Querverweis")} tip="insert.crossReference" icon={<Signpost size={16} />} disabled={!visual} onClick={actions.insertCrossReference} />
        <Button label={t("Fußnote")} tip="insert.footnote" icon={<Asterisk size={16} />} disabled={!visual} onClick={actions.insertFootnote} />
      </Stack>
    ), "teal");
    add("text", t("Text"), <WholeWord size={24} />, (
      <Stack>
        <Button label={t("Abkürzung")} tip="insert.acronym" icon={<WholeWord size={16} />} disabled={!visual} onClick={actions.insertAcronym} />
        <Button label={t("Kommentar")} tip="insert.comment" icon={<MessageSquare size={16} />} disabled={!visual} onClick={actions.insertComment} />
        <Button label={t("Einheit")} tip="insert.quantity" icon={<Gauge size={16} />} disabled={!visual} onClick={actions.insertQuantity} />
      </Stack>
    ), "teal");
    add("elements", t("Elemente"), <SquareDashed size={24} />, (
      <>
        <Stack>
          <Dropdown label={t("Box")} tip="insert.box" icon={<SquareDashed size={16} />}>
            {(close) => (
              <div className="menu-list">
                <MenuItem label={t("Farbige Box mit Titel (tcolorbox)")} onClick={() => { actions.insertEnvironment("box"); close(); }} />
                <MenuItem label={t("Mehrspaltiger Bereich (multicols)")} icon={<Columns3 size={16} />} onClick={() => { actions.insertEnvironment("columns"); close(); }} />
                <MenuItem label={t("Zusammenfassung (abstract)")} onClick={() => { actions.insertEnvironment("abstract"); close(); }} />
                <MenuItem label={t("Zentrierter Bereich (center)")} onClick={() => { actions.insertEnvironment("center"); close(); }} />
                <MenuItem label={t("Minipage (Teilbreite)")} onClick={() => { actions.insertEnvironment("minipage"); close(); }} />
                <MenuItem label={t("Eigene Umgebung …")} onClick={() => { actions.insertEnvironment("custom"); close(); }} />
              </div>
            )}
          </Dropdown>
          <Button label={t("Code-Listing")} tip="insert.codeListing" icon={<Code2 size={16} />} disabled={!visual} onClick={actions.insertCodeListing} />
          <Button label={t("LaTeX-Code")} tip="insert.rawLatex" icon={<Braces size={16} />} disabled={!visual} onClick={actions.insertRawLatex} />
        </Stack>
        <Stack>
          <Button label={t("Vertikaler Abstand")} tip="insert.verticalSpace" icon={<UnfoldVertical size={16} />} disabled={!visual} onClick={actions.insertVerticalSpace} />
          <Button label={t("Titel (\\maketitle)")} name={t("Titel")} tip="insert.maketitle" icon={<Heading size={16} />} disabled={!visual} onClick={actions.insertMaketitle} />
          <Button label={t("Anhang beginnen (\\appendix)")} name={t("Anhang beginnen")} tip="insert.appendix" icon={<Paperclip size={16} />} disabled={!visual} onClick={actions.insertAppendix} />
        </Stack>
      </>
    ), "blue");
    // Eigene Befehle und Umgebungen aus der Präambel (nur wenn das Dokument welche definiert)
    if (documentCommands.length > 0) {
      const commands = documentCommands.filter((signature) => signature.kind === "command");
      const environments = documentCommands.filter((signature) => signature.kind === "environment");
      add("document-commands", t("Dokumentbefehle"), <SquareTerminal size={24} />, (
        <Dropdown large label={t("Eigene Befehle")} tip="insert.documentCommands" icon={<SquareTerminal size={24} />}>
          {(close) => (
            <div className="menu-list">
              {commands.length > 0 && <div className="menu-heading">{t("Befehle")}</div>}
              {commands.map((signature) => (
                <MenuItem
                  key={`command-${signature.name}`}
                  label={`\\${signature.name}`}
                  hint={signature.body ? signature.body.slice(0, 60) : undefined}
                  onClick={() => {
                    if (visual) actions.insertDocumentCommand(signature);
                    close();
                  }}
                />
              ))}
              {environments.length > 0 && <div className="menu-heading">{t("Umgebungen")}</div>}
              {environments.map((signature) => (
                <MenuItem
                  key={`environment-${signature.name}`}
                  label={signature.name}
                  onClick={() => {
                    if (visual) actions.insertDocumentCommand(signature);
                    close();
                  }}
                />
              ))}
            </div>
          )}
        </Dropdown>
      ), "blue");
    }
    // Wie „Meine Add-Ins“ bei Office: Bausteine aktiver Add-ons und Verwaltung
    add("insert-addons", t("Add-ons"), <Puzzle size={24} />, (
      <Dropdown large label={t("Meine Add-ons")} tip="insert.addons" icon={<Puzzle size={24} />}>
        {(close) => (
          <div className="menu-list">
            {addonEntries.length > 0 && <div className="menu-heading">{t("Bausteine aktiver Add-ons")}</div>}
            {addonEntries.map(({ entry, icons, snippet }) => (
              <MenuItem
                key={`${entry.group}-${entry.label}-${snippet.id}`}
                label={entry.label}
                icon={<AddonIcon icon={entry.icon} icons={icons} />}
                onClick={() => {
                  if (visual) actions.insertSnippet(snippet);
                  close();
                }}
              />
            ))}
            {addonEntries.length === 0 && <div className="menu-heading">{t("Keine aktiven Add-ons mit Bausteinen")}</div>}
            <MenuItem label={t("Add-ons verwalten …")} icon={<Puzzle size={16} />} onClick={() => { actions.openAddons(); close(); }} />
          </div>
        )}
      </Dropdown>
    ), "violet");
  }

  if (activeTab === "layout") {
    const marginPresets = [
      { label: t("Normal (2,5 cm)"), value: { top: 25, right: 25, bottom: 25, left: 25 } },
      { label: t("Schmal (1,27 cm)"), value: { top: 12.7, right: 12.7, bottom: 12.7, left: 12.7 } },
      { label: t("Mittel"), value: { top: 25.4, right: 19.1, bottom: 25.4, left: 19.1 } },
      { label: t("Breit"), value: { top: 25.4, right: 50.8, bottom: 25.4, left: 50.8 } },
      { label: t("Abschlussarbeit (2,5 cm)"), value: { top: 25, right: 25, bottom: 25, left: 25 } },
    ];
    add("page", t("Seite einrichten"), <Frame size={24} />, (
      <>
        <Dropdown large label={t("Seitenränder")} tip="layout.margins" icon={<Frame size={24} />}>
          {(close) => (
            <div className="menu-list">
              {marginPresets.map((preset) => (
                <MenuItem
                  key={preset.label}
                  label={preset.label}
                  onClick={() => {
                    actions.updateSettings({ margins: preset.value });
                    close();
                  }}
                />
              ))}
              <MenuItem label={t("Benutzerdefiniert …")} onClick={() => { actions.openDocumentSettings("page"); close(); }} />
            </div>
          )}
        </Dropdown>
        <Dropdown large label={t("Ausrichtung")} tip="layout.orientation" icon={settings.orientation === "landscape" ? <RectangleHorizontal size={24} /> : <RectangleVertical size={24} />}>
          {(close) => (
            <div className="menu-list">
              <MenuItem label={t("Hochformat")} icon={<RectangleVertical size={16} />} onClick={() => { actions.updateSettings({ orientation: "portrait" }); close(); }} />
              <MenuItem label={t("Querformat")} icon={<RectangleHorizontal size={16} />} onClick={() => { actions.updateSettings({ orientation: "landscape" }); close(); }} />
            </div>
          )}
        </Dropdown>
        <Dropdown large label={t("Format")} tip="layout.paper" icon={<FileText size={24} />}>
          {(close) => (
            <div className="menu-list">
              {([["a4", "DIN A4"], ["a5", "DIN A5"], ["letter", "US Letter"], ["legal", "US Legal"]] as const).map(([value, label]) => (
                <MenuItem key={value} label={label} onClick={() => { actions.updateSettings({ paperFormat: value }); close(); }} />
              ))}
              <MenuItem label={t("Benutzerdefiniert …")} onClick={() => { actions.openDocumentSettings("page"); close(); }} />
            </div>
          )}
        </Dropdown>
        <Dropdown large label={t("Spalten")} tip="layout.columns" icon={<Columns3 size={24} />}>
          {(close) => (
            <div className="menu-list">
              {[1, 2, 3].map((columns) => (
                <MenuItem key={columns} label={`${columns}`} onClick={() => { actions.updateSettings({ columns: columns as 1 | 2 | 3 }); close(); }} />
              ))}
            </div>
          )}
        </Dropdown>
      </>
    ), "blue");
    add("document", t("Dokument"), <FileText size={24} />, (
      <Stack>
        <Row>
          <select
            className="ribbon-select"
            data-tip="layout.documentClass"
            aria-label={t("Dokumentklasse")}
            value={settings.documentClass}
            onChange={(event) => actions.updateSettings({ documentClass: event.currentTarget.value as DocumentSettings["documentClass"] })}
          >
            <option value="scrreprt">{t("Bericht (mit Kapiteln)")}</option>
            <option value="article">{t("Artikel (ohne Kapitel)")}</option>
          </select>
        </Row>
        <Row>
          <select
            className="ribbon-select"
            data-tip="layout.language"
            aria-label={t("Dokumentsprache")}
            value={settings.language}
            onChange={(event) => actions.updateSettings({ language: event.currentTarget.value as DocumentSettings["language"] })}
          >
            {DOCUMENT_LANGUAGES.map((language) => (
              <option key={language.id} value={language.id}>{language.name}</option>
            ))}
          </select>
        </Row>
        <Row>
          <label className="ribbon-checkbox" data-tip="layout.twoside">
            <input type="checkbox" checked={settings.twoside} onChange={(event) => actions.updateSettings({ twoside: event.currentTarget.checked })} />
            {t("Doppelseitig")}
          </label>
        </Row>
      </Stack>
    ));
    add("pagebackground", t("Seitenhintergrund"), <PanelTop size={24} />, (
      <>
        <Button
          large
          label={t("Kopf-/Fußzeile")}
          tip="layout.headerFooter"
          icon={<PanelTop size={24} />}
          active={settings.headerFooter.enabled}
          onClick={() => actions.openDocumentSettings("headerFooter")}
        />
        <Dropdown large label={t("Seitenfarbe")} tip="layout.pageColor" icon={<PaintBucket size={24} />} swatch={settings.pagePdfColor}>
          {(close) => (
            <ColorGrid
              colors={["#ffffff", "#fffbea", "#f3f6fb", "#eef7ee", "#fdf0f0", "#f2f2f2", "#202124", "#1f2937"]}
              automaticLabel={t("Keine Farbe")}
              onPick={(color) => {
                actions.updateSettings({ pagePdfColor: color ?? "", pageDisplayColor: color ?? "" });
                close();
              }}
            />
          )}
        </Dropdown>
        <Button large label={t("Alle Einstellungen")} tip="layout.settings" icon={<Settings size={24} />} onClick={() => actions.openDocumentSettings()} />
      </>
    ), "teal");
  }

  if (activeTab === "references") {
    if (hasDataLinks) {
      add("data", t("Daten"), <FileSpreadsheet size={24} />, (
        <>
          <Button large label={t("Alle aktualisieren")} tip="data.refresh" icon={<RefreshCw size={24} />} disabled={!visual} onClick={actions.refreshData} />
          <Button large label={t("Verknüpfte Daten")} tip="data.manage" icon={<FileSpreadsheet size={24} />} disabled={!visual} onClick={actions.manageData} />
        </>
      ), "green");
    }
    add("directories", t("Verzeichnisse"), <ListTree size={24} />, (
      <>
        <Button large label={t("Inhaltsverzeichnis")} tip="references.contents" icon={<ListTree size={24} />} disabled={!visual} onClick={() => actions.insertDirectory("contents")} />
        <Stack>
          <Button label={t("Abbildungsverzeichnis")} tip="references.figures" icon={<Images size={16} />} disabled={!visual} onClick={() => actions.insertDirectory("figures")} />
          <Button label={t("Tabellenverzeichnis")} tip="references.tables" icon={<Table2 size={16} />} disabled={!visual} onClick={() => actions.insertDirectory("tables")} />
          <Button label={t("Abkürzungsverzeichnis")} tip="references.acronyms" icon={<BookA size={16} />} disabled={!visual} onClick={() => actions.insertDirectory("acronyms")} />
        </Stack>
        <Stack>
          <Button label={t("Symbolverzeichnis")} tip="references.symbols" icon={<Omega size={16} />} disabled={!visual} onClick={() => actions.insertDirectory("symbols")} />
          <Button label={t("Glossar")} tip="references.glossary" icon={<BookText size={16} />} disabled={!visual} onClick={() => actions.insertDirectory("glossary")} />
        </Stack>
      </>
    ), "blue");
    add("citations", t("Zitate und Literatur"), <Quote size={24} />, (
      <>
        <Button large label={t("Zitat einfügen")} tip="insert.citation" icon={<Quote size={24} />} disabled={!visual} onClick={actions.insertCitation} />
        <Button large label={t("Literaturverzeichnis")} tip="references.bibliography" icon={<Library size={24} />} disabled={!visual} onClick={() => actions.insertDirectory("bibliography")} />
        <Stack>
          <Button label={t("Per DOI/ISBN …")} tip="references.identifier" icon={<ScanSearch size={16} />} disabled={!visual} onClick={actions.insertCitationByIdentifier} />
          <Button label={t("Literaturdatei (.bib)")} tip="references.file" icon={<FileText size={16} />} onClick={actions.chooseBibliography} />
          <Button label={t("Literaturansicht")} tip="references.literature" icon={<BookOpen size={16} />} onClick={actions.openLiterature} />
        </Stack>
        <Stack>
          <span className="ribbon-caption">{t("Zitierstil")}</span>
          <select
            className="ribbon-select"
            data-tip="references.style"
            aria-label={t("Zitierstil")}
            value={settings.bibliography.style}
            onChange={(event) =>
              actions.updateSettings({ bibliography: { ...settings.bibliography, style: event.currentTarget.value as DocumentSettings["bibliography"]["style"] } })
            }
          >
            <option value="ieee">IEEE</option>
            <option value="ieee-de">{t("IEEE (deutsch)")}</option>
            <option value="plainnat">{t("Numerisch")}</option>
            <option value="abbrvnat">{t("Numerisch, abgekürzt")}</option>
            <option value="plainnat-authoryear">{t("Autor-Jahr")}</option>
            <option value="alpha">{t("Alphabetisch")}</option>
          </select>
        </Stack>
      </>
    ), "orange");
    add("captions", t("Verweise"), <Signpost size={24} />, (
      <>
        <Stack>
          <Button label={t("Querverweis")} tip="insert.crossReference" icon={<Signpost size={16} />} disabled={!visual} onClick={actions.insertCrossReference} />
          <Button label={t("Fußnote")} tip="insert.footnote" icon={<Asterisk size={16} />} disabled={!visual} onClick={actions.insertFootnote} />
        </Stack>
        <Stack>
          <Button label={t("Abkürzung")} tip="insert.acronym" icon={<WholeWord size={16} />} disabled={!visual} onClick={actions.insertAcronym} />
          <Button label={t("Glossarbegriff")} tip="insert.glossaryTerm" icon={<BookPlus size={16} />} disabled={!visual} onClick={actions.insertGlossaryTerm} />
        </Stack>
      </>
    ), "teal");
  }

  if (activeTab === "review") {
    add("spelling", t("Rechtschreibung"), <SpellCheck2 size={24} />, (
      <>
        <Button large label={t("Rechtschreibung")} tip="review.spelling" tipText={spelling.available ? undefined : t("Kein Wörterbuch für diese Sprache gefunden")} icon={<SpellCheck2 size={24} />} active={spelling.enabled} disabled={!visual} onClick={spelling.toggle} />
        <Button large label={t("Wörterbuch …")} tip="review.dictionary" icon={<BookPlus size={24} />} onClick={spelling.addDictionary} />
      </>
    ), "blue");
  }
  if (activeTab === "review" && trackChanges) {
    const tc = trackChanges;
    const none = tc.entries.length === 0 || !visual;
    add("tracking", t("Nachverfolgung"), <FilePenLine size={24} />, (
      <>
        <Button
          large
          label={t("Änderungen nachverfolgen")}
          tip="review.trackChanges"
          icon={<FilePen size={24} />}
          active={tc.enabled}
          disabled={!visual}
          onClick={tc.toggle}
        />
        <Stack>
          <Dropdown label={t("Annehmen")} tip="review.accept" icon={<CheckCheck size={16} />} disabled={none}>
            {(close) => (
              <>
                <MenuItem label={t("Diese Änderung annehmen")} onClick={() => { close(); tc.resolveCurrent(true); }} />
                <MenuItem label={t("Alle Änderungen annehmen")} onClick={() => { close(); tc.resolveAll(true); }} />
                {tc.authors.map((id) => (
                  <MenuItem key={id} label={`${t("Alle von")} ${tc.authorName(id)}`} onClick={() => { close(); tc.resolveAuthor(id, true); }} />
                ))}
              </>
            )}
          </Dropdown>
          <Dropdown label={t("Ablehnen")} tip="review.reject" icon={<CircleX size={16} />} disabled={none}>
            {(close) => (
              <>
                <MenuItem label={t("Diese Änderung ablehnen")} onClick={() => { close(); tc.resolveCurrent(false); }} />
                <MenuItem label={t("Alle Änderungen ablehnen")} onClick={() => { close(); tc.resolveAll(false); }} />
                {tc.authors.map((id) => (
                  <MenuItem key={id} label={`${t("Alle von")} ${tc.authorName(id)}`} onClick={() => { close(); tc.resolveAuthor(id, false); }} />
                ))}
              </>
            )}
          </Dropdown>
        </Stack>
        <Stack>
          <Button label={t("Vorherige Änderung")} tip="review.previousChange" icon={<ChevronLeft size={16} />} disabled={none} onClick={() => tc.goto(-1)} />
          <Button label={t("Nächste Änderung")} tip="review.nextChange" icon={<ChevronRight size={16} />} disabled={none} onClick={() => tc.goto(1)} />
        </Stack>
        <Stack>
          <Dropdown label={t("Anzeige")} tip="review.display" icon={<Eye size={16} />}>
            {(close) => (
              <>
                <MenuItem label={`${tc.filter === "markup" ? "✓ " : ""}${t("Alle Markierungen")}`} onClick={() => { close(); tc.setFilter("markup"); }} />
                <MenuItem label={`${tc.filter === "final" ? "✓ " : ""}${t("Endfassung (Löschungen ausblenden)")}`} onClick={() => { close(); tc.setFilter("final"); }} />
                <MenuItem label={`${tc.filter === "original" ? "✓ " : ""}${t("Original (Einfügungen ausblenden)")}`} onClick={() => { close(); tc.setFilter("original"); }} />
                <MenuItem
                  label={`${tc.markup === "final" ? "✓ " : ""}${t("Im PDF nur die Endfassung zeigen")}`}
                  hint={t("Paketoption final")}
                  onClick={() => { close(); tc.setMarkup(tc.markup === "final" ? "draft" : "final"); }}
                />
              </>
            )}
          </Dropdown>
          <span className="ribbon-note">{tc.entries.length === 1 ? t("1 Änderung") : `${tc.entries.length} ${t("Änderungen")}`}</span>
        </Stack>
      </>
    ), "orange");
  }

  if (activeTab === "review" && openPdfNotes) {
    add("pdfnotes", t("Rückmeldung"), <MessageSquare size={24} />, (
      <Button
        large
        label={t("PDF-Notizen übernehmen …")}
        tip="review.pdfNotes"
        icon={<MessageSquare size={24} />}
        disabled={!visual}
        onClick={openPdfNotes}
      />
    ), "teal");
  }

  if (activeTab === "review") {
    add("check", t("Abgabe"), <ClipboardCheck size={24} />, (
      <Button
        large
        label={t("Abgabe-Check")}
        tip="review.check"
        icon={<ClipboardCheck size={24} />}
        onClick={actions.openReview}
      />
    ), "green");
    add("versions", t("Versionen"), <History size={24} />, (
      <>
        <Button large label={t("Versionsverlauf")} tip="review.history" icon={<History size={24} />} onClick={actions.openHistory} />
        <Stack>
          <Button label={t("Version speichern …")} tip="review.saveVersion" icon={<BookmarkPlus size={16} />} onClick={actions.saveVersion} />
          <Button label={t("Mit Datei vergleichen …")} tip="review.compare" icon={<FileDiff size={16} />} onClick={actions.compareWithFile} />
        </Stack>
      </>
    ), "violet");
  }

  if (activeTab === "view") {
    add("mode", t("Ansicht"), <Eye size={24} />, (
      <>
        <Button large label={t("Visuell")} tip="view.visual" icon={<Eye size={24} />} active={mode === "visual"} onClick={() => actions.setMode("visual")} />
        <Button large label={t("LaTeX-Code")} tip="view.code" icon={<Braces size={24} />} active={mode === "code"} onClick={() => actions.setMode("code")} />
      </>
    ), "blue");
    add("layoutview", t("Darstellung"), <PanelsTopLeft size={24} />, (
      <>
        <Button large label={t("Seitenlayout")} tip="view.togglePaged" icon={<FileText size={24} />} active={view.paged} disabled={mode !== "visual"} onClick={() => onViewChange({ paged: !view.paged })} />
        <Button large label={t("Navigation")} tip="view.toggleOutline" icon={<PanelLeft size={24} />} active={view.showOutline} onClick={() => onViewChange({ showOutline: !view.showOutline })} />
        <Button large label={t("PDF-Vorschau")} tip="view.togglePdf" icon={<PanelRight size={24} />} active={view.showPdf} onClick={() => onViewChange({ showPdf: !view.showPdf })} />
        <Button large label={t("Lineal")} tip="view.toggleRuler" icon={<Ruler size={24} />} active={view.showRuler} disabled={mode !== "visual"} onClick={() => onViewChange({ showRuler: !view.showRuler })} />
        <Button large label={t("Fokus")} tip="view.focus" icon={<Maximize2 size={24} />} active={view.focus} onClick={() => onViewChange({ focus: !view.focus })} />
      </>
    ), "teal");
    add("zoom", t("Zoom"), <ZoomIn size={24} />, (
      <Stack>
        <Row>
          <Button label={t("Verkleinern")} tip="view.zoomOut" iconOnly icon={<ZoomOut size={16} />} onClick={() => onViewChange({ zoom: Math.max(50, view.zoom - 10) })} />
          <button type="button" className="ribbon-text-button zoom-value" data-tip="view.zoomReset" data-tip-title={t("Zoom")} onClick={() => onViewChange({ zoom: 100 })}>{view.zoom} %</button>
          <Button label={t("Vergrößern")} tip="view.zoomIn" iconOnly icon={<ZoomIn size={16} />} onClick={() => onViewChange({ zoom: Math.min(200, view.zoom + 10) })} />
        </Row>
      </Stack>
    ));
    add("compile", t("PDF"), <Play size={24} />, (
      <>
        <Button large label={view.compiling ? t("Kompiliere …") : t("Kompilieren")} tip="file.compile" icon={<Play size={24} />} disabled={view.compiling} onClick={actions.compile} />
        <Button
          large
          label={t("Im PDF zeigen")}
          tip="view.showInPdf"
          icon={<LocateFixed size={24} />}
          onClick={actions.showInPdf}
        />
      </>
    ), "orange");
    add("windows", t("Fenster"), <AppWindow size={24} />, (
      <Dropdown large label={t("Fenster")} tip="view.windows" icon={<AppWindow size={24} />}>
        {(close) => <WindowMenu actions={actions} close={close} />}
      </Dropdown>
    ), "violet");
    add("extras", t("Extras"), <Keyboard size={24} />, (
      <>
        <Button large label={t("Folien")} tip="view.slides" icon={<Presentation size={24} />} onClick={actions.openSlides} />
        <Button large label={t("Tastenkürzel")} tip="file.shortcuts" icon={<Keyboard size={24} />} onClick={actions.openShortcuts} />
      </>
    ), "violet");
  }

  if (activeTab === "table") {
    add("rows", t("Zeilen und Spalten"), <Table2 size={24} />, (
      <>
        <Stack>
          <Button label={t("Zeile oberhalb")} tip="table.rowAbove" icon={<ArrowUpToLine size={16} />} onClick={() => chain()?.addRowBefore().run()} />
          <Button label={t("Zeile unterhalb")} tip="table.rowBelow" icon={<ArrowDownToLine size={16} />} onClick={() => chain()?.addRowAfter().run()} />
          <Button label={t("Zeile löschen")} tip="table.rowDelete" icon={<Trash2 size={16} />} onClick={() => chain()?.deleteRow().run()} />
        </Stack>
        <Stack>
          <Button label={t("Spalte links")} tip="table.columnLeft" icon={<ArrowLeftToLine size={16} />} onClick={() => chain()?.addColumnBefore().run()} />
          <Button label={t("Spalte rechts")} tip="table.columnRight" icon={<ArrowRightToLine size={16} />} onClick={() => chain()?.addColumnAfter().run()} />
          <Button label={t("Spalte löschen")} tip="table.columnDelete" icon={<Trash2 size={16} />} onClick={() => chain()?.deleteColumn().run()} />
        </Stack>
      </>
    ), "green");
    add("merge", t("Zellen"), <TableCellsMerge size={24} />, (
      <Stack>
        <Button label={t("Verbinden")} tip="table.merge" icon={<TableCellsMerge size={16} />} onClick={() => chain()?.mergeCells().run()} />
        <Button label={t("Teilen")} tip="table.split" icon={<TableCellsSplit size={16} />} onClick={() => chain()?.splitCell().run()} />
        <Row>
          <Button iconOnly label={t("Zelle links")} tip="table.cellLeft" icon={<AlignLeft size={16} />} onClick={() => chain()?.setCellAttribute("align", "left").run()} />
          <Button iconOnly label={t("Zelle zentriert")} tip="table.cellCenter" icon={<AlignCenter size={16} />} onClick={() => chain()?.setCellAttribute("align", "center").run()} />
          <Button iconOnly label={t("Zelle rechts")} tip="table.cellRight" icon={<AlignRight size={16} />} onClick={() => chain()?.setCellAttribute("align", "right").run()} />
        </Row>
      </Stack>
    ), "green");
    add("tableformat", t("Tabelle"), <TableProperties size={24} />, (
      <>
        <Stack>
          <Button label={t("Kopfzeile")} tip="table.headerRow" icon={<PanelTop size={16} />} onClick={() => chain()?.toggleHeaderRow().run()} />
          <Button label={t("Kopfspalte")} tip="table.headerColumn" icon={<PanelLeft size={16} />} onClick={() => chain()?.toggleHeaderColumn().run()} />
          <Button label={t("Beschriftung …")} tip="table.caption" icon={<Captions size={16} />} onClick={actions.editTableCaption} />
        </Stack>
        <Stack>
          <label className="ribbon-checkbox" data-tip="table.breakPages">
            <input
              type="checkbox"
              checked={Boolean(state?.tableBreaks)}
              onChange={(event) => chain()?.updateAttributes("table", { breakAcrossPages: event.currentTarget.checked || null }).run()}
            />
            {t("Über Seiten umbrechen")}
          </label>
          <Button label={t("Tabelle löschen")} tip="table.delete" icon={<Trash2 size={16} />} onClick={() => chain()?.deleteTable().run()} />
        </Stack>
      </>
    ), "green");
    add("tablestyle", t("Stil"), <Grid2x2 size={24} />, (
      <Stack>
        {([
          ["grid", t("Gitter (alle Linien)")],
          ["booktabs", t("Professionell (booktabs)")],
          ["plain", t("Ohne Linien")],
        ] as const).map(([style, label]) => (
          <label key={style} className="ribbon-radio" data-tip="table.style">
            <input type="radio" name="table-style" checked={state?.tableStyle === style} onChange={() => actions.setTableStyle(style)} />
            {label}
          </label>
        ))}
      </Stack>
    ));
  }

  if (activeTab === "math") {
    for (const group of mathGroups) add(group.id, group.label, group.icon, group.content, group.tone);
  }

  if (activeTab === "image") {
    const attrs = editor?.getAttributes("image") ?? {};
    // der aktuelle Winkel wird beim Klick gelesen (nicht aus der letzten Darstellung): schnelle Doppelklicks zählen beide
    const rotateImage = (delta: number) => {
      const current = Number(editor?.getAttributes("image").rotate) || 0;
      chain()?.updateAttributes("image", { rotate: (((current + delta) % 360) + 360) % 360 || null }).run();
    };
    add("imagesize", t("Größe"), <Scaling size={24} />, (
      <Stack>
        <Row>
          <label className="ribbon-label">
            {t("Breite")}
            <RibbonNumber
              value={Number(attrs.widthPercent) || 80}
              min={5}
              max={100}
              label={t("Breite")}
              tip="image.width"
              onCommit={(widthPercent) => editor?.chain().updateAttributes("image", { widthPercent }).run()}
            />
            %
          </label>
        </Row>
        <Row>
          {[25, 50, 75, 100].map((value) => (
            <button key={value} type="button" className="ribbon-text-button" data-tip="image.width" onClick={() => chain()?.updateAttributes("image", { widthPercent: value }).run()}>{value}%</button>
          ))}
        </Row>
      </Stack>
    ), "orange");
    add("imageedit", t("Bearbeiten"), <Crop size={24} />, (
      <>
        <Button large label={t("Zuschneiden")} tip="image.crop" icon={<Crop size={24} />} onClick={actions.cropImage} />
        <Stack>
          <Button label={t("Links drehen")} tip="image.rotateLeft" icon={<RotateCcw size={16} />} onClick={() => rotateImage(-90)} />
          <Button label={t("Rechts drehen")} tip="image.rotateRight" icon={<RotateCw size={16} />} onClick={() => rotateImage(90)} />
          <Button label={t("Bearbeitung zurücksetzen")} tip="image.reset" icon={<Eraser size={16} />} disabled={!attrs.rotate && !attrs.crop} onClick={() => chain()?.updateAttributes("image", { rotate: null, crop: "" }).run()} />
        </Stack>
      </>
    ), "orange");
    add("imagecaption", t("Beschriftung"), <Captions size={24} />, (
      <>
        <Button large label={t("Beschriftung und Platzierung")} tip="image.caption" icon={<Captions size={24} />} onClick={actions.editImage} />
        <Button large label={t("Bild ersetzen")} tip="image.replace" icon={<ImagePlus size={24} />} onClick={actions.replaceImage} />
      </>
    ), "orange");
  }

  if (activeTab === "addons") {
    const byGroup = new Map<string, typeof addonEntries>();
    for (const item of addonEntries) {
      const list = byGroup.get(item.entry.group) ?? [];
      list.push(item);
      byGroup.set(item.entry.group, list);
    }
    const commandGroups = new Map(groupCommands(ribbonCommands).map((entry) => [entry.group, entry.commands]));
    for (const group of new Set([...byGroup.keys(), ...commandGroups.keys()])) {
      const items = byGroup.get(group) ?? [];
      add(`addon-${group}`, group, <Puzzle size={24} />, (
        <>
          {(commandGroups.get(group) ?? []).map((command) => {
            const reason = addonCommands.reasonFor(command);
            return (
              <button
                key={command.key}
                type="button"
                className="ribbon-button large addon-button"
                aria-label={command.title}
                data-tip="addon.command"
                data-tip-text={reason ? `${command.addonName}: ${reason}` : `${t("Befehl des Add-ons")} ${command.addonName}`}
                disabled={reason !== null}
                onMouseDown={(event) => event.preventDefault()}
                onClick={() => addonCommands.run(command)}
              >
                <AddonIcon icon={command.icon} icons={command.icons} />
                <span className="ribbon-button-label">{keepEllipsis(command.title)}</span>
              </button>
            );
          })}
          {items.map(({ entry, icons, snippet }) => (
            <button
              key={`${entry.label}-${snippet.id}`}
              type="button"
              className="ribbon-button large addon-button"
              aria-label={entry.label}
              data-tip="addon.snippet"
              data-tip-text={snippet.latex}
              disabled={!visual}
              onMouseDown={(event) => event.preventDefault()}
              onClick={() => actions.insertSnippet(snippet)}
            >
              <AddonIcon icon={entry.icon} icons={icons} />
              <span className="ribbon-button-label">{keepEllipsis(entry.label)}</span>
            </button>
          ))}
        </>
      ));
    }
    add("addon-manage", t("Verwalten"), <Puzzle size={24} />, (
      <Button large label={t("Add-ons verwalten")} tip="addons.manage" icon={<Puzzle size={24} />} onClick={actions.openAddons} />
    ), "violet");
  }

  return (
    <div className="ribbon">
      <RibbonTabs file={{ icon: <FileText size={15} />, onClick: actions.openBackstage }} tabs={tabs} active={activeTab} onSelect={setTab} />
      <RibbonGroups groups={groups} />
    </div>
  );
}
