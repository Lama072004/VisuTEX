/**
 * Fenster-Seite der Add-on-Host-API (Plan R1, Vertrag A.4.2b): führt die Primitive aus, die Rust
 * (`src-tauri/src/addon_runtime/bridge.rs`) über das Ereignis `addon-request` schickt, und antwortet
 * mit `addon_respond`. Rust entscheidet und rechnet (Blockliste, Fragment-Import, Treffer); hier wird
 * nur gelesen, Positionen abgebildet und angewandt – jede Änderung als **ein** Undo-Schritt, erst nach
 * Prüfung von Revision und Frist.
 *
 * Ohne React und ohne Tauri: alles Fensterspezifische kommt über `HostDeps` (testbar in Node mit einem
 * ProseMirror-Zustand, `tests/addon-host-bridge.test.mjs`).
 */
import { Fragment, Slice } from "@tiptap/pm/model";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Selection, TextSelection } from "@tiptap/pm/state";
import type { EditorState, Transaction } from "@tiptap/pm/state";
import { closeHistory } from "@tiptap/pm/history";
import type { JSONContent } from "@tiptap/core";

/** Umschlag einer Anfrage (Ereignis `addon-request`). */
export type AddonRequest = {
  requestId: string;
  addonId: string;
  addonName: string;
  method: string;
  params: Record<string, unknown>;
  /** Anwenden nur bis zu diesem Zeitpunkt (ms seit 1970); `null` = Primitiv mit Nutzerdialog */
  deadline: number | null;
};

export type AddonError = { code: string; message: string; data?: unknown };
export type AddonPayload = { ok: true; result: unknown } | { ok: false; error: AddonError };

/** Was die Brücke vom Editor braucht (Tiptap-Editor oder Attrappe im Test). */
export type EditorLike = {
  state: EditorState;
  view: { dispatch: (tr: Transaction) => void; focus?: () => void };
};

/** Bearbeitung in UTF-16-Versätzen des Monaco-Texts. */
export type CodeEdit = { from: number; to: number; text: string };

/** Zugang zur Code-Ansicht (Monaco, `CodeViewHandle`). */
export type CodeAccess = {
  getValue: () => string;
  applyEdits: (edits: CodeEdit[]) => boolean;
  getSelection: () => { from: number; to: number };
  setSelection: (from: number, to: number) => void;
};

/** Zustand des Fensters, den die Momentaufnahme braucht. */
export type HostState = {
  mode: "visual" | "code";
  slidesOpen: boolean;
  path: string | null;
  projectRoot: string | null;
  /** Per \input/\include eingebundene Teildateien (relativ zum Projektordner), im Fenster-Text enthalten */
  includedFiles?: string[];
  saved: boolean;
  dirty: boolean;
  settings: unknown;
  customPreamble: string | null;
  /** Exakter Quelltext zum visuellen Dokument (`docCode`), sonst `null` */
  docCode: string | null;
  /** Text der Code-Ansicht, falls Monaco (noch) nicht da ist */
  codeText: string;
};

export type HostDeps = {
  editor: () => EditorLike | null;
  code: () => CodeAccess | null;
  state: () => HostState;
  /** Tiptap-JSON ohne Vorschaubilder */
  stripPreviews: (doc: JSONContent) => JSONContent;
  respond: (requestId: string, payload: AddonPayload) => unknown;
  markDirty: () => void;
  /** Wie Strg+S; `null` = abgebrochen */
  save: () => Promise<{ path: string; kind: string } | null>;
  /** Vorschau beim Ersetzen: `true` = übernehmen */
  confirmReplace: (addonName: string, count: number) => Promise<boolean>;
  notify: (message: string) => void;
  t: (text: string) => string;
  /** Geänderte Blöcke kurz markieren (Dokumentpositionen vor den Blöcken) */
  flash?: (positions: number[]) => void;
  now?: () => number;
  /**
   * Weitere Primitive (Kompilieren, Oberfläche – `useAddonHost`): Ergebnis bzw. Fehler (`HostError`),
   * `undefined` = unbekannt. `isCancelled` meldet ein `addon-cancel` dieser Anfrage.
   */
  extra?: (request: AddonRequest, isCancelled: () => boolean) => Promise<unknown> | undefined;
  /** Rust hat die Anfrage abgebrochen (z. B. Dialog schließen) */
  onCancel?: (requestId: string) => void;
};

export const ADDON_META = "visutexAddon";
/** Höchstens ein Hinweis „… hat das Dokument geändert“ je Add-on in dieser Zeit */
export const HINT_INTERVAL_MS = 3000;

