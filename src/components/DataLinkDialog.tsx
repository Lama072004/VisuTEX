/**
 * Daten aus CSV/Excel übernehmen: Datei wählen (sie kommt ins Projekt), Blatt und Bereich
 * festlegen, Zahlenformat wählen. Ausgelesen wird in Rust (`core::daten`).
 */
import { useEffect, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FileSpreadsheet, RefreshCw } from "lucide-react";
import { api, errorText } from "../api";
import type { DataExtract, DataInspection, DataLink } from "../api";
import { useT } from "../i18n";
import { Modal } from "./Dialogs";

export type DataLinkResult = { link: DataLink; rows: string[][]; keepLink: boolean; asValue: boolean };

/** Spaltenbuchstaben: 0 → A, 26 → AA. */
export function columnName(index: number): string {
  let name = "";
  for (let rest = index + 1; rest > 0; rest = Math.floor((rest - 1) / 26)) {
    name = String.fromCharCode(65 + ((rest - 1) % 26)) + name;
  }
  return name;
}

const address = (row: number, column: number) => `${columnName(column)}${row + 1}`;

const emptyLink: DataLink = { file: "", header: true, format: { thousands: false, percent: false }, fingerprint: "" };

export function DataLinkDialog({
  root,
  language,
  purpose,
  initial,
  onDone,
}: {
  root: string;
  /** Dokumentsprache (Dezimalzeichen, Datum) */
  language: string;
  purpose: "table" | "chart" | "value";
  initial: DataLink | null;
  onDone: (result: DataLinkResult | null) => void;
}) {
  const t = useT();
  const [link, setLink] = useState<DataLink>(initial ?? { ...emptyLink, header: purpose !== "value" });
  const [inspection, setInspection] = useState<DataInspection | null>(null);
  const [extract, setExtract] = useState<DataExtract | null>(null);
  const [keepLink, setKeepLink] = useState(true);
  const [message, setMessage] = useState("");
  const [version, setVersion] = useState(0);
  const anchor = useRef<[number, number] | null>(null);

  const update = (patch: Partial<DataLink>) => setLink((current) => ({ ...current, ...patch }));
  const updateFormat = (patch: Partial<DataLink["format"]>) => setLink((current) => ({ ...current, format: { ...current.format, ...patch } }));

  const chooseFile = async () => {
    try {
      const path = await open({ multiple: false, filters: [{ name: t("Tabellen (CSV, Excel, LibreOffice)"), extensions: ["csv", "tsv", "txt", "xlsx", "xlsm", "ods"] }] });
      if (typeof path !== "string") return;
      const file = await api.dataLinkFile(root, path);
      setMessage("");
      setLink((current) => ({ ...current, file, sheet: undefined, range: undefined }));
      setVersion((value) => value + 1);
    } catch (error) {
      setMessage(errorText(error));
    }
  };

  // ohne Vorgabe sofort nach der Datei fragen
  const asked = useRef(false);
  useEffect(() => {
    if (!initial && !asked.current) {
      asked.current = true;
      void chooseFile();
    }
  }, []);

  useEffect(() => {
    if (!link.file) return;
    let cancelled = false;
    setInspection(null);
    void api
      .dataInspect(root, link.file, language)
      .then((result) => !cancelled && setInspection(result))
      .catch((error) => !cancelled && setMessage(errorText(error)));
    return () => {
      cancelled = true;
    };
  }, [root, link.file, language, version]);

  const key = JSON.stringify({ ...link, fingerprint: "" });
  useEffect(() => {
    // bis die neuen Werte da sind, lässt sich nichts (Veraltetes) übernehmen
    setExtract(null);
    if (!link.file) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void api
        .dataExtract(root, link, language)
        .then((result) => {
          if (cancelled) return;
          setExtract(result);
          setMessage("");
        })
        .catch((error) => {
          if (cancelled) return;
          setExtract(null);
          setMessage(errorText(error));
        });
    }, 250);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [root, key, language, version]);

  const sheet = inspection?.sheets.find((item) => item.name === link.sheet) ?? inspection?.sheets[0];
  const usedRange = sheet && sheet.rows > 0 ? `${address(sheet.top, sheet.left)}:${address(sheet.top + sheet.rows - 1, sheet.left + sheet.columns - 1)}` : "";

  const select = (row: number, column: number) => {
    const [startRow, startColumn] = anchor.current ?? [row, column];
    const first = address(Math.min(row, startRow), Math.min(column, startColumn));
    const last = address(Math.max(row, startRow), Math.max(column, startColumn));
    update({ range: first === last ? first : `${first}:${last}` });
  };

  const selection = (() => {
    const match = /^\$?([A-Za-z]+)\$?(\d+)(?::\$?([A-Za-z]+)\$?(\d+))?$/.exec(link.range?.trim() ?? "");
    if (!match) return null;
    const column = (letters: string) => [...letters.toUpperCase()].reduce((sum, letter) => sum * 26 + letter.charCodeAt(0) - 64, 0) - 1;
    const first = [Number(match[2]) - 1, column(match[1])];
    const last = match[3] ? [Number(match[4]) - 1, column(match[3])] : first;
    return { top: Math.min(first[0], last[0]), bottom: Math.max(first[0], last[0]), left: Math.min(first[1], last[1]), right: Math.max(first[1], last[1]) };
  })();

  const single = extract?.rows.length === 1 && extract.rows[0].length === 1;
  const done = (asValue: boolean) => {
    if (!extract) return;
    onDone({ link: { ...link, range: link.range?.trim() || undefined, fingerprint: extract.fingerprint }, rows: extract.rows, keepLink, asValue });
  };

  return (
    <Modal
      title={purpose === "value" ? t("Verknüpfter Wert") : t("Daten aus Datei")}
      onClose={() => onDone(null)}
      wide
      footer={
        <>
          <button type="button" onClick={() => onDone(null)}>
            {t("Abbrechen")}
          </button>
          {purpose === "table" && single && (
            <button type="button" onClick={() => done(true)}>
              {t("Als Wert in den Text")}
            </button>
          )}
          <button type="button" className="primary" disabled={!extract || (purpose === "value" && !single)} onClick={() => done(purpose === "value")}>
            {initial ? t("Übernehmen") : t("Einfügen")}
          </button>
        </>
      }
    >
      <div className="data-dialog">
        <div className="data-dialog-file">
          <button type="button" onClick={() => void chooseFile()}>
            <FileSpreadsheet size={16} /> {t("Datei wählen …")}
          </button>
          <span className="data-dialog-path">{link.file || t("CSV, TSV, Excel (.xlsx) oder LibreOffice (.ods)")}</span>
          {inspection?.hasOrigin && (
            <button
              type="button"
              title={t("Die Kopie im Projekt durch die ursprüngliche Datei ersetzen")}
              onClick={() =>
                void api
                  .dataRefreshFromOriginal(root, link.file)
                  .then(() => setVersion((value) => value + 1))
                  .catch((error) => setMessage(errorText(error)))
              }
            >
              <RefreshCw size={15} /> {t("Aus Original neu laden")}
            </button>
          )}
        </div>
        {sheet && (
          <>
            <div className="data-dialog-options">
              {inspection && inspection.sheets.length > 1 && (
                <label>
                  {t("Blatt")}
                  <select value={sheet.name} onChange={(event) => update({ sheet: event.currentTarget.value, range: undefined })}>
                    {inspection.sheets.map((item) => (
                      <option key={item.name} value={item.name}>
                        {item.name}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <label>
                {t("Bereich")}
                <input value={link.range ?? ""} placeholder={usedRange} spellCheck={false} onChange={(event) => update({ range: event.currentTarget.value || undefined })} />
              </label>
              <label>
                {t("Nachkommastellen")}
                <select
                  value={link.format.decimals ?? ""}
                  onChange={(event) => updateFormat({ decimals: event.currentTarget.value === "" ? undefined : Number(event.currentTarget.value) })}
                >
                  <option value="">{t("wie in der Datei")}</option>
                  {[0, 1, 2, 3, 4, 5, 6].map((value) => (
                    <option key={value} value={value}>
                      {value}
                    </option>
                  ))}
                </select>
              </label>
              <label>
                {t("Dezimalzeichen")}
                <select
                  value={link.format.decimalComma === undefined ? "" : link.format.decimalComma ? "comma" : "point"}
                  onChange={(event) => updateFormat({ decimalComma: event.currentTarget.value === "" ? undefined : event.currentTarget.value === "comma" })}
                >
                  <option value="">{t("wie im Dokument")}</option>
                  <option value="comma">{t("Komma")}</option>
                  <option value="point">{t("Punkt")}</option>
                </select>
              </label>
              <label className="check">
                <input type="checkbox" checked={link.format.thousands} onChange={(event) => updateFormat({ thousands: event.currentTarget.checked })} />
                {t("Tausendertrennzeichen")}
              </label>
              <label className="check">
                <input type="checkbox" checked={link.format.percent} onChange={(event) => updateFormat({ percent: event.currentTarget.checked })} />
                {t("als Prozent")}
              </label>
              {purpose === "table" && (
                <label className="check">
                  <input type="checkbox" checked={link.header} onChange={(event) => update({ header: event.currentTarget.checked })} />
                  {t("Erste Zeile ist Kopfzeile")}
                </label>
              )}
              {!initial && (
                <label className="check" title={t("Die Werte lassen sich später aus der Datei aktualisieren")}>
                  <input type="checkbox" checked={keepLink} onChange={(event) => setKeepLink(event.currentTarget.checked)} />
                  {t("mit der Datei verknüpft lassen")}
                </label>
              )}
            </div>
            <div className="data-preview" onMouseUp={() => (anchor.current = null)} onMouseLeave={() => (anchor.current = null)}>
              <table>
                <thead>
                  <tr>
                    <th />
                    {(sheet.preview[0] ?? []).map((_, column) => (
                      <th key={column}>{columnName(sheet.left + column)}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {sheet.preview.map((cells, r) => {
                    const row = sheet.top + r;
                    return (
                      <tr key={row}>
                        <th>{row + 1}</th>
                        {cells.map((value, c) => {
                          const column = sheet.left + c;
                          const selected = !selection || (row >= selection.top && row <= selection.bottom && column >= selection.left && column <= selection.right);
                          return (
                            <td
                              key={column}
                              className={selected ? "selected" : undefined}
                              onMouseDown={(event) => {
                                event.preventDefault();
                                anchor.current = [row, column];
                                select(row, column);
                              }}
                              onMouseEnter={() => anchor.current && select(row, column)}
                            >
                              {value}
                            </td>
                          );
                        })}
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <p className="data-dialog-summary">
              {extract
                ? single
                  ? `${t("Wert")}: ${extract.rows[0][0]}`
                  : `${extract.rows.length} ${t("Zeilen")} × ${extract.rows[0]?.length ?? 0} ${t("Spalten")}`
                : ""}
              {sheet.rows > sheet.preview.length || sheet.columns > (sheet.preview[0]?.length ?? 0) ? ` · ${t("Vorschau gekürzt")}` : ""}
            </p>
          </>
        )}
        {[...(extract?.warnings ?? []), message].filter(Boolean).map((text) => (
          <p className="data-dialog-warning" key={text}>
            {t(text)}
          </p>
        ))}
      </div>
    </Modal>
  );
}
