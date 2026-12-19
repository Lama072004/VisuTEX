// Statuszeile (Seite X von ≈ N, K1-Vorschauhinweis, Wörter, Sprache, TeX, Zoom) und Hinweiszeilen. Aus App.tsx ausgelagert.
import type { Dispatch, ReactNode, SetStateAction } from "react";
import type { Analysis, AppInfo } from "../api";
import type { RibbonActions, ViewState } from "../components/Ribbon";
import { PreviewNotice } from "../components/PreviewNotice";
import { WordCount } from "./WordCount";
import { documentLanguage } from "../latex/languages";
import type { DocumentSettings } from "../latex/settings";
import type { Notice } from "./documentState";

export type StatusBarProps = {
  mode: "visual" | "code";
  paged: boolean;
  currentPage: number;
  pageCount: number;
  previewMatchesPdf: boolean;
  pdfPagesForCurrent: number | null;
  previewFontMissing: boolean;
  analysis: Analysis | null;
  settings: DocumentSettings;
  appInfo: AppInfo | null;
  view: ViewState;
  setView: Dispatch<SetStateAction<ViewState>>;
  actions: RibbonActions;
  t: (text: string) => string;
  /** Kennung des Dokuments für Wortziel und Tagesfortschritt */
  document: string;
  /** Einträge der Code-Add-ons (`AddonStatusItems`) */
  extra?: ReactNode;
};

export function StatusBar({ mode, paged, currentPage, pageCount, previewMatchesPdf, pdfPagesForCurrent, previewFontMissing, analysis, settings, appInfo, view, setView, actions, t, extra, document }: StatusBarProps) {
  return (
    <footer className="statusbar">
      <span>
        {mode === "visual"
          ? paged
            ? `${t("Seite")} ${currentPage} ${t("von")} ${previewMatchesPdf ? "" : "≈ "}${pageCount}`
            : t("Endlosansicht")
          : t("LaTeX-Code")}
      </span>
      {mode === "visual" && (
        <PreviewNotice
          limits={analysis?.previewLimits}
          fontMissing={previewFontMissing}
          multiColumn={settings.columns > 1}
          pdfPages={pdfPagesForCurrent}
          previewPages={pageCount}
          onCompile={() => {
            setView((value) => ({ ...value, showPdf: true }));
            void actions.compile();
          }}
        />
      )}
      {view.showPdf && (view.compiling || pdfPagesForCurrent !== null) && (
        <span className={`pdf-state${view.compiling ? " busy" : " current"}`} aria-live="polite">
          {view.compiling ? t("PDF wird gesetzt …") : `✓ ${t("PDF aktuell (exakt)")}`}
        </span>
      )}
      {analysis ? <WordCount key={document} words={analysis.words} document={document} /> : <span />}
      <span title={t("Dokumentsprache")}>{documentLanguage(settings.language).name}</span>
      {analysis?.duplicateLabels.length ? <span className="status-error">{t("Doppelte Labels:")} {analysis.duplicateLabels.join(", ")}</span> : null}
      <span className="spacer" />
      {extra}
      <span>{appInfo?.bundle.kind === "online" ? t("TeX: Online-Bundle") : appInfo ? t("TeX: offline") : ""}</span>
      <label className="zoom-control">
        <input type="range" min={50} max={200} step={10} value={view.zoom} onChange={(event) => {
          // Wert sofort lesen – im verzögerten Updater ist event.currentTarget bereits null (Absturz)
          const zoom = Number(event.currentTarget.value);
          setView((value) => ({ ...value, zoom }));
        }} aria-label={t("Zoom")} />
        {view.zoom}%
      </label>
    </footer>
  );
}

/** Laufender Word-Export: Fortschritt und Abbruch. */
export function ExportProgress({ progress, onCancel, t, label = "Word-Dokument wird erstellt …" }: { progress: { done: number; total: number }; onCancel: () => void; t: (text: string) => string; label?: string }) {
  return (
    <span className="export-progress" role="status">
      {t(label)}
      {progress.total > 0 && ` ${progress.done}/${progress.total}`}
      <button type="button" onClick={onCancel}>{t("Abbrechen")}</button>
    </span>
  );
}

/** Hinweiszeilen unten rechts (Klick schließt). */
export function NoticeList({ notices, setNotices }: { notices: Notice[]; setNotices: Dispatch<SetStateAction<Notice[]>> }) {
  return (
    <div className="notices" aria-live="polite">
      {notices.map((notice) => (
        <div key={notice.id} className={`notice ${notice.kind}`} onClick={() => setNotices((current) => current.filter((entry) => entry.id !== notice.id))}>
          {notice.message}
        </div>
      ))}
    </div>
  );
}
