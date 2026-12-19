/**
 * Folien-Editor: Datenmodell (Spiegel von `src-tauri/src/core/slides.rs`) und
 * reine Geometrie-Hilfen (Raster, Hilfslinien, Größenänderung). Ohne DOM – in
 * Node testbar (`tests/slides.test.mjs`). Alle Maße in Millimetern.
 */
import type { JSONContent } from "@tiptap/core";

export type SlideAspect = "16:9" | "4:3";
export type ElementKind = "text" | "shape" | "image" | "formula" | "tikz" | "table";
export type ShapeKind = "rect" | "roundRect" | "ellipse" | "triangle" | "diamond" | "line" | "arrow";
export type PlaceholderRole = "" | "title" | "subtitle" | "body";

export type SlideElement = {
  id: string;
  kind: ElementKind;
  x: number;
  y: number;
  w: number;
  h: number;
  /** Grad im Uhrzeigersinn */
  rotation: number;
  shape: ShapeKind;
  flipH: boolean;
  flipV: boolean;
  fill: string;
  stroke: string;
  /** pt */
  strokeWidth: number;
  content: JSONContent | null;
  /** pt */
  fontSize: number;
  color: string;
  verticalAlign: "top" | "middle" | "bottom";
  padding: number;
  src: string;
  latex: string;
  role: PlaceholderRole;
  /** Gruppen-Kennung (gemeinsam ausgewählt und bewegt) */
  group?: string;
  /** Lage und Größe gesperrt */
  locked?: boolean;
  /** Schrittweises Aufdecken: ab diesem Klick sichtbar (0/1 = von Anfang an) */
  reveal?: number;
  /** Platzhalter des Layouts, dessen Lage und Format übernommen werden */
  inherit?: string;
  /** Diagramm/Skizze (`tikz`): Code der Bildumgebung; `src` hält die Vorschau */
  code?: string;
  environment?: "tikzpicture" | "circuitikz";
  /** Tabelle (`table`): Zeilen mit Zellentexten */
  cells?: string[][];
  header?: boolean;
};

export type SlideFooter = { number: boolean; date: boolean; text: string };

/** Folienmaster: Platzhalter (werden je Folie ausgefüllt), feste Elemente und Fußzeile. */
export type SlideLayout = { id: string; name: string; placeholders: SlideElement[]; fixed: SlideElement[]; footer: SlideFooter };

export type Slide = {
  id: string;
  /** Kennung des Layouts (leer: ohne) */
  layout: string;
  background: string;
  notes: string;
  hidden: boolean;
  elements: SlideElement[];
  /** Beamer-Dokument: wörtlicher Rahmen `\begin{frame}…\end{frame}` (sonst nicht gesetzt) */
  frame?: string;
  /** Beamer-Dokument: wörtlicher Text zwischen der vorigen Folie und diesem Rahmen */
  before?: string;
};

export type SlideTheme = { background: string; textColor: string; accent: string; font: "sans" | "serif" };
export type SlideGrid = { size: number; snap: boolean; show: boolean; guides: boolean };

export type SlideDeck = {
  format: "visutex-slides";
  version: 2;
  title: string;
  subtitle: string;
  author: string;
  date: string;
  language: string;
  aspect: SlideAspect;
  theme: SlideTheme;
  grid: SlideGrid;
  layouts: SlideLayout[];
  slides: Slide[];
  /** Gesetzt bei geöffneten fremden Beamer-Dokumenten: Präambel und Rest bleiben wörtlich */
  beamer?: { preamble: string; tail: string; sourceDir: string };
};

/** Offene Präsentation im Folien-Editor (bleibt beim Schließen des Editors erhalten). */
export type SlidesSession = { deck: SlideDeck; path: string | null; dirty: boolean };

/** Titel einer Beamer-Folie für die Vorschau: `\begin{frame}{Titel}` bzw. `\frametitle{Titel}`. */
export function frameTitle(frame: string): string {
  const head = frame.match(/^\\begin\{frame\}\s*(?:<[^>]*>)?\s*(?:\[[^\]]*\])?\s*\{([^{}]*)\}/);
  const title = head?.[1] ?? frame.match(/\\frametitle(?:\[[^\]]*\])?\{([^{}]*)\}/)?.[1] ?? "";
  return title.replace(/\s+/g, " ").trim();
}

