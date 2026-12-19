// Verknüpfte Daten im Dokument: finden und mit neuen Werten füllen (ohne DOM, testbar).
// Das Auslesen der Datei übernimmt Rust (`core::daten`), hier wird nur das Dokument geändert.
import { closeHistory } from "@tiptap/pm/history";
import type { Node as PMNode, Schema } from "@tiptap/pm/model";
import type { Transaction } from "@tiptap/pm/state";
import type { DataLink } from "../api";

export type LinkKind = "table" | "chart" | "value";
export type LinkedItem = { kind: LinkKind; pos: number; link: DataLink };

/** Muss zu `CHART_COMMENT` in `core/chart.rs` passen. */
const CHART_COMMENT = "% VisuTeX-Diagramm: ";

export function isLink(value: unknown): value is DataLink {
  return typeof value === "object" && value !== null && typeof (value as DataLink).file === "string" && (value as DataLink).file !== "";
}

/** Datenquelle eines Diagramms aus dem Modell-Kommentar. */
export function chartSource(code: string): DataLink | null {
  const first = code.trimStart().split("\n", 1)[0] ?? "";
  if (!first.startsWith(CHART_COMMENT)) return null;
  try {
    const source = (JSON.parse(first.slice(CHART_COMMENT.length)) as { source?: unknown }).source;
    return isLink(source) ? source : null;
  } catch {
    return null;
  }
}

/** Die Verknüpfung, die ein Knoten trägt. */
function linkedNode(node: PMNode): { kind: LinkKind; link: DataLink } | null {
  if (node.type.name === "table" && isLink(node.attrs.dataLink)) return { kind: "table", link: node.attrs.dataLink };
  if (node.type.name === "tikzBlock") {
    const link = chartSource(String(node.attrs.code ?? ""));
    return link ? { kind: "chart", link } : null;
  }
  return node.type.name === "dataValue" && isLink(node.attrs.link) ? { kind: "value", link: node.attrs.link } : null;
}

export function collectLinks(doc: PMNode): LinkedItem[] {
  const items: LinkedItem[] = [];
  doc.descendants((node, pos) => {
    const linked = linkedNode(node);
    if (linked) items.push({ ...linked, pos });
    return true;
  });
  return items;
}

/**
 * Steht an `item.pos` noch genau dieses verknüpfte Element? Positionen veralten, sobald das
 * Dokument bearbeitet wird – vor jeder Änderung prüfen.
 */
export function itemNode(doc: PMNode, item: LinkedItem): PMNode | null {
  const node = item.pos < doc.content.size ? doc.nodeAt(item.pos) : null;
  const linked = node ? linkedNode(node) : null;
  return linked && linked.kind === item.kind && JSON.stringify(linked.link) === JSON.stringify(item.link) ? node : null;
}

/** Das Element an seiner jetzigen Stelle (zuerst die gemerkte Position, sonst die erste gleiche). */
export function findItem(doc: PMNode, item: LinkedItem): LinkedItem | null {
  if (itemNode(doc, item)) return item;
  const link = JSON.stringify(item.link);
  return collectLinks(doc).find((other) => other.kind === item.kind && JSON.stringify(other.link) === link) ?? null;
}

export function tableRows(table: PMNode): string[][] {
  const rows: string[][] = [];
  table.forEach((row) => {
    const cells: string[] = [];
    row.forEach((cell) => cells.push(cell.textContent));
    rows.push(cells);
  });
  return rows;
}

/** Wie `daten::fingerprint` in Rust: erkennt, ob eine Tabelle seit dem Übernehmen geändert wurde. */
export async function fingerprint(rows: string[][]): Promise<string> {
  const text = rows.map((row) => `${row.map((cell) => `${cell.replace(/\r/g, "")}\x1f`).join("")}\x1e`).join("");
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
  return [...new Uint8Array(hash)].slice(0, 6).map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** Einfaches Raster ohne verbundene Zellen mit genau diesen Maßen? */
function sameShape(table: PMNode, rows: string[][]): boolean {
  if (table.childCount !== rows.length) return false;
  let same = true;
  table.forEach((row, _offset, index) => {
    if (row.childCount !== rows[index].length) same = false;
    row.forEach((cell) => {
      if (Number(cell.attrs.colspan ?? 1) !== 1 || Number(cell.attrs.rowspan ?? 1) !== 1) same = false;
    });
  });
  return same;
}

function paragraph(schema: Schema, text: string, like: PMNode | null): PMNode {
  const first = like?.firstChild ?? null;
  const marks = first?.firstChild?.marks ?? [];
  const attrs = first?.type.name === "paragraph" ? { ...first.attrs, sourceLatex: null, sourceKey: null, sourceTight: null } : null;
  return schema.nodes.paragraph.create(attrs, text ? schema.text(text, marks) : null);
}

/**
 * Tabelle mit den Werten aus der Datei. `previous`: vorhandene Tabelle – bei gleichen Maßen
 * ändern sich nur die Zellen mit neuem Inhalt, Formatierung bleibt.
 */
export function buildTable(schema: Schema, rows: string[][], link: DataLink | null, previous: PMNode | null = null): PMNode {
  if (previous && sameShape(previous, rows)) {
    const newRows: PMNode[] = [];
    previous.forEach((row, _offset, r) => {
      const cells: PMNode[] = [];
      row.forEach((cell, _cellOffset, c) => {
        cells.push(cell.textContent === rows[r][c] ? cell : cell.type.create(cell.attrs, paragraph(schema, rows[r][c], cell), cell.marks));
      });
      newRows.push(row.type.create(row.attrs, cells, row.marks));
    });
    return previous.type.create({ ...previous.attrs, dataLink: link }, newRows, previous.marks);
  }
  const header = link ? link.header : true;
  const columns = rows[0]?.length ?? 0;
  const newRows = rows.map((row, r) => {
    const type = r === 0 && header ? schema.nodes.tableHeader : schema.nodes.tableCell;
    // Ausrichtung je Spalte aus der alten Tabelle übernehmen
    const model = previous?.maybeChild(Math.min(r, previous.childCount - 1)) ?? null;
    const cells = row.map((text, c) => {
      const old = model?.maybeChild(c) ?? null;
      return type.create(old ? { align: old.attrs.align } : null, paragraph(schema, text, old));
    });
    return schema.nodes.tableRow.create(null, cells);
  });
  let attrs: Record<string, unknown> = { dataLink: link };
  if (previous) {
    let oldColumns = 0;
    previous.firstChild?.forEach((cell) => (oldColumns += Number(cell.attrs.colspan ?? 1)));
    attrs = {
      ...previous.attrs,
      dataLink: link,
      columnSpec: oldColumns === columns ? previous.attrs.columnSpec : null,
      rowRules: previous.childCount === rows.length ? previous.attrs.rowRules : null,
    };
  }
  return schema.nodes.table.create(attrs, newRows);
}

export type LinkUpdate = { pos: number; node: PMNode };

/** Ersetzt die Knoten in einer Transaktion (von hinten nach vorn, damit die Positionen gelten). */
export function applyUpdates(tr: Transaction, updates: LinkUpdate[]): Transaction {
  for (const { pos, node } of [...updates].sort((a, b) => b.pos - a.pos)) {
    const old = tr.doc.nodeAt(pos);
    if (!old || old.type !== node.type || old.eq(node)) continue;
    tr.replaceWith(pos, pos + old.nodeSize, node);
  }
  // Aktualisieren ist ein eigener Undo-Schritt
  return tr.docChanged ? closeHistory(tr) : tr;
}
