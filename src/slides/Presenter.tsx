// Bildschirmpräsentation im Vollbild: zeigt Editor-Folien oder die Seiten des gesetzten PDFs.
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import { api } from "../api";
import type { PageSize } from "../api";
import { useT } from "../i18n";

export type Viewport = { w: number; h: number };

type Props = {
  count: number;
  start: number;
  onClose: () => void;
  children: (index: number, viewport: Viewport) => ReactNode;
};

export function Presenter({ count, start, onClose, children }: Props) {
  const t = useT();
  const [index, setIndex] = useState(() => Math.max(0, Math.min(count - 1, start)));
  const [viewport, setViewport] = useState<Viewport>({ w: window.innerWidth, h: window.innerHeight });
  const rootRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const element = rootRef.current;
    element?.focus();
    void element?.requestFullscreen?.().catch(() => undefined);
    const resize = () => setViewport({ w: window.innerWidth, h: window.innerHeight });
    const leave = () => {
      if (!document.fullscreenElement) closeRef.current();
    };
    window.addEventListener("resize", resize);
    document.addEventListener("fullscreenchange", leave);
    return () => {
      window.removeEventListener("resize", resize);
      document.removeEventListener("fullscreenchange", leave);
      if (document.fullscreenElement) void document.exitFullscreen().catch(() => undefined);
    };
  }, []);
  const next = () => setIndex((value) => Math.max(0, Math.min(count - 1, value + 1)));
  const previous = () => setIndex((value) => Math.max(0, value - 1));
  return (
    <div
      ref={rootRef}
      className="slide-presenter"
      role="dialog"
      aria-label={t("Bildschirmpräsentation")}
      tabIndex={-1}
      onClick={next}
      onContextMenu={(event) => {
        event.preventDefault();
        previous();
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (["ArrowRight", "ArrowDown", "PageDown", " ", "Enter", "n"].includes(event.key)) next();
        else if (["ArrowLeft", "ArrowUp", "PageUp", "Backspace", "p"].includes(event.key)) previous();
        else if (event.key === "Home") setIndex(0);
        else if (event.key === "End") setIndex(Math.max(0, count - 1));
        else if (event.key === "Escape") onClose();
        else return;
        event.preventDefault();
      }}
    >
      {count > 0 ? children(index, viewport) : <p>{t("Keine sichtbaren Folien.")}</p>}
      <div className="slide-presenter-bar" onClick={(event) => event.stopPropagation()}>
        <button type="button" onClick={previous} aria-label={t("Vorherige Folie")}>‹</button>
        <span>{count > 0 ? index + 1 : 0} / {count}</span>
        <button type="button" onClick={next} aria-label={t("Nächste Folie")}>›</button>
        <button type="button" onClick={onClose}>{t("Beenden")}</button>
      </div>
    </div>
  );
}

/** Eine Seite des PDFs, bildschirmfüllend (Vektor, bei Fehler als Bild). */
export function PdfSlide({ pdfId, page, size, viewport }: { pdfId: number; page: number; size: PageSize; viewport: Viewport }) {
  const [url, setUrl] = useState("");
  // Der Maßstab zählt nur für den Rückfall auf ein Rasterbild
  const scale = Math.min(viewport.w / size.width, viewport.h / size.height);
  const scaleRef = useRef(scale);
  scaleRef.current = scale;
  useEffect(() => {
    let cancelled = false;
    let created = "";
    void api
      .renderPdfPageSvg(pdfId, page)
      .then((svg) => new Blob([svg], { type: "image/svg+xml" }))
      .catch(() => api.renderPdfPage(pdfId, page, scaleRef.current * window.devicePixelRatio))
      .then((blob) => {
        if (cancelled) return;
        created = URL.createObjectURL(blob);
        setUrl(created);
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
      // erst nach dem nächsten Bild freigeben, sonst blitzt die Fläche schwarz auf
      window.setTimeout(() => created && URL.revokeObjectURL(created), 1000);
    };
  }, [pdfId, page]);
  return url ? <img className="slide-presenter-page" src={url} alt="" draggable={false} style={{ width: size.width * scale, height: size.height * scale }} /> : null;
}
