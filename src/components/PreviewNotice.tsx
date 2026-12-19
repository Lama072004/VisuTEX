/** K1: Statuszeilen-Hinweis „≈ Vorschau“ mit Kurzfenster (Gründe, PDF-Vergleich, „Exakt setzen“). */
import { useEffect, useRef, useState } from "react";
import type { PreviewLimit } from "../api";
import { useT } from "../i18n";
import { limitLines } from "../latex/previewNotice";

type Props = {
  limits: PreviewLimit[] | undefined;
  fontMissing: boolean;
  multiColumn: boolean;
  /** Seitenzahl des PDFs zum unveränderten Stand (sonst null) */
  pdfPages: number | null;
  previewPages: number;
  onCompile: () => void;
};

export function PreviewNotice({ limits, fontMissing, multiColumn, pdfPages, previewPages, onCompile }: Props) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const wrapper = useRef<HTMLSpanElement>(null);
  const lines = limitLines(limits, t);
  if (fontMissing) lines.push(t("Die Dokumentschrift ist nicht installiert – die Vorschau nutzt eine Ersatzschrift."));
  if (multiColumn) lines.push(t("Mehrspaltiger Satz wird erst im PDF sichtbar."));
  const matches = pdfPages !== null && pdfPages === previewPages;

  useEffect(() => {
    if (!open) return;
    const close = (event: MouseEvent) => {
      if (!wrapper.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => document.removeEventListener("mousedown", close);
  }, [open]);

  return (
    <span className="preview-notice" ref={wrapper}>
      <button
        type="button"
        className={`preview-notice-button${matches ? " exact" : ""}`}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={t("Seitenansicht ist eine Vorschau")}
        onClick={() => setOpen((value) => !value)}
      >
        {matches ? "✓" : "≈"} <span className="preview-notice-text">{matches ? t("entspricht PDF (Seitenzahl)") : t("Vorschau")}</span>
      </button>
      {open && (
        <div
          className="preview-notice-popup"
          role="dialog"
          aria-label={t("Seitenansicht ist eine Vorschau")}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              setOpen(false);
            }
          }}
        >
          <strong>{t("Seitenansicht ist eine Vorschau")}</strong>
          <p>{t("Seitenumbrüche entstehen erst beim Setzen mit TeX und können abweichen.")}</p>
          {lines.length > 0 && (
            <ul>
              {lines.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          )}
          {pdfPages !== null && (
            <p className="preview-notice-compare">
              {t("PDF")}: {pdfPages} · {t("Vorschau")}: {previewPages}
            </p>
          )}
          <button
            type="button"
            className="primary small"
            autoFocus
            onClick={() => {
              setOpen(false);
              onCompile();
            }}
          >
            {t("Exakt setzen (F5)")}
          </button>
        </div>
      )}
    </span>
  );
}