/** Zeile (1-basiert), in der der Rahmen der Folie `index` im erzeugten LaTeX beginnt – wie `core::beamer::deck_to_latex`. */
export function frameLine(deck: SlideDeck, index: number): number | null {
  if (!deck.beamer || deck.slides[index]?.hidden) return null;
  const before = deck.slides
    .slice(0, index + 1)
    .map((slide, position) => (slide.before ?? "") + (position < index && !slide.hidden ? (slide.frame ?? "") : ""))
    .join("");
  return (deck.beamer.preamble + before).split("\n").length;
}

/** Neue Folie eines Beamer-Dokuments (nur Rahmen-Code, kein freies Layout). */
export function createFrameSlide(): Slide {
  return { id: uid("s"), layout: "", background: "", notes: "", hidden: false, elements: [], frame: "\\begin{frame}{Titel}\n  \n\\end{frame}", before: "\n" };
}

/** Neue Präsentation: mit Titelfolie (Standard) oder einer leeren Folie. */
export function newSlidesSession(layout: "title" | "blank" = "title"): SlidesSession {
  const deck = createDeck();
  if (layout === "blank") deck.slides = [createSlide("blank", deck.aspect)];
  return { deck, path: null, dirty: false };
}

/** Dateibefehle des Folien-Editors für den gemeinsamen Datei-Bereich. */
export type SlideFileActions = {
  save: (saveAs: boolean) => Promise<boolean>;
  exportPdf: () => Promise<void>;
  exportLatex: () => Promise<void>;
  /** Fragt bei ungespeicherten Änderungen nach (Speichern/Verwerfen/Abbrechen). */
  confirmDiscard: () => Promise<boolean>;
  /** Ersetzt die Präsentation (neu/geöffnet) und leert den Rückgängig-Verlauf. */
  replace: (session: SlidesSession) => void;
  updateMeta: (patch: Partial<Pick<SlideDeck, "title" | "subtitle" | "author" | "date" | "language">>) => void;
};

export type Box = { x: number; y: number; w: number; h: number };
export type Guide = { orientation: "vertical" | "horizontal"; position: number };

/** 1 pt in mm */
export const PT = 25.4 / 72;

export function slideSize(aspect: SlideAspect): { w: number; h: number } {
  return aspect === "4:3" ? { w: 128, h: 96 } : { w: 160, h: 90 };
}

