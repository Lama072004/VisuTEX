/**
 * PDF-Notizen übernehmen (R2.3): Liste der Notizen eines kommentierten PDFs mit Zielblock und Güte der
 * Zuordnung; die gewählten werden als Randkommentare (`%`-Kommentarblöcke) hinter ihrem Block eingefügt.
 */
import { useMemo, useState } from "react";
import type { PdfNote } from "../api";
import { pickPdfNotes } from "../editor/comments";
import { useT } from "../i18n";
import { Modal } from "./Dialogs";

export type LocatedNote = {
  note: PdfNote;
  /** oberster Block im Dokument (null: nicht zuordenbar) */
  block: number | null;
  /** Kurztext des Zielblocks */
  target: string;
  quality: "exact" | "approximate" | "none";
  /** Gleicher Kommentar steht schon hinter dem Block */
  duplicate: boolean;
};

const KINDS: Record<string, string> = {
  text: "Notiz",
  freeText: "Textfeld",
  highlight: "Hervorhebung",
  underline: "Unterstreichung",
  strikeOut: "Durchstreichung",
  squiggly: "Wellenlinie",
  caret: "Einfügezeichen",
  ink: "Freihand",
  other: "Anmerkung",
};

const QUALITY: Record<LocatedNote["quality"], string> = {
  exact: "Genau",
  approximate: "Ungefähr",
  none: "Nicht zuordenbar",
};

type Props = {
  fileName: string;
  notes: LocatedNote[];
  truncated: boolean;
  onApply: (chosen: LocatedNote[], collectUnplaced: boolean) => void;
  onClose: () => void;
};

export function PdfNotesDialog({ fileName, notes, truncated, onApply, onClose }: Props) {
  const t = useT();
  const [onlyExact, setOnlyExact] = useState(false);
  const [collectUnplaced, setCollectUnplaced] = useState(true);
  // Auswahl über den Index: gleiche Notiz-IDs (z. B. doppelt gespeicherte Notizen) bleiben getrennt.
  const [chosen, setChosen] = useState<Set<number>>(
    () => new Set(notes.flatMap((entry, index) => (entry.duplicate ? [] : [index]))),
  );
  const visible = useMemo(
    () => notes.map((entry, index) => ({ entry, index })).filter(({ entry }) => !onlyExact || entry.quality === "exact"),
    [notes, onlyExact],
  );
  // Review N9: ausgeblendete Einträge werden nicht übernommen
  const selected = pickPdfNotes(notes, chosen, onlyExact, collectUnplaced);
  const toggle = (index: number) =>
    setChosen((current) => {
      const next = new Set(current);
      if (next.has(index)) next.delete(index);
      else next.add(index);
      return next;
    });

  return (
    <Modal
      title={t("PDF-Notizen übernehmen")}
      wide
      onClose={onClose}
      footer={
        <>
          <button type="button" onClick={onClose}>{t("Abbrechen")}</button>
          <button type="button" className="primary" disabled={selected.length === 0} onClick={() => onApply(selected, collectUnplaced)}>
            {t("Übernehmen")} ({selected.length})
          </button>
        </>
      }
    >
      <p className="muted">
        {fileName} – {notes.length} {notes.length === 1 ? t("Notiz") : t("Notizen")}
        {truncated ? ` (${t("weitere nicht gelesen")})` : ""}
      </p>
      <div className="pdf-notes-options">
        <label className="checkbox">
          <input type="checkbox" checked={onlyExact} onChange={(event) => setOnlyExact(event.currentTarget.checked)} />
          {t("Nur genau zugeordnete zeigen")}
        </label>
        <label className="checkbox">
          <input type="checkbox" checked={collectUnplaced} onChange={(event) => setCollectUnplaced(event.currentTarget.checked)} />
          {t("Nicht zuordenbare am Dokumentende sammeln")}
        </label>
      </div>
      {notes.length === 0 && <p>{t("Das PDF enthält keine Notizen.")}</p>}
      <ul className="pdf-notes-list">
        {visible.map(({ entry, index }) => (
          <li key={index} className={`quality-${entry.quality}`}>
            <label className="checkbox">
              <input type="checkbox" checked={chosen.has(index)} onChange={() => toggle(index)} />
              <span className="pdf-note-head">
                <strong>{t(KINDS[entry.note.kind] ?? "Anmerkung")}</strong>
                {" · "}
                {t("S.")} {entry.note.page + 1}
                {entry.note.author ? ` · ${entry.note.author}` : ""}
                {" · "}
                <em>{t(QUALITY[entry.quality])}</em>
                {entry.duplicate ? ` · ${t("schon übernommen")}` : ""}
              </span>
            </label>
            <div className="pdf-note-text">{entry.note.contents || t("(Markierung ohne Notiz)")}</div>
            {entry.note.replies.length > 0 && (
              <div className="pdf-note-replies muted">
                {entry.note.replies.length} {entry.note.replies.length === 1 ? t("Antwort") : t("Antworten")}
              </div>
            )}
            <div className="pdf-note-target muted">
              {entry.block !== null ? `${t("Ziel")}: ${entry.target}` : t("Ziel: Dokumentende")}
            </div>
          </li>
        ))}
      </ul>
    </Modal>
  );
}