export class HostError extends Error {
  code: string;
  data?: unknown;
  constructor(code: string, message: string, data?: unknown) {
    super(message);
    this.code = code;
    this.data = data;
  }
}

// ---------------------------------------------------------------- Klartext ↔ Positionen

/**
 * Klartext eines obersten Blocks wie `analysis::plain_text` in Rust (Text, Abkürzung = Kurzform,
 * harter Umbruch = „\n“, Kinder eines Containers mit „\n“ verbunden, außer wenn das erste Kind Text
 * oder ein harter Umbruch ist) und je UTF-16-Einheit die Dokumentposition davor. `editable` = die
 * Einheit stammt aus einem Textknoten (nur solche Treffer dürfen ersetzt werden).
 */
export type BlockTextMap = { text: string; pos: number[]; editable: boolean[]; start: number; end: number };

export function blockTextMap(doc: PMNode, block: number): BlockTextMap | null {
  if (block < 0 || block >= doc.childCount) return null;
  let start = 0;
  for (let index = 0; index < block; index += 1) start += doc.child(index).nodeSize;
  const node = doc.child(block);
  const map: BlockTextMap = { text: "", pos: [], editable: [], start, end: start + (node.isLeaf ? 0 : 1) };
  const push = (text: string, pos: number, editable: boolean) => {
    for (let index = 0; index < text.length; index += 1) {
      map.text += text[index];
      map.pos.push(editable ? pos + index : pos);
      map.editable.push(editable);
    }
  };
  const walk = (current: PMNode, pos: number) => {
    if (current.isText) {
      push(current.text ?? "", pos, true);
      map.end = pos + (current.text ?? "").length;
      return;
    }
    if (current.type.name === "acronym" || current.type.name === "glossaryTerm") {
      push(String(current.attrs.short ?? current.attrs.name ?? ""), pos, false);
      map.end = pos + current.nodeSize;
      return;
    }
    if (current.type.name === "hardBreak") {
      push("\n", pos, false);
      map.end = pos + current.nodeSize;
      return;
    }
    const first = current.firstChild;
    const inline = !!first && (first.isText || first.type.name === "hardBreak");
    let index = 0;
    current.forEach((child, offset) => {
      const childPos = pos + 1 + offset;
      if (index > 0 && !inline) push("\n", childPos, false);
      walk(child, childPos);
      index += 1;
    });
  };
  walk(node, start);
  return map;
}

/** Dokumentposition zu `{block, offset}` (Offset in UTF-16-Einheiten des Klartexts). */
export function positionFor(doc: PMNode, block: number, offset: number): number | null {
  const map = blockTextMap(doc, block);
  if (!map || offset < 0 || offset > map.text.length) return null;
  if (offset === map.text.length) return map.end;
  return map.pos[offset];
}

/** `{block, offset}` zu einer Dokumentposition (Atome zählen nicht als Text). */
export function offsetFor(doc: PMNode, pos: number): { block: number; offset: number } {
  const clamped = Math.max(0, Math.min(pos, doc.content.size));
  const block = Math.min(doc.resolve(clamped).index(0), Math.max(0, doc.childCount - 1));
  const map = blockTextMap(doc, block);
  if (!map) return { block, offset: 0 };
  let offset = map.text.length;
  for (let index = 0; index < map.pos.length; index += 1) {
    if (map.pos[index] >= clamped) {
      offset = index;
      break;
    }
  }
  return { block, offset };
}

/** Code-Ansicht: Versatz ↔ {line, column} (1-basiert, UTF-16 wie Monaco). */
export function codeOffset(text: string, line: number, column: number): number | null {
  if (line < 1 || column < 1) return null;
  let start = 0;
  for (let current = 1; current < line; current += 1) {
    const next = text.indexOf("\n", start);
    if (next < 0) return null;
    start = next + 1;
  }
  const end = text.indexOf("\n", start);
  const lineEnd = end < 0 ? text.length : end;
  return Math.min(start + column - 1, lineEnd);
}

export function codePosition(text: string, offset: number): { line: number; column: number } {
  const before = text.slice(0, Math.max(0, Math.min(offset, text.length)));
  const lines = before.split("\n");
  return { line: lines.length, column: (lines[lines.length - 1]?.length ?? 0) + 1 };
}

function blockStartPos(doc: PMNode, block: number): number {
  let pos = 0;
  for (let index = 0; index < block && index < doc.childCount; index += 1) pos += doc.child(index).nodeSize;
  return pos;
}