let sequence = 0;
export function uid(prefix: string): string {
  sequence += 1;
  return `${prefix}${Date.now().toString(36)}${sequence.toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

export function createElement(kind: ElementKind, patch: Partial<SlideElement> = {}): SlideElement {
  return {
    id: uid("e"),
    kind,
    x: 10,
    y: 10,
    w: 60,
    h: 20,
    rotation: 0,
    shape: "rect",
    flipH: false,
    flipV: false,
    fill: "",
    stroke: "",
    strokeWidth: 1,
    content: null,
    fontSize: 18,
    color: "",
    verticalAlign: "top",
    padding: 2,
    src: "",
    latex: "",
    role: "",
    ...patch,
  };
}

/** Textinhalt (Tiptap-JSON) aus einfachen Absätzen bzw. einer Aufzählung. */
export function textContent(paragraphs: string[], options: { align?: "left" | "center" | "right"; bold?: boolean; list?: boolean } = {}): JSONContent {
  const paragraph = (text: string): JSONContent => ({
    type: "paragraph",
    ...(options.align && options.align !== "left" ? { attrs: { textAlign: options.align } } : {}),
    ...(text ? { content: [{ type: "text", text, ...(options.bold ? { marks: [{ type: "bold" }] } : {}) }] } : {}),
  });
  if (options.list) {
    return { type: "doc", content: [{ type: "bulletList", content: paragraphs.map((text) => ({ type: "listItem", content: [paragraph(text)] })) }] };
  }
  return { type: "doc", content: (paragraphs.length ? paragraphs : [""]).map(paragraph) };
}

/** Enthält der Textinhalt sichtbaren Text oder Formeln? */
export function hasText(content: JSONContent | null | undefined): boolean {
  if (!content) return false;
  if (typeof content.text === "string" && content.text.trim()) return true;
  if (content.type === "inlineMath") return true;
  return (content.content ?? []).some(hasText);
}

export type LayoutId = "title" | "titleContent" | "twoContent" | "titleOnly" | "section" | "blank";

export const LAYOUTS: Array<{ id: LayoutId; label: string }> = [
  { id: "title", label: "Titelfolie" },
  { id: "titleContent", label: "Titel und Inhalt" },
  { id: "twoContent", label: "Zwei Inhalte" },
  { id: "titleOnly", label: "Nur Titel" },
  { id: "section", label: "Abschnitt" },
  { id: "blank", label: "Leer" },
];

/** Platzhalter eines Standardlayouts (Textfelder ohne Inhalt) mit festen Kennungen. */
function defaultPlaceholders(layout: LayoutId, aspect: SlideAspect): SlideElement[] {
  const { w, h } = slideSize(aspect);
  const margin = 10;
  const elements: SlideElement[] = [];
  const title = (patch: Partial<SlideElement>) =>
    elements.push(createElement("text", { id: "title", role: "title", fontSize: 28, verticalAlign: "middle", content: textContent([""]), ...patch }));
  const body = (patch: Partial<SlideElement>) =>
    elements.push(createElement("text", { id: "body", role: "body", fontSize: 18, content: textContent([""], { list: true }), ...patch }));
  switch (layout) {
    case "title":
      title({ x: margin * 1.5, y: h * 0.28, w: w - margin * 3, h: h * 0.24, fontSize: 36, verticalAlign: "bottom", content: textContent([""], { align: "center" }) });
      elements.push(
        createElement("text", { id: "subtitle", role: "subtitle", x: margin * 2.5, y: h * 0.55, w: w - margin * 5, h: h * 0.16, fontSize: 20, content: textContent([""], { align: "center" }) }),
      );
      break;
    case "titleContent":
      title({ x: margin, y: 6, w: w - 2 * margin, h: 15 });
      body({ x: margin, y: 24, w: w - 2 * margin, h: h - 24 - margin });
      break;
    case "twoContent": {
      const column = (w - 2 * margin - 6) / 2;
      title({ x: margin, y: 6, w: w - 2 * margin, h: 15 });
      body({ x: margin, y: 24, w: column, h: h - 24 - margin });
      body({ id: "body2", x: margin + column + 6, y: 24, w: column, h: h - 24 - margin });
      break;
    }
    case "titleOnly":
      title({ x: margin, y: 6, w: w - 2 * margin, h: 15 });
      break;
    case "section":
      title({ x: margin * 1.5, y: h * 0.38, w: w - margin * 3, h: h * 0.2, fontSize: 32, verticalAlign: "middle", content: textContent([""], { align: "center" }) });
      break;
    case "blank":
      break;
  }
  return elements;
}

const emptyFooter = (): SlideFooter => ({ number: false, date: false, text: "" });

export function createLayouts(aspect: SlideAspect): SlideLayout[] {
  return LAYOUTS.map(({ id, label }) => ({ id, name: label, placeholders: defaultPlaceholders(id, aspect), fixed: [], footer: emptyFooter() }));
}

/** Kopie eines Platzhalters für eine Folie: eigene Kennung, erbt vom Layout. */
function fromPlaceholder(placeholder: SlideElement): SlideElement {
  return { ...structuredClone(placeholder), id: uid("e"), inherit: placeholder.id };
}

/** Neue Folie mit den Platzhaltern des Layouts (`layouts`: die der Präsentation). */
export function createSlide(layout: string, aspect: SlideAspect, layouts?: SlideLayout[]): Slide {
  const definition = layouts?.find((item) => item.id === layout) ?? createLayouts(aspect).find((item) => item.id === layout);
  return { id: uid("s"), layout: definition?.id ?? "", background: "", notes: "", hidden: false, elements: (definition?.placeholders ?? []).map(fromPlaceholder) };
}

/**
 * Anderes Layout für eine Folie: Inhalte wandern nach Rolle (Titel zu Titel, erster Inhalt zum
 * ersten …) in die neuen Platzhalter; was keinen Platz findet, bleibt stehen. Leere alte
 * Platzhalter entfallen.
 */
export function changeLayout(slide: Slide, layout: SlideLayout): Slide {
  const rest = [...slide.elements];
  const placed = layout.placeholders.map((placeholder) => {
    const index = rest.findIndex((element) => element.role === placeholder.role && element.role !== "" && hasText(element.content));
    const fresh = fromPlaceholder(placeholder);
    if (index < 0) return fresh;
    const [old] = rest.splice(index, 1);
    return { ...fresh, id: old.id, content: old.content };
  });
  return { ...slide, layout: layout.id, elements: [...rest.filter((element) => !(element.role && !hasText(element.content))), ...placed] };
}

// ---------------------------------------------------------------- Folienmaster

const MASTER_PREFIX = "layout:";

export function isMasterSlide(slide: Slide): boolean {
  return slide.id.startsWith(MASTER_PREFIX);
}

/**
 * Ansicht zum Bearbeiten des Masters: jedes Layout als „Folie“ aus seinen Platzhaltern und
 * festen Elementen. So wirken alle Werkzeuge des Editors auch auf den Master.
 */
export function masterDeck(deck: SlideDeck): SlideDeck {
  return {
    ...deck,
    slides: deck.layouts.map((layout) => ({
      id: `${MASTER_PREFIX}${layout.id}`,
      layout: layout.id,
      background: "",
      notes: "",
      hidden: false,
      elements: [...layout.placeholders, ...layout.fixed],
    })),
  };
}

/**
 * Übernimmt geänderte Werte eines Platzhalters in eine Folie, soweit sie dort noch den alten
 * Werten entsprechen (sonst hat der Nutzer sie überschrieben).
 */
function inherit(element: SlideElement, before: SlideElement, after: SlideElement): SlideElement {
  const result = { ...element } as Record<string, unknown>;
  const groups: Array<Array<keyof SlideElement>> = [["x", "y", "w"], ["h"], ["fontSize"], ["color"], ["verticalAlign"], ["padding"], ["fill"], ["stroke"], ["rotation"]];
  for (const keys of groups) {
    if (keys.every((key) => element[key] === before[key])) for (const key of keys) result[key] = after[key];
  }
  return result as SlideElement;
}

/** Änderungen aus der Master-Ansicht in die Präsentation übernehmen. */
export function applyMaster(deck: SlideDeck, edited: SlideDeck): SlideDeck {
  const layouts = deck.layouts.map((layout) => {
    const view = edited.slides.find((slide) => slide.id === `${MASTER_PREFIX}${layout.id}`);
    if (!view) return layout;
    const footer = edited.layouts.find((item) => item.id === layout.id);
    return {
      ...layout,
      name: footer?.name ?? layout.name,
      footer: footer?.footer ?? layout.footer,
      placeholders: view.elements.filter((element) => element.role !== ""),
      fixed: view.elements.filter((element) => element.role === ""),
    };
  });
  const slides = deck.slides.map((slide) => {
    const before = deck.layouts.find((layout) => layout.id === slide.layout);
    const after = layouts.find((layout) => layout.id === slide.layout);
    if (!before || !after || before === after) return slide;
    return {
      ...slide,
      elements: slide.elements.map((element) => {
        const old = before.placeholders.find((item) => item.id === element.inherit);
        const next = after.placeholders.find((item) => item.id === element.inherit);
        return old && next && old !== next ? inherit(element, old, next) : element;
      }),
    };
  });
  return { ...edited, layouts, slides };
}

export function createDeck(): SlideDeck {
  return {
    format: "visutex-slides",
    version: 2,
    title: "",
    subtitle: "",
    author: "",
    date: "",
    language: "ngerman",
    aspect: "16:9",
    theme: { background: "#ffffff", textColor: "#1f2937", accent: "#2563eb", font: "sans" },
    grid: { size: 5, snap: true, show: true, guides: true },
    layouts: createLayouts("16:9"),
    slides: [createSlide("title", "16:9")],
  };
}

function normalizeLayouts(raw: Partial<SlideLayout>[] | undefined, aspect: SlideAspect): SlideLayout[] {
  if (!raw?.length) return createLayouts(aspect);
  const elements = (list: SlideElement[] | undefined) => (list ?? []).map((item) => createElement(item.kind ?? "text", { ...item, id: item.id || uid("e") }));
  return raw.map((layout) => ({
    id: layout.id || uid("l"),
    name: layout.name ?? "",
    placeholders: elements(layout.placeholders),
    fixed: elements(layout.fixed),
    footer: { ...emptyFooter(), ...(layout.footer ?? {}) },
  }));
}

/** Ergänzt fehlende Felder (Dateien älterer Versionen bzw. von Hand bearbeitet). */
export function normalizeDeck(raw: Partial<SlideDeck>): SlideDeck {
  const base = createDeck();
  const deck: SlideDeck = {
    ...base,
    ...raw,
    format: "visutex-slides",
    version: 2,
    aspect: raw.aspect === "4:3" ? "4:3" : "16:9",
    theme: { ...base.theme, ...(raw.theme ?? {}) },
    grid: { ...base.grid, ...(raw.grid ?? {}) },
    layouts: normalizeLayouts(raw.layouts, raw.aspect === "4:3" ? "4:3" : "16:9"),
    slides: (raw.slides ?? base.slides).map((slide) => ({
      id: slide.id || uid("s"),
      // ältere Dateien kennen keine Layouts: ohne Bindung bleiben die Folien unverändert
      layout: slide.layout ?? "",
      background: slide.background ?? "",
      notes: slide.notes ?? "",
      hidden: Boolean(slide.hidden),
      ...(typeof slide.frame === "string" && slide.frame ? { frame: slide.frame, before: slide.before ?? "" } : {}),
      elements: (slide.elements ?? []).map((item) => createElement(item.kind ?? "text", { ...item, id: item.id || uid("e") })),
    })),
  };
  if (deck.slides.length === 0) deck.slides = [createSlide("blank", deck.aspect)];
  return deck;
}

// ---------------------------------------------------------------- Geometrie

export function snapToGrid(value: number, grid: number): number {
  if (!(grid > 0)) return value;
  return Math.round(value / grid) * grid;
}

export function round(value: number, digits = 2): number {
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

/** Umschließendes Rechteck mehrerer Elemente (ohne Drehung). */
export function boundsOf(boxes: Box[]): Box {
  if (boxes.length === 0) return { x: 0, y: 0, w: 0, h: 0 };
  const left = Math.min(...boxes.map((box) => box.x));
  const top = Math.min(...boxes.map((box) => box.y));
  const right = Math.max(...boxes.map((box) => box.x + box.w));
  const bottom = Math.max(...boxes.map((box) => box.y + box.h));
  return { x: left, y: top, w: right - left, h: bottom - top };
}

type SnapContext = {
  /** Rasterweite (null = kein Rasterfang) */
  grid: number | null;
  /** Hilfslinien an Folienrändern/-mitte und anderen Elementen */
  guides: boolean;
  targets: Box[];
  slide: { w: number; h: number };
  /** Fangradius in mm */
  threshold: number;
};

function bestSnap(candidates: number[], lines: number[], threshold: number): { offset: number; line: number } | null {
  let best: { offset: number; line: number } | null = null;
  for (const candidate of candidates) {
    for (const line of lines) {
      const offset = line - candidate;
      if (Math.abs(offset) <= threshold && (!best || Math.abs(offset) < Math.abs(best.offset))) best = { offset, line };
    }
  }
  return best;
}

/**
 * Verschiebung einer Auswahl (`box` = Ausgangslage) um `dx`/`dy` mit Fang:
 * Hilfslinien (Kanten/Mitten der Folie und anderer Elemente) haben Vorrang,
 * sonst rastet die linke/obere Kante im Raster ein.
 */
export function snapMove(box: Box, dx: number, dy: number, context: SnapContext): { dx: number; dy: number; guides: Guide[] } {
  const moved = { ...box, x: box.x + dx, y: box.y + dy };
  const guides: Guide[] = [];
  let resultX = dx;
  let resultY = dy;
  let snappedX = false;
  let snappedY = false;
  if (context.guides) {
    const verticalLines = [0, context.slide.w / 2, context.slide.w, ...context.targets.flatMap((target) => [target.x, target.x + target.w / 2, target.x + target.w])];
    const horizontalLines = [0, context.slide.h / 2, context.slide.h, ...context.targets.flatMap((target) => [target.y, target.y + target.h / 2, target.y + target.h])];
    const snapX = bestSnap([moved.x, moved.x + moved.w / 2, moved.x + moved.w], verticalLines, context.threshold);
    const snapY = bestSnap([moved.y, moved.y + moved.h / 2, moved.y + moved.h], horizontalLines, context.threshold);
    if (snapX) {
      resultX += snapX.offset;
      snappedX = true;
      guides.push({ orientation: "vertical", position: snapX.line });
    }
    if (snapY) {
      resultY += snapY.offset;
      snappedY = true;
      guides.push({ orientation: "horizontal", position: snapY.line });
    }
  }
  if (context.grid) {
    if (!snappedX) resultX = snapToGrid(box.x + dx, context.grid) - box.x;
    if (!snappedY) resultY = snapToGrid(box.y + dy, context.grid) - box.y;
  }
  return { dx: round(resultX), dy: round(resultY), guides };
}

export type Handle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

/**
 * Neue Größe beim Ziehen eines Anfassers (ungedrehte Elemente). `keepAspect`:
 * Seitenverhältnis halten (Umschalt bzw. Bilder an Ecken). Rasterfang wirkt auf
 * die gezogene Kante.
 */
export function resizeBox(start: Box, handle: Handle, dx: number, dy: number, options: { keepAspect: boolean; grid: number | null; min: number }): Box {
  let left = start.x;
  let top = start.y;
  let right = start.x + start.w;
  let bottom = start.y + start.h;
  const snap = (value: number) => (options.grid ? snapToGrid(value, options.grid) : value);
  if (handle.includes("w")) left = snap(left + dx);
  if (handle.includes("e")) right = snap(right + dx);
  if (handle.includes("n")) top = snap(top + dy);
  if (handle.includes("s")) bottom = snap(bottom + dy);
  if (right - left < options.min) {
    if (handle.includes("w")) left = right - options.min;
    else right = left + options.min;
  }
  if (bottom - top < options.min) {
    if (handle.includes("n")) top = bottom - options.min;
    else bottom = top + options.min;
  }
  let w = right - left;
  let h = bottom - top;
  if (options.keepAspect && start.w > 0 && start.h > 0 && handle.length === 2) {
    const ratio = start.w / start.h;
    if (w / h > ratio) w = h * ratio;
    else h = w / ratio;
    if (handle.includes("w")) left = right - w;
    if (handle.includes("n")) top = bottom - h;
  }
  return { x: round(left), y: round(top), w: round(w), h: round(h) };
}

/** Kopien mit neuen IDs, versetzt um `offset` mm: Gruppen bleiben unter sich, Kopien sind entsperrt. */
export function cloneElements(elements: SlideElement[], offset: number): SlideElement[] {
  const groups = new Map<string, string>();
  return elements.map((item) => {
    const copy: SlideElement = { ...structuredClone(item), id: uid("e"), x: round(item.x + offset), y: round(item.y + offset) };
    if (item.group) {
      if (!groups.has(item.group)) groups.set(item.group, uid("g"));
      copy.group = groups.get(item.group);
    }
    delete copy.locked;
    return copy;
  });
}

// ---------------------------------------------------------------- Gruppen und Sperren

/** Die Auswahl samt aller Elemente ihrer Gruppen (in Ebenen-Reihenfolge). */
export function withGroups(elements: SlideElement[], ids: string[]): string[] {
  const groups = new Set(elements.filter((item) => ids.includes(item.id) && item.group).map((item) => item.group));
  return elements.filter((item) => ids.includes(item.id) || (item.group && groups.has(item.group))).map((item) => item.id);
}

/** Die ausgewählten Elemente (samt ihrer bisherigen Gruppen) zu einer Gruppe verbinden. */
export function groupElements(elements: SlideElement[], ids: string[]): SlideElement[] {
  const members = new Set(withGroups(elements, ids));
  if (members.size < 2) return elements;
  const group = uid("g");
  return elements.map((item) => (members.has(item.id) ? { ...item, group } : item));
}

export function ungroupElements(elements: SlideElement[], ids: string[]): SlideElement[] {
  const members = new Set(withGroups(elements, ids));
  return elements.map((item) => {
    if (!members.has(item.id) || !item.group) return item;
    const { group: _removed, ...rest } = item;
    return rest;
  });
}

/** Gleiche Breite bzw. Höhe wie das zuerst ausgewählte Element; gesperrte bleiben. */
export function matchSize(elements: SlideElement[], ids: string[], dimension: "w" | "h"): SlideElement[] {
  const reference = elements.find((item) => item.id === ids[0]);
  if (!reference) return elements;
  return elements.map((item) => (ids.includes(item.id) && !item.locked && item.id !== reference.id ? { ...item, [dimension]: reference[dimension] } : item));
}

// ---------------------------------------------------------------- Ausrichten

/** Was sich gemeinsam bewegt: eine Gruppe oder ein einzelnes Element. */
function units(elements: SlideElement[], ids: string[]): Array<{ ids: string[]; box: Box; locked: boolean }> {
  const byKey = new Map<string, SlideElement[]>();
  for (const item of elements) {
    if (!ids.includes(item.id)) continue;
    const key = item.group || item.id;
    byKey.set(key, [...(byKey.get(key) ?? []), item]);
  }
  return [...byKey.values()].map((members) => ({ ids: members.map((item) => item.id), box: boundsOf(members), locked: members.some((item) => item.locked) }));
}

function shift(elements: SlideElement[], offsets: Map<string, { dx: number; dy: number }>): SlideElement[] {
  return elements.map((item) => {
    const offset = offsets.get(item.id);
    return offset ? { ...item, x: round(item.x + offset.dx), y: round(item.y + offset.dy) } : item;
  });
}

/** Ausrichten an der Folie (eine Einheit) bzw. an der Auswahl (mehrere). */
export type Alignment = "left" | "center" | "right" | "top" | "middle" | "bottom";

export function alignElements(elements: SlideElement[], ids: string[], alignment: Alignment, slide: { w: number; h: number }): SlideElement[] {
  const selected = units(elements, ids);
  const frame = selected.length > 1 ? boundsOf(selected.map((unit) => unit.box)) : { x: 0, y: 0, w: slide.w, h: slide.h };
  const offsets = new Map<string, { dx: number; dy: number }>();
  for (const { ids: members, box, locked } of selected) {
    if (locked) continue;
    let dx = 0;
    let dy = 0;
    if (alignment === "left") dx = frame.x - box.x;
    else if (alignment === "center") dx = frame.x + (frame.w - box.w) / 2 - box.x;
    else if (alignment === "right") dx = frame.x + frame.w - box.w - box.x;
    else if (alignment === "top") dy = frame.y - box.y;
    else if (alignment === "middle") dy = frame.y + (frame.h - box.h) / 2 - box.y;
    else dy = frame.y + frame.h - box.h - box.y;
    for (const id of members) offsets.set(id, { dx, dy });
  }
  return shift(elements, offsets);
}

/** Gleichmäßig verteilen (mindestens drei Einheiten). */
export function distributeElements(elements: SlideElement[], ids: string[], axis: "horizontal" | "vertical"): SlideElement[] {
  const selected = units(elements, ids);
  if (selected.length < 3) return elements;
  const key = axis === "horizontal" ? "x" : "y";
  const size = axis === "horizontal" ? "w" : "h";
  const sorted = [...selected].sort((a, b) => a.box[key] - b.box[key]);
  const first = sorted[0].box;
  const last = sorted[sorted.length - 1].box;
  const total = sorted.reduce((sum, unit) => sum + unit.box[size], 0);
  const gap = (last[key] + last[size] - first[key] - total) / (sorted.length - 1);
  const offsets = new Map<string, { dx: number; dy: number }>();
  let cursor = first[key];
  for (const unit of sorted) {
    const delta = unit.locked ? 0 : cursor - unit.box[key];
    for (const id of unit.ids) offsets.set(id, axis === "horizontal" ? { dx: delta, dy: 0 } : { dx: 0, dy: delta });
    cursor += unit.box[size] + gap;
  }
  return shift(elements, offsets);
}

/** Ebenen: in den Vordergrund/Hintergrund, eine Ebene nach vorn/hinten. */
export function reorderElements(elements: SlideElement[], ids: string[], direction: "front" | "back" | "forward" | "backward"): SlideElement[] {
  const selected = elements.filter((item) => ids.includes(item.id));
  const others = elements.filter((item) => !ids.includes(item.id));
  if (direction === "front") return [...others, ...selected];
  if (direction === "back") return [...selected, ...others];
  const result = [...elements];
  const indices = result.map((item, index) => (ids.includes(item.id) ? index : -1)).filter((index) => index >= 0);
  if (direction === "forward") {
    for (const index of indices.reverse()) {
      if (index < result.length - 1 && !ids.includes(result[index + 1].id)) [result[index], result[index + 1]] = [result[index + 1], result[index]];
    }
  } else {
    for (const index of indices) {
      if (index > 0 && !ids.includes(result[index - 1].id)) [result[index], result[index - 1]] = [result[index - 1], result[index]];
    }
  }
  return result;
}
