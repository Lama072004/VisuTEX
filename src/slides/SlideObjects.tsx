/**
 * Diagramme, Skizzen und Tabellen auf Folien: einfügen und bearbeiten. Diagramm- und
 * Skizzen-Dialog sind dieselben wie im Dokument; gespeichert wird der TikZ-Code im Element
 * (Vorschaubild in `src`), den `core/slides.rs` in den Beamer-Export übernimmt.
 */
import { lazy, Suspense, useState } from "react";
import type { ClipboardEvent as ReactClipboardEvent } from "react";
import { Minus, Plus } from "lucide-react";
import { api, errorText } from "../api";
import type { ChartInitial, ChartResult } from "../components/ChartDialog";
import { Modal } from "../components/Dialogs";
import { useT } from "../i18n";
import { documentLanguage } from "../latex/languages";
import type { Sketch } from "../sketch/SketchPad";
import { createElement, round, slideSize } from "./model";
import type { SlideDeck, SlideElement } from "./model";

const ChartDialog = lazy(() => import("../components/ChartDialog").then((module) => ({ default: module.ChartDialog })));
const SketchPad = lazy(() => import("../sketch/SketchPad").then((module) => ({ default: module.SketchPad })));

type Environment = "tikzpicture" | "circuitikz";

type Dialog =
  | { kind: "chart"; id: string | null; initial: ChartInitial | null }
  | { kind: "sketch"; id: string | null; initial: Sketch | null }
  | { kind: "table"; id: string | null; cells: string[][]; header: boolean };

type Options = {
  deck: SlideDeck;
  allowOnline: boolean;
  add: (element: SlideElement) => void;
  update: (id: string, patch: Partial<SlideElement>, record?: boolean) => void;
  notify: (text: string) => void;
};

/** Seitenverhältnis eines Vorschaubilds (ohne Bild: 3 : 2). */
function aspectOf(src: string): Promise<number> {
  return new Promise((resolve) => {
    if (!src) return resolve(1.5);
    const image = new Image();
    image.onload = () => resolve(image.naturalWidth && image.naturalHeight ? image.naturalWidth / image.naturalHeight : 1.5);
    image.onerror = () => resolve(1.5);
    image.src = src;
  });
}

/** Größe eines neuen Objekts: möglichst breit, ohne die Folie zu verlassen. */
function fit(deck: SlideDeck, ratio: number) {
  const slide = slideSize(deck.aspect);
  let w = slide.w * 0.6;
  let h = w / ratio;
  if (h > slide.h * 0.7) {
    h = slide.h * 0.7;
    w = h * ratio;
  }
  return { x: round((slide.w - w) / 2), y: round((slide.h - h) / 2), w: round(w), h: round(h) };
}

export function useSlideObjects({ deck, allowOnline, add, update, notify }: Options) {
  const t = useT();
  const [dialog, setDialog] = useState<Dialog | null>(null);

  const render = (code: string, environment: Environment) => api.renderTikz(code, environment, "", allowOnline);

  const finishPicture = async (id: string | null, code: string, environment: Environment, preview: string) => {
    setDialog(null);
    let src = preview;
    try {
      if (!src) src = await render(code, environment);
    } catch (error) {
      notify(errorText(error));
    }
    if (id) {
      update(id, { code, environment, src });
      return;
    }
    add(createElement("tikz", { code, environment, src, ...fit(deck, await aspectOf(src)) }));
  };

  const finishTable = (id: string | null, cells: string[][], header: boolean) => {
    setDialog(null);
    if (id) {
      update(id, { cells, header });
      return;
    }
    const slide = slideSize(deck.aspect);
    add(createElement("table", { cells, header, fontSize: 14, x: 10, y: round(slide.h * 0.3), w: slide.w - 20, h: round(Math.min(slide.h * 0.6, cells.length * 7)) }));
  };

  /** Doppelklick: passenden Dialog mit dem gespeicherten Modell öffnen. */
  const edit = async (element: SlideElement) => {
    if (element.kind === "table") {
      setDialog({ kind: "table", id: element.id, cells: element.cells ?? [], header: element.header ?? false });
      return;
    }
    if (element.kind !== "tikz") return;
    const code = element.code ?? "";
    const chart = await api.chartFromCode(code).catch(() => null);
    if (chart) {
      setDialog({ kind: "chart", id: element.id, initial: { chart, caption: "", label: "" } });
      return;
    }
    const sketch = await api.sketchFromCode(code).catch(() => null);
    if (sketch) setDialog({ kind: "sketch", id: element.id, initial: sketch });
    else notify(t("Dieser Bildcode wurde nicht mit VisuTeX erzeugt und lässt sich hier nicht bearbeiten."));
  };

  const view = (
    <Suspense fallback={null}>
      {dialog?.kind === "chart" && (
        <ChartDialog
          initial={dialog.initial}
          decimalComma={documentLanguage(deck.language).decimal === ","}
          allowOnline={allowOnline}
          projectRoot={null}
          language={deck.language}
          onDone={(result: ChartResult | null) => {
            if (!result) return setDialog(null);
            void finishPicture(dialog.id, result.code, "tikzpicture", result.preview);
          }}
        />
      )}
      {dialog?.kind === "sketch" && (
        <SketchPad
          initial={dialog.initial}
          editing={dialog.id !== null}
          allowOnline={allowOnline}
          onClose={() => setDialog(null)}
          onInsert={(code, environment) => void finishPicture(dialog.id, code, environment === "circuitikz" ? "circuitikz" : "tikzpicture", "")}
        />
      )}
      {dialog?.kind === "table" && (
        <TableDialog
          cells={dialog.cells}
          header={dialog.header}
          editing={dialog.id !== null}
          notify={notify}
          onDone={(result) => (result ? finishTable(dialog.id, result.cells, result.header) : setDialog(null))}
        />
      )}
    </Suspense>
  );

  return {
    view,
    edit,
    insertChart: () => setDialog({ kind: "chart", id: null, initial: null }),
    insertSketch: () => setDialog({ kind: "sketch", id: null, initial: null }),
    insertTable: () =>
      setDialog({
        kind: "table",
        id: null,
        header: true,
        cells: [
          ["", "", ""],
          ["", "", ""],
          ["", "", ""],
        ],
      }),
  };
}

