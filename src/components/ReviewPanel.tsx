/**
 * Abgabe-Check (Registerkarte „Überprüfen“): Funde aus Rust (`review_document`), gruppiert nach
 * Bereich, Fehler zuerst. Ein Klick springt zum betroffenen Block.
 */
import { useState } from "react";
import { Check, CircleAlert, ClipboardCheck, EyeOff, Info, RefreshCw, TriangleAlert, X } from "lucide-react";
import type { ReviewFinding } from "../api";
import type { TrackedChangeEntry } from "../editor/trackChanges";
import { useT } from "../i18n";

/** Code → (Bereich, Text) – deutsche Texte sind zugleich die Übersetzungsschlüssel. */
const FINDINGS: Record<string, { category: string; text: string }> = {
  "reference-unknown": { category: "Querverweise", text: "Querverweis auf ein unbekanntes Label" },
  "label-duplicate": { category: "Querverweise", text: "Label ist mehrfach vergeben" },
  "label-unused": { category: "Querverweise", text: "Label wird nirgends verwendet" },
  "citation-unknown": { category: "Literatur", text: "Quelle fehlt in der Literaturdatei" },
  "citation-no-bibliography": { category: "Literatur", text: "Zitate vorhanden, aber keine Literaturdatei gewählt" },
  "bibliography-missing": { category: "Literatur", text: "Literaturdatei nicht gefunden" },
  "figure-no-caption": { category: "Abbildungen und Tabellen", text: "Abbildung ohne Beschriftung" },
  "table-no-caption": { category: "Abbildungen und Tabellen", text: "Tabelle ohne Beschriftung" },
  "drawing-no-caption": { category: "Abbildungen und Tabellen", text: "Zeichnung ohne Beschriftung" },
  "image-low-resolution": { category: "Abbildungen und Tabellen", text: "Bild für den Druck zu grob aufgelöst" },
  "image-missing": { category: "Abbildungen und Tabellen", text: "Bilddatei nicht gefunden" },
  "section-empty": { category: "Gliederung", text: "Abschnitt ohne Inhalt" },
  "heading-skip": { category: "Gliederung", text: "Gliederung überspringt eine Ebene" },
  placeholder: { category: "Inhalt", text: "Platzhalter oder Notiz im Text" },
  "title-empty": { category: "Inhalt", text: "Titelseite: Feld ist leer" },
  comment: { category: "Inhalt", text: "Kommentar im Dokument (im PDF unsichtbar)" },
  "tracked-changes": { category: "Inhalt", text: "Nachverfolgte Änderungen sind noch nicht angenommen oder abgelehnt" },
  "style-long-sentence": { category: "Stil", text: "Sehr langer Satz (Anzahl Wörter)" },
  "style-filler": { category: "Stil", text: "Füllwort" },
  "style-double-word": { category: "Stil", text: "Wort doppelt" },
  "style-space-before-punctuation": { category: "Stil", text: "Leerzeichen vor einem Satzzeichen" },
  "style-hyphen-as-dash": { category: "Stil", text: "Bindestrich statt Gedankenstrich" },
  "style-ellipsis": { category: "Stil", text: "Drei Punkte statt Auslassungszeichen (…)" },
  "style-straight-quotes": { category: "Stil", text: "Gerade Anführungszeichen statt typografischer" },
  "style-abbreviation-space": { category: "Stil", text: "Abkürzung ohne Leerzeichen" },
  "style-manual-reference": { category: "Stil", text: "Nummer von Hand geschrieben – besser ein Querverweis" },
  "unit-no-space": { category: "Formeln und Einheiten", text: "Zwischen Zahl und Einheit fehlt das Leerzeichen" },
  "unit-spelling": { category: "Formeln und Einheiten", text: "Einheit falsch geschrieben" },
  "unit-decimal-separator": { category: "Formeln und Einheiten", text: "Dezimalzeichen passt nicht zur Dokumentsprache" },
  "formula-empty": { category: "Formeln und Einheiten", text: "Leere Formel" },
  "formula-braces": { category: "Formeln und Einheiten", text: "Klammern in der Formel passen nicht zusammen" },
  "formula-left-right": { category: "Formeln und Einheiten", text: "\\left und \\right passen nicht zusammen" },
  "formula-function-italic": { category: "Formeln und Einheiten", text: "Funktionsname ohne Befehl (wird kursiv gesetzt)" },
  "compile-errors": { category: "Kompilieren und Seitenlayout", text: "Das letzte Kompilieren meldete Fehler" },
  overfull: { category: "Kompilieren und Seitenlayout", text: "Text ragt über den Rand" },
  "overfull-page": { category: "Kompilieren und Seitenlayout", text: "Seite ist zu voll (Inhalt ragt nach unten hinaus)" },
  "not-compiled": { category: "Kompilieren und Seitenlayout", text: "Noch nicht kompiliert – überlange Zeilen werden erst nach dem Kompilieren (F5) geprüft" },
};

