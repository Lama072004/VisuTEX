// Titelleiste: Schnellzugriff, Dokumentname, Ansichtsumschalter, PDF-Vorschau, Kompilieren. Aus App.tsx ausgelagert.
import type { Dispatch, SetStateAction } from "react";
import { Braces, Eye, PanelRight, Play, Presentation } from "lucide-react";
import type { AppPrefs, BackstageView } from "../components/Backstage";
import { QuickAccessBar } from "../components/QuickAccess";
import type { RibbonActions, ViewState } from "../components/Ribbon";
import { SHORTCUT_COMMANDS } from "../shortcuts/shortcuts";
import type { DocState } from "./documentState";

export type TitleBarProps = {
  prefs: AppPrefs;
  setPrefs: Dispatch<SetStateAction<AppPrefs>>;
  mode: "visual" | "code";
  docState: DocState | null;
  dirty: boolean;
  customPreamble: string | null;
  view: ViewState;
  setView: Dispatch<SetStateAction<ViewState>>;
  actions: RibbonActions;
  t: (text: string) => string;
  runShortcut: (id: string) => boolean;
  setMode: (next: "visual" | "code") => Promise<unknown>;
  showSlides: () => void;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  setTitleMenu: Dispatch<SetStateAction<{ x: number; y: number } | null>>;
};

export function TitleBar({ prefs, setPrefs, mode, docState, dirty, customPreamble, view, setView, actions, t, runShortcut, setMode, showSlides, setBackstage, setTitleMenu }: TitleBarProps) {
  return (
    <header
      className="titlebar"
      onContextMenu={(event) => {
        // Rechtsklick auf die Titelleiste (nicht in Eingabefeldern): Teilen und Dateiaktionen
        if ((event.target as HTMLElement).closest("input, textarea, select")) return;
        event.preventDefault();
        setTitleMenu({ x: event.clientX, y: event.clientY });
      }}
    >
      <div className="titlebar-actions">
        <QuickAccessBar
          items={prefs.quickAccess}
          isDisabled={(id) => SHORTCUT_COMMANDS.find((command) => command.id === id)?.scope === "editor" && mode !== "visual"}
          onRun={(id) => void runShortcut(id)}
          onChange={(quickAccess) => setPrefs((current) => ({ ...current, quickAccess }))}
          onMoreOptions={() => setBackstage("options")}
        />
      </div>
      <div className="titlebar-name">
        <strong>{docState?.name ?? "VisuTeX"}</strong>
        {dirty && <span className="dirty-dot" title={t("Ungespeicherte Änderungen")}>●</span>}
        {customPreamble && <span className="badge" title={t("Dieses Dokument verwendet eine eigene Präambel.")}>{t("eigene Präambel")}</span>}
        {!customPreamble && docState?.partial && <span className="badge" title={t("Datei ohne Präambel (z. B. ein Kapitel für \\input): Gespeichert wird nur der Inhalt.")}>{t("Teildatei")}</span>}
      </div>
      <div className="titlebar-actions right">
        <div className="segmented" role="group" aria-label={t("Ansicht")}>
          <button type="button" className={mode === "visual" ? "active" : ""} data-tip="view.visual" onClick={() => void setMode("visual")}>
            <Eye size={15} /> {t("Visuell")}
          </button>
          <button type="button" className={mode === "code" ? "active" : ""} data-tip="view.code" onClick={() => void setMode("code")}>
            <Braces size={15} /> LaTeX
          </button>
          <button type="button" data-tip="view.slides" onClick={showSlides}>
            <Presentation size={15} /> {t("Folien")}
          </button>
        </div>
        <button
          type="button"
          className={`titlebar-toggle${view.showPdf ? " active" : ""}`}
          data-tip="view.togglePdf"
          aria-label={t("PDF-Vorschau")}
          aria-pressed={view.showPdf}
          onClick={() => setView((value) => ({ ...value, showPdf: !value.showPdf }))}
        >
          <PanelRight size={15} /> {t("Vorschau")}
        </button>
        <button type="button" className="primary small" data-tip="file.compile" disabled={view.compiling} onClick={() => actions.compile()}>
          <Play size={14} /> {view.compiling ? t("Kompiliere …") : t("Kompilieren")}
        </button>
      </div>
    </header>
  );
}