/** Rechteckiges Raster mit mindestens einer Zelle. */
function normalize(cells: string[][]): string[][] {
  const columns = Math.max(1, ...cells.map((row) => row.length));
  const rows = cells.length ? cells : [[""]];
  return rows.map((row) => Array.from({ length: columns }, (_, index) => row[index] ?? ""));
}

function TableDialog({
  cells,
  header,
  editing,
  notify,
  onDone,
}: {
  cells: string[][];
  header: boolean;
  editing: boolean;
  notify: (text: string) => void;
  onDone: (result: { cells: string[][]; header: boolean } | null) => void;
}) {
  const t = useT();
  const [grid, setGrid] = useState(() => normalize(cells));
  const [head, setHead] = useState(header);
  const columns = grid[0].length;

  /** Mehrere Zellen aus Excel/LibreOffice ab der Zelle einfügen. */
  const paste = async (event: ReactClipboardEvent<HTMLInputElement>, row: number, column: number) => {
    const text = event.clipboardData.getData("text/plain");
    if (!/[\t\n]/.test(text.replace(/\r?\n$/, ""))) return;
    event.preventDefault();
    try {
      const rows = await api.chartParseTable(text);
      const next = row === 0 && column === 0 ? [] : grid.map((line) => [...line]);
      rows.forEach((line, r) => {
        const target = (next[row + r] ??= []);
        line.forEach((cell, c) => (target[column + c] = cell));
      });
      setGrid(normalize(next.map((line) => Array.from(line, (cell) => cell ?? ""))));
    } catch (error) {
      notify(errorText(error));
    }
  };

  return (
    <Modal
      title={editing ? t("Tabelle bearbeiten") : t("Tabelle einfügen")}
      onClose={() => onDone(null)}
      wide
      footer={
        <>
          <button type="button" onClick={() => onDone(null)}>
            {t("Abbrechen")}
          </button>
          <button type="button" className="primary" onClick={() => onDone({ cells: grid, header: head })}>
            {editing ? t("Übernehmen") : t("Einfügen")}
          </button>
        </>
      }
    >
      <div className="chart-data-toolbar">
        <button type="button" className="icon-text" onClick={() => setGrid([...grid, Array<string>(columns).fill("")])}>
          <Plus size={14} /> {t("Zeile")}
        </button>
        <button type="button" className="icon-text" disabled={grid.length <= 1} onClick={() => setGrid(grid.slice(0, -1))}>
          <Minus size={14} /> {t("Zeile")}
        </button>
        <button type="button" className="icon-text" disabled={columns >= 20} onClick={() => setGrid(grid.map((row) => [...row, ""]))}>
          <Plus size={14} /> {t("Spalte")}
        </button>
        <button type="button" className="icon-text" disabled={columns <= 1} onClick={() => setGrid(grid.map((row) => row.slice(0, -1)))}>
          <Minus size={14} /> {t("Spalte")}
        </button>
        <label className="checkbox">
          <input type="checkbox" checked={head} onChange={(event) => setHead(event.currentTarget.checked)} />
          {t("Erste Zeile ist Kopfzeile")}
        </label>
      </div>
      <div className="chart-grid-scroll">
        <table className="chart-grid">
          <tbody>
            {grid.map((row, r) => (
              <tr key={r} className={head && r === 0 ? "chart-grid-head" : undefined}>
                {row.map((cell, c) => (
                  <td key={c}>
                    <input
                      value={cell}
                      aria-label={`${t("Zeile")} ${r + 1}, ${t("Spalte")} ${c + 1}`}
                      onChange={(event) => {
                        const value = event.currentTarget.value;
                        setGrid((current) => current.map((line, y) => (y === r ? line.map((old, x) => (x === c ? value : old)) : line)));
                      }}
                      onPaste={(event) => void paste(event, r, c)}
                    />
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </Modal>
  );
}