// ---------------------------------------------------------------- Brücke

export type HostBridge = {
  /** Anfrage ausführen und beantworten */
  handle: (request: AddonRequest) => Promise<void>;
  /** Rust hat die Anfrage abgebrochen (`addon-cancel`) */
  cancel: (requestId: string) => void;
  /** Dokument/Code/Ansicht geändert (vom Hook bei jeder solchen Änderung aufgerufen) */
  bump: () => void;
  revision: () => number;
};

const MUTATING = new Set(["applyBlocks", "insertContent", "editCode", "replaceRanges"]);

export function createHostBridge(deps: HostDeps): HostBridge {
  let revision = 1;
  let queue: Promise<void> = Promise.resolve();
  const cancelled = new Set<string>();
  const lastHint = new Map<string, number>();
  const now = () => (deps.now ? deps.now() : Date.now());

  const editorOrFail = (): EditorLike => {
    const editor = deps.editor();
    if (!editor) throw new HostError("NoDocumentWindow", "Der Editor ist noch nicht bereit.", { retry: true });
    return editor;
  };

  const selectionId = (): string => {
    const state = deps.state();
    if (state.mode === "code") {
      const selection = deps.code()?.getSelection() ?? { from: 0, to: 0 };
      return `c-${revision}-${selection.from}-${selection.to}`;
    }
    const editor = deps.editor();
    const selection = editor?.state.selection;
    return `v-${revision}-${selection?.anchor ?? 0}-${selection?.head ?? 0}`;
  };

  const codeText = (): string => deps.code()?.getValue() ?? deps.state().codeText;

  // ------------------------------------------------------------ Lesen

  const visualSelection = (editor: EditorLike) => {
    const { doc, selection } = editor.state;
    // Mit den umgebenden Blöcken (offener Ausschnitt), damit Rust ihn als Dokument exportieren kann
    const slice = selection.content();
    const head = Math.max(0, Math.min(selection.head, doc.content.size));
    const cursorBlock = Math.min(doc.resolve(head).index(0), Math.max(0, doc.childCount - 1));
    return {
      empty: selection.empty,
      from: offsetFor(doc, selection.from),
      to: offsetFor(doc, selection.to),
      text: doc.textBetween(selection.from, selection.to, "\n", ""),
      slice: deps.stripPreviews({ type: "doc", content: slice.content.toJSON() ?? [] }),
      selectionId: selectionId(),
      cursorBlock,
      cursorAtBlockStart: head <= blockStartPos(doc, cursorBlock) + 1,
    };
  };

  const codeSelection = () => {
    const text = codeText();
    const selection = deps.code()?.getSelection() ?? { from: 0, to: 0 };
    return {
      empty: selection.from === selection.to,
      from: codePosition(text, selection.from),
      to: codePosition(text, selection.to),
      text: text.slice(selection.from, selection.to),
      selectionId: selectionId(),
    };
  };

  const snapshot = (params: Record<string, unknown>) => {
    const state = deps.state();
    const code = state.mode === "code";
    const editor = deps.editor();
    if (!code && !editor) throw new HostError("NoDocumentWindow", "Der Editor ist noch nicht bereit.", { retry: true });
    return {
      revision,
      mode: state.mode,
      slidesOpen: state.slidesOpen,
      path: state.path,
      projectRoot: state.projectRoot,
      saved: state.saved,
      dirty: state.dirty,
      settings: state.settings,
      customPreamble: state.customPreamble,
      code: code ? codeText() : state.docCode,
      doc: params.doc && !code && editor ? deps.stripPreviews(editor.state.doc.toJSON() as JSONContent) : null,
      selection: params.selection ? (code ? codeSelection() : editor ? visualSelection(editor) : null) : null,
    };
  };

  // ------------------------------------------------------------ Prüfen

  const checkApply = (request: AddonRequest, params: Record<string, unknown>) => {
    if (cancelled.has(request.requestId)) throw new HostError("Cancelled", "Die Anfrage wurde abgebrochen.");
    if (typeof params.expectRevision === "number" && params.expectRevision !== revision) {
      throw new HostError("RevisionConflict", "Das Dokument wurde inzwischen geändert.", { revision });
    }
    if (request.deadline !== null && now() >= request.deadline) {
      throw new HostError("Timeout", "Die Frist für diese Änderung ist abgelaufen; nichts geändert.");
    }
  };

  const requireMode = (wanted: "visual" | "code") => {
    const mode = deps.state().mode;
    if (mode !== wanted) {
      throw new HostError("WrongMode", wanted === "visual" ? "Nur in der visuellen Ansicht möglich." : "Nur in der Code-Ansicht möglich.", { mode });
    }
  };

  // ------------------------------------------------------------ Anwenden

  /** Eine Transaktion als eigener Undo-Schritt (verschmilzt nicht mit Tippen davor oder danach). */
  const dispatchStep = (editor: EditorLike, tr: Transaction, addonId: string) => {
    closeHistory(tr);
    tr.setMeta(ADDON_META, addonId);
    editor.view.dispatch(tr);
    editor.view.dispatch(closeHistory(editor.state.tr));
  };

  const changed = (request: AddonRequest, positions: number[]) => {
    revision += 1;
    deps.markDirty();
    if (positions.length > 0) deps.flash?.(positions);
    const last = lastHint.get(request.addonId) ?? -Infinity;
    if (now() - last >= HINT_INTERVAL_MS) {
      lastHint.set(request.addonId, now());
      deps.notify(deps.t("{name} hat das Dokument geändert – Strg+Z macht es rückgängig").replace("{name}", request.addonName));
    }
  };

  const toNodes = (editor: EditorLike, json: unknown): PMNode[] => {
    if (!Array.isArray(json)) throw new HostError("InvalidParams", "Es fehlen Knoten.");
    try {
      return json.map((item) => {
        const node = editor.state.schema.nodeFromJSON(item);
        node.check();
        return node;
      });
    } catch (error) {
      throw new HostError("ImportFailed", `Die Knoten passen nicht ins Dokument: ${error instanceof Error ? error.message : String(error)}`);
    }
  };

  const applyBlocks = (request: AddonRequest, params: Record<string, unknown>) => {
    requireMode("visual");
    // Zuerst die Revision: ein geändertes Dokument ist ein Konflikt, kein „Bereich passt nicht“
    checkApply(request, params);
    const editor = editorOrFail();
    const from = Number(params.from);
    const deleteCount = Number(params.deleteCount ?? 0);
    const doc = editor.state.doc;
    if (!Number.isInteger(from) || !Number.isInteger(deleteCount) || from < 0 || deleteCount < 0 || from + deleteCount > doc.childCount) {
      throw new HostError("NotFound", "Der Blockbereich passt nicht mehr zum Dokument.", { blockCount: doc.childCount });
    }
    let nodes = toNodes(editor, params.blocks);
    checkApply(request, params);
    const start = blockStartPos(doc, from);
    let end = start;
    for (let index = from; index < from + deleteCount; index += 1) end += doc.child(index).nodeSize;
    // Das Dokument braucht mindestens einen Block
    if (nodes.length === 0 && deleteCount === doc.childCount) nodes = [editor.state.schema.nodes.paragraph.create()];
    const tr = editor.state.tr;
    if (nodes.length > 0) tr.replaceWith(start, end, Fragment.fromArray(nodes));
    else tr.delete(start, end);
    dispatchStep(editor, tr, request.addonId);
    const positions: number[] = [];
    let pos = start;
    for (const node of nodes) {
      positions.push(pos);
      pos += node.nodeSize;
    }
    changed(request, positions);
    const inserted = (params.blocks as unknown[]).length;
    return { revision, newBlocks: inserted > 0 ? [from, from + inserted - 1] : null };
  };

  const insertContent = (request: AddonRequest, params: Record<string, unknown>) => {
    const state = deps.state();
    // Rust hat den Inhalt für eine Ansicht gebaut (Knoten bzw. Text); hat sie gewechselt → nicht anwenden
    if (typeof params.mode === "string" && params.mode !== state.mode) {
      throw new HostError("WrongMode", "Die Ansicht hat inzwischen gewechselt.", { mode: state.mode });
    }
    if (typeof params.selectionId === "string" && params.selectionId !== selectionId()) {
      throw new HostError("RevisionConflict", "Die Markierung hat sich inzwischen geändert.", { revision, selectionChanged: true });
    }
    if (state.mode === "code") {
      const code = deps.code();
      if (!code) throw new HostError("Unsupported", "Die Code-Ansicht ist noch nicht bereit.");
      const text = typeof params.text === "string" ? params.text : "";
      const selection = code.getSelection();
      checkApply(request, params);
      if (!code.applyEdits([{ from: selection.from, to: selection.to, text }])) {
        throw new HostError("InternalError", "Die Code-Ansicht hat die Änderung nicht übernommen.");
      }
      changed(request, []);
      return { revision };
    }
    const editor = editorOrFail();
    const nodes = params.content !== undefined ? toNodes(editor, params.content) : null;
    checkApply(request, params);
    const tr = editor.state.tr;
    const start = tr.selection.from;
    if (nodes) tr.replaceSelection(new Slice(Fragment.fromArray(nodes), 0, 0));
    else tr.insertText(typeof params.text === "string" ? params.text : "", tr.selection.from, tr.selection.to);
    dispatchStep(editor, tr, request.addonId);
    const block = editor.state.doc.resolve(Math.min(start, editor.state.doc.content.size)).index(0);
    changed(request, [blockStartPos(editor.state.doc, block)]);
    return { revision };
  };

  const validEdits = (edits: unknown, length: number): CodeEdit[] => {
    if (!Array.isArray(edits)) throw new HostError("InvalidParams", "„edits“ fehlt.");
    let last = 0;
    return edits.map((raw) => {
      const edit = raw as CodeEdit;
      if (!Number.isInteger(edit.from) || !Number.isInteger(edit.to) || edit.from < last || edit.to < edit.from || edit.to > length || typeof edit.text !== "string") {
        throw new HostError("NotFound", "Die Bearbeitung passt nicht mehr zum Quelltext.");
      }
      last = edit.to;
      return { from: edit.from, to: edit.to, text: edit.text };
    });
  };

  const confirmPreview = async (request: AddonRequest, params: Record<string, unknown>) => {
    const preview = params.preview as { count?: number } | undefined;
    if (!preview) return;
    const accepted = await deps.confirmReplace(request.addonName, Number(preview.count ?? 0));
    if (cancelled.has(request.requestId)) throw new HostError("Cancelled", "Die Anfrage wurde abgebrochen.");
    if (!accepted) throw new HostError("UserDeclined", "Die Ersetzung wurde verworfen.");
  };

  const editCode = async (request: AddonRequest, params: Record<string, unknown>) => {
    requireMode("code");
    const code = deps.code();
    if (!code) throw new HostError("Unsupported", "Die Code-Ansicht ist noch nicht bereit.");
    validEdits(params.edits, code.getValue().length);
    await confirmPreview(request, params);
    // Nach dem Dialog neu prüfen: in der Zwischenzeit kann der Nutzer getippt haben
    const edits = validEdits(params.edits, code.getValue().length);
    requireMode("code");
    checkApply(request, params);
    if (!code.applyEdits(edits)) throw new HostError("InternalError", "Die Code-Ansicht hat die Änderung nicht übernommen.");
    changed(request, []);
    return { revision };
  };

  const replaceRanges = async (request: AddonRequest, params: Record<string, unknown>) => {
    requireMode("visual");
    if (!Array.isArray(params.ranges)) throw new HostError("InvalidParams", "„ranges“ fehlt.");
    await confirmPreview(request, params);
    requireMode("visual");
    const editor = editorOrFail();
    checkApply(request, params);
    const doc = editor.state.doc;
    const targets: Array<{ from: number; to: number; text: string }> = [];
    let skipped = 0;
    for (const raw of params.ranges as Array<{ block: number; offset: number; length: number; text: string }>) {
      const map = blockTextMap(doc, raw.block);
      const first = raw.offset;
      const last = raw.offset + raw.length - 1;
      let ok = !!map && raw.length > 0 && first >= 0 && last < (map?.text.length ?? 0) && typeof raw.text === "string";
      for (let index = first; ok && map && index <= last; index += 1) {
        if (!map.editable[index] || (index > first && map.pos[index] !== map.pos[index - 1] + 1)) ok = false;
      }
      if (!ok || !map) {
        skipped += 1;
        continue;
      }
      targets.push({ from: map.pos[first], to: map.pos[last] + 1, text: raw.text });
    }
    targets.sort((a, b) => b.from - a.from);
    // Von hinten nach vorn: frühere Positionen verschieben sich nicht
    const tr = editor.state.tr;
    let previous = Infinity;
    let replaced = 0;
    for (const target of targets) {
      if (target.to > previous) {
        skipped += 1;
        continue;
      }
      if (target.text) tr.insertText(target.text, target.from, target.to);
      else tr.delete(target.from, target.to);
      previous = target.from;
      replaced += 1;
    }
    if (tr.docChanged) {
      dispatchStep(editor, tr, request.addonId);
      const blocks = new Set((params.ranges as Array<{ block: number }>).map((range) => range.block));
      changed(request, [...blocks].filter((block) => block < editor.state.doc.childCount).map((block) => blockStartPos(editor.state.doc, block)));
    }
    return { revision, replaced, skipped };
  };

  const select = (params: Record<string, unknown>) => {
    const mode = deps.state().mode;
    const from = params.from as Record<string, number> | undefined;
    const to = (params.to ?? params.from) as Record<string, number> | undefined;
    if (!from || !to) throw new HostError("InvalidParams", "„from“ fehlt.");
    if ("line" in from) {
      if (mode !== "code") throw new HostError("WrongMode", "Zeile/Spalte gibt es nur in der Code-Ansicht.", { mode });
      const code = deps.code();
      if (!code) throw new HostError("Unsupported", "Die Code-Ansicht ist noch nicht bereit.");
      const text = code.getValue();
      const start = codeOffset(text, from.line, from.column);
      const end = codeOffset(text, to.line, to.column);
      if (start === null || end === null) throw new HostError("NotFound", "Diese Zeile gibt es nicht.");
      code.setSelection(Math.min(start, end), Math.max(start, end));
      return {};
    }
    if (mode !== "visual") throw new HostError("WrongMode", "Block/Versatz gibt es nur in der visuellen Ansicht.", { mode });
    const editor = editorOrFail();
    const doc = editor.state.doc;
    const start = positionFor(doc, from.block, from.offset);
    const end = positionFor(doc, to.block, to.offset);
    if (start === null || end === null) throw new HostError("NotFound", "Diesen Block bzw. Versatz gibt es nicht.", { blockCount: doc.childCount });
    const tr = editor.state.tr;
    const anchor = Math.min(start, end);
    const head = Math.max(start, end);
    try {
      tr.setSelection(TextSelection.create(doc, anchor, head));
    } catch {
      tr.setSelection(Selection.near(doc.resolve(anchor)));
    }
    tr.setMeta("addToHistory", false).scrollIntoView();
    editor.view.dispatch(tr);
    editor.view.focus?.();
    return {};
  };

  const save = async () => {
    const saved = await deps.save();
    if (!saved) throw new HostError("UserDeclined", "Das Speichern wurde abgebrochen.");
    return saved;
  };

  /** Projektordner und Hauptdokument (für `project.*` in Rust; ungespeichert → `null`). */
  const projectInfo = () => {
    const state = deps.state();
    return { projectRoot: state.projectRoot, path: state.path, includedFiles: state.includedFiles ?? [], saved: state.saved, mode: state.mode, revision };
  };

  const run = async (request: AddonRequest): Promise<unknown> => {
    const params = request.params ?? {};
    switch (request.method) {
      case "snapshot":
        return snapshot(params);
      case "projectInfo":
        return projectInfo();
      case "select":
        return select(params);
      case "save":
        return save();
      case "applyBlocks":
        return applyBlocks(request, params);
      case "insertContent":
        return insertContent(request, params);
      case "editCode":
        return editCode(request, params);
      case "replaceRanges":
        return replaceRanges(request, params);
      default: {
        const handled = deps.extra?.(request, () => cancelled.has(request.requestId));
        if (handled !== undefined) return handled;
        throw new HostError("MethodNotFound", `Unbekannte Fenster-Methode „${String(request.method).slice(0, 80)}“.`);
      }
    }
  };

  const answer = async (request: AddonRequest) => {
    let payload: AddonPayload;
    try {
      payload = { ok: true, result: (await run(request)) ?? {} };
    } catch (error) {
      payload =
        error instanceof HostError
          ? { ok: false, error: { code: error.code, message: error.message, data: error.data } }
          : { ok: false, error: { code: "InternalError", message: error instanceof Error ? error.message : String(error) } };
    }
    // Abgebrochene Anfragen bekommen keine Antwort mehr (Rust hat sie schon beendet)
    const wasCancelled = cancelled.delete(request.requestId);
    if (!wasCancelled) await deps.respond(request.requestId, payload);
  };

  return {
    handle: (request) => {
      if (!MUTATING.has(request.method)) return answer(request);
      // Ändernde Anfragen eines Fensters nacheinander (A.4.1)
      const next = queue.then(() => answer(request));
      queue = next.catch(() => undefined);
      return next;
    },
    cancel: (requestId) => {
      cancelled.add(requestId);
      deps.onCancel?.(requestId);
    },
    bump: () => {
      revision += 1;
    },
    revision: () => revision,
  };
}