const CATEGORY_ORDER = ["Querverweise", "Literatur", "Abbildungen und Tabellen", "Gliederung", "Inhalt", "Stil", "Formeln und Einheiten", "Kompilieren und Seitenlayout"];

/** Feldnamen der Titelseite (Detail von `title-empty`) */
const TITLE_FIELDS: Record<string, string> = { title: "Titel", author: "Autor/in" };

type Props = {
  findings: ReviewFinding[] | null;
  busy: boolean;
  onRefresh: () => void;
  onClose: () => void;
  onJump: (block: number) => void;
  /** Änderungen nachverfolgen: Liste aus dem Editor (leer = Abschnitt entfällt) */
  changes?: {
    entries: TrackedChangeEntry[];
    authorName: (id: string) => string;
    onJump: (entry: TrackedChangeEntry) => void;
    onResolve: (entry: TrackedChangeEntry, accept: boolean) => void;
  };
};

const CHANGE_KINDS: Record<TrackedChangeEntry["kind"], string> = {
  added: "Eingefügt",
  deleted: "Gelöscht",
  replaced: "Ersetzt",
};

function snippet(text: string, max = 60): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
}

const DISABLED_KEY = "visutex-disabled-rules";

/** Ausgeschaltete Prüfregeln (Kennungen der Befunde), dauerhaft im Browserspeicher der App. */
function loadDisabled(): string[] {
  try {
    const value = JSON.parse(localStorage.getItem(DISABLED_KEY) ?? "[]");
    return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];
  } catch {
    return [];
  }
}

