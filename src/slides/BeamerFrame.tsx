/**
 * Folie eines geöffneten Beamer-Dokuments (R9): Der Rahmen `\begin{frame}…\end{frame}` ist LaTeX-Code und wird als
 * solcher bearbeitet. Layout und Aussehen bestimmt das Beamer-Thema der Datei; die Präambel und der Text zwischen
 * den Folien bleiben unverändert erhalten (siehe `core/beamer.rs`).
 */
import { useEffect, useRef, useState } from "react";
import { api, errorText } from "../api";
import { useT } from "../i18n";
import { frameLine } from "./model";
import type { Slide, SlideDeck } from "./model";

type Props = {
  slide: Slide;
  deck: SlideDeck;
  index: number;
  /** `record`: Eintrag im Rückgängig-Verlauf (bei jedem Tastendruck nicht) */
  onChange: (patch: Partial<Pick<Slide, "frame" | "before" | "hidden">>, record: boolean) => void;
  allowOnline: boolean;
};

export function BeamerFrame({ slide, deck, index, onChange, allowOnline }: Props) {
  const t = useT();
  const [preview, setPreview] = useState<{ url: string; page: number; pages: number } | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const urlRef = useRef<string | null>(null);
  useEffect(() => () => { if (urlRef.current) URL.revokeObjectURL(urlRef.current); }, []);
  // eine andere Folie: das alte Vorschaubild gehört nicht mehr dazu
  useEffect(() => {
    setPreview(null);
    setMessage("");
  }, [index]);
  /** Setzt die ganze Präsentation und zeigt die Seite, auf der der Rahmen dieser Folie beginnt (über SyncTeX). */
  const refresh = async () => {
    const line = frameLine(deck, index);
    if (line === null) {
      setMessage(t("Ausgeblendete Folien erscheinen nicht im PDF."));
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      const result = await api.slidesCompile(deck, allowOnline);
      const point = await api.synctexToPdf(result.pdfId, line);
      const page = point?.page ?? 0;
      const blob = await api.renderPdfPage(result.pdfId, page, 1.2);
      if (urlRef.current) URL.revokeObjectURL(urlRef.current);
      const url = URL.createObjectURL(blob);
      urlRef.current = url;
      setPreview({ url, page: page + 1, pages: result.pages.length });
    } catch (error) {
      setMessage(errorText(error));
    } finally {
      setBusy(false);
    }
  };
  const rows = Math.min(30, Math.max(10, (slide.frame ?? "").split("\n").length + 2));
  return (
    <div className="beamer-frame" data-testid="beamer-frame">
      <p className="beamer-note">
        {t("Beamer-Präsentation: Der Folieninhalt ist LaTeX. Aussehen und Aufteilung kommen vom Thema der Datei; die Präambel bleibt unverändert.")}
      </p>
      <div className="beamer-preview">
        <div className="beamer-preview-bar">
          <button type="button" disabled={busy} onClick={() => void refresh()}>
            {busy ? t("Kompiliere …") : t("Vorschau der Folie")}
          </button>
          {preview && <span className="muted">{`${t("Seite")} ${preview.page} ${t("von")} ${preview.pages}`}</span>}
          {message && <span className="beamer-preview-error">{message}</span>}
        </div>
        {preview && <img src={preview.url} alt={t("Vorschau der Folie")} className="beamer-preview-image" />}
      </div>
      <label className="beamer-field">
        <span>{`${t("Folie")} ${index + 1} ${t("von")} ${deck.slides.length} – \\begin{frame} … \\end{frame}`}</span>
        <textarea
          className="code-input beamer-code"
          aria-label={t("LaTeX-Code der Folie")}
          spellCheck={false}
          rows={rows}
          value={slide.frame ?? ""}
          onChange={(event) => onChange({ frame: event.currentTarget.value }, false)}
          onBlur={(event) => onChange({ frame: event.currentTarget.value }, true)}
        />
      </label>
      <details className="beamer-before">
        <summary>{t("Text vor dieser Folie (z. B. \\section, Kommentare)")}</summary>
        <textarea
          className="code-input"
          aria-label={t("Text vor dieser Folie")}
          spellCheck={false}
          rows={4}
          value={slide.before ?? ""}
          onChange={(event) => onChange({ before: event.currentTarget.value }, false)}
          onBlur={(event) => onChange({ before: event.currentTarget.value }, true)}
        />
      </details>
    </div>
  );
}