export function ReviewPanel({ findings, busy, onRefresh, onClose, onJump, changes }: Props) {
  const t = useT();
  const [disabled, setDisabled] = useState<string[]>(loadDisabled);
  const changeDisabled = (next: string[]) => {
    setDisabled(next);
    localStorage.setItem(DISABLED_KEY, JSON.stringify(next));
  };
  const all = findings ?? [];
  const list = all.filter((finding) => !disabled.includes(finding.code));
  const count = (severity: string) => list.filter((finding) => finding.severity === severity).length;
  const categories = CATEGORY_ORDER.map((category) => ({
    category,
    items: list.filter((finding) => (FINDINGS[finding.code]?.category ?? "Inhalt") === category),
  })).filter((group) => group.items.length > 0);

  const text = (finding: ReviewFinding) => {
    const base = t(FINDINGS[finding.code]?.text ?? finding.code);
    const detail = finding.code === "title-empty" ? t(TITLE_FIELDS[finding.detail] ?? finding.detail) : finding.detail;
    return detail ? `${base}: ${detail}` : base;
  };

  return (
    <aside className="review-pane" aria-label={t("Abgabe-Check")}>
      <div className="review-header">
        <span className="pane-title">
          <ClipboardCheck size={16} /> {t("Abgabe-Check")}
        </span>
        <button type="button" className="icon-button" title={t("Erneut prüfen")} onClick={onRefresh} disabled={busy}>
          <RefreshCw size={15} />
        </button>
        <button type="button" className="icon-button" title={t("Schließen")} onClick={onClose}>
          <X size={15} />
        </button>
      </div>
      {busy && !findings && <p className="muted review-note">{t("Dokument wird geprüft …")}</p>}
      {findings && (
        <div className="review-summary">
          <span className="review-count error"><CircleAlert size={13} /> {count("error")} {t("Fehler")}</span>
          <span className="review-count warning"><TriangleAlert size={13} /> {count("warning")} {count("warning") === 1 ? t("Warnung") : t("Warnungen")}</span>
          <span className="review-count info"><Info size={13} /> {count("info")} {count("info") === 1 ? t("Hinweis") : t("Hinweise")}</span>
        </div>
      )}
      {changes && changes.entries.length > 0 && (
        <section className="review-group review-changes">
          <h3>{t("Änderungen")} ({changes.entries.length})</h3>
          <ul>
            {changes.entries.map((entry) => (
              <li key={entry.id} className={`change-${entry.kind}`}>
                <button type="button" onClick={() => changes.onJump(entry)} title={entry.comment || undefined}>
                  <span>
                    <strong>{t(CHANGE_KINDS[entry.kind])}</strong>
                    {entry.author ? ` · ${changes.authorName(entry.author)}` : ""}
                    {": "}
                    {entry.kind === "replaced" ? `„${snippet(entry.oldText, 28)}“ → „${snippet(entry.text, 28)}“` : `„${snippet(entry.text)}“`}
                    {entry.comment ? <em className="muted"> – {snippet(entry.comment, 40)}</em> : null}
                  </span>
                </button>
                <span className="review-change-actions">
                  <button type="button" className="icon-button" title={t("Annehmen")} aria-label={t("Annehmen")} onClick={() => changes.onResolve(entry, true)}>
                    <Check size={14} />
                  </button>
                  <button type="button" className="icon-button" title={t("Ablehnen")} aria-label={t("Ablehnen")} onClick={() => changes.onResolve(entry, false)}>
                    <X size={14} />
                  </button>
                </span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {findings && list.length === 0 && <p className="review-ok">{t("Keine Probleme gefunden.")}</p>}
      {disabled.length > 0 && (
        <details className="review-disabled">
          <summary>{t("Ausgeschaltete Regeln")} ({disabled.length})</summary>
          <ul>
            {disabled.map((code) => (
              <li key={code}>
                <span>{t(FINDINGS[code]?.text ?? code)}</span>
                <button type="button" className="small" onClick={() => changeDisabled(disabled.filter((entry) => entry !== code))}>{t("Wieder einschalten")}</button>
              </li>
            ))}
          </ul>
        </details>
      )}
      {categories.map(({ category, items }) => (
        <section key={category} className="review-group">
          <h3>{t(category)}</h3>
          <ul>
            {items.map((finding, index) => (
              <li key={`${finding.code}-${finding.block}-${index}`} className={finding.severity}>
                <button type="button" disabled={finding.block === null} onClick={() => finding.block !== null && onJump(finding.block)}>
                  {finding.severity === "error" ? <CircleAlert size={14} /> : finding.severity === "warning" ? <TriangleAlert size={14} /> : <Info size={14} />}
                  <span>{text(finding)}</span>
                </button>
                <button
                  type="button"
                  className="icon-button review-rule-off"
                  title={t("Diese Regel ausschalten")}
                  aria-label={`${t("Diese Regel ausschalten")}: ${t(FINDINGS[finding.code]?.text ?? finding.code)}`}
                  onClick={() => changeDisabled([...disabled, finding.code])}
                >
                  <EyeOff size={14} />
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
      <p className="muted review-note">{t("Klick auf einen Eintrag springt zur Stelle im Dokument. Nach Änderungen „Erneut prüfen“.")}</p>
    </aside>
  );
}
