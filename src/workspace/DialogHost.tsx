// Dialoge und Überlagerungen des Hauptfensters (Einstellungen, Zitat, Einrichtung, Titelmenü, Teilen, Add-on, Update,
// Systemprüfung, Folien-Editor, Befehlspalette, Datei-Bereich). Aus App.tsx ausgelagert: nur Props-Verdrahtung.
import { lazy, Suspense } from "react";
import type { ComponentProps, Dispatch, MutableRefObject, ReactNode, SetStateAction } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { AppInfo, SetupStatus, SystemCheck, UpdateInfo } from "../api";
import { AddonInstallDialog } from "../components/AddonInstallDialog";
import { Backstage } from "../components/Backstage";
import type { AppPrefs, BackstageView, RecentFile } from "../components/Backstage";
import { CitationDialog } from "../components/CitationDialog";
import type { CitationTab, CitationValue } from "../components/CitationDialog";
import { CommandPalette } from "../components/CommandPalette";
import { DocumentSettingsDialog } from "../components/DocumentSettingsDialog";
import { SetupScreen, UpdateDialog } from "../components/SetupScreen";
import { ShareDialog, TitleContextMenu } from "../components/ShareDialog";
import { SystemCheckDialog } from "../components/SystemCheckDialog";
import { languageInfo } from "../i18n";
import type { DocumentSettings } from "../latex/settings";
import { SHORTCUT_COMMANDS } from "../shortcuts/shortcuts";
import type { SlideFileActions, SlidesSession } from "../slides/model";
import type { DocState, OfferedRecovery } from "./documentState";

const SlideEditor = lazy(() => import("../slides/SlideEditor"));

type BackstageProps = ComponentProps<typeof Backstage>;
type CitationState = { initial: CitationValue | null; pos: number | null; tab?: CitationTab };

export type DialogHostProps = {
  /** Argument-Dialog für unbekannte Befehle (R4, `useCommandForms`) */
  commandDialog: ReactNode;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  prefs: AppPrefs;
  setPrefs: Dispatch<SetStateAction<AppPrefs>>;
  mode: "visual" | "code";
  docState: DocState | null;
  dirty: boolean;
  settings: DocumentSettings;
  customPreamble: string | null;
  setSettings: (next: DocumentSettings) => void;
  setCustomPreamble: (preamble: string | null) => void;
  appInfo: AppInfo | null;
  projectRoot: string | null;
  // Einstellungen, Zitat
  settingsDialog: { section?: string } | null;
  setSettingsDialog: (value: { section?: string } | null) => void;
  chooseBibliography: () => Promise<void>;
  citationDialog: CitationState | null;
  setCitationDialog: (value: CitationState | null) => void;
  ensureBibFile: () => Promise<string | null>;
  insertCitationValue: (value: CitationValue, pos: number | null) => void;
  // Einrichtung, Update, Systemprüfung
  setupView: "setup" | "uninstall" | null;
  setSetupView: (value: "setup" | "uninstall" | null) => void;
  setupStatus: SetupStatus | null;
  refreshSetup: () => Promise<unknown>;
  prepareQuit: () => Promise<boolean>;
  updateInfo: UpdateInfo | null;
  setUpdateInfo: (value: UpdateInfo | null) => void;
  checkForUpdates: BackstageProps["onCheckUpdates"];
  systemCheckOpen: boolean;
  setSystemCheckOpen: (value: boolean) => void;
  systemCheck: SystemCheck | null;
  systemCheckBusy: boolean;
  runSystemCheck: (openIfProblems: boolean) => Promise<void>;
  chooseBundle: () => Promise<unknown>;
  choosePackageDir: () => Promise<unknown>;
  chooseVersionDir: () => Promise<unknown>;
  chooseBackupDir: () => Promise<unknown>;
  enableOnline: () => Promise<unknown>;
  // Titelmenü, Teilen, Add-ons
  titleMenu: { x: number; y: number } | null;
  setTitleMenu: (value: { x: number; y: number } | null) => void;
  shareOpen: boolean;
  setShareOpen: (value: boolean) => void;
  saveRef: MutableRefObject<() => Promise<boolean>>;
  addonQueue: string[];
  setAddonQueue: Dispatch<SetStateAction<string[]>>;
  reloadAddons: () => void;
  // Folien-Editor
  slidesOpen: boolean;
  setSlidesOpen: (value: boolean) => void;
  slidesSession: SlidesSession | null;
  setSlidesSession: (session: SlidesSession) => void;
  slidesRef: MutableRefObject<SlidesSession | null>;
  slideActions: MutableRefObject<SlideFileActions | null>;
  rememberRecent: (path: string) => void;
  openDocument: (path?: string) => Promise<unknown>;
  // Befehlspalette
  paletteOpen: boolean;
  setPaletteOpen: (value: boolean) => void;
  runShortcut: (id: string) => unknown;
  // Datei-Bereich
  backstage: BackstageView | null;
  setBackstage: (value: BackstageView | null) => void;
  recent: RecentFile[];
  recovery: OfferedRecovery | null;
  newDocument: (template: Parameters<BackstageProps["onNew"]>[0]) => Promise<unknown>;
  newPresentation: (layout: Parameters<BackstageProps["onNewPresentation"]>[0]) => Promise<unknown>;
  showSlides: () => void;
  restoreRecovery: () => Promise<unknown>;
  discardRecovery: () => void;
  saveAs: () => Promise<boolean>;
  exportTex: () => Promise<unknown>;
  exportZip: () => Promise<unknown>;
  exportDocx: () => Promise<unknown>;
  exportAsWeb: (format: "html" | "md" | "epub") => Promise<unknown>;
  exportSerial: () => Promise<unknown>;
  exportPdf: () => Promise<unknown>;
};

export function DialogHost({
  commandDialog, t, notify, prefs, setPrefs, mode, docState, dirty, settings, customPreamble, setSettings, setCustomPreamble, appInfo, projectRoot,
  settingsDialog, setSettingsDialog, chooseBibliography, citationDialog, setCitationDialog, ensureBibFile, insertCitationValue,
  setupView, setSetupView, setupStatus, refreshSetup, prepareQuit, updateInfo, setUpdateInfo, checkForUpdates,
  systemCheckOpen, setSystemCheckOpen, systemCheck, systemCheckBusy, runSystemCheck, chooseBundle, choosePackageDir, chooseVersionDir, chooseBackupDir, enableOnline,
  titleMenu, setTitleMenu, shareOpen, setShareOpen, saveRef, addonQueue, setAddonQueue, reloadAddons,
  slidesOpen, setSlidesOpen, slidesSession, setSlidesSession, slidesRef, slideActions, rememberRecent, openDocument,
  paletteOpen, setPaletteOpen, runShortcut,
  backstage, setBackstage, recent, recovery, newDocument, newPresentation, showSlides, restoreRecovery, discardRecovery, saveAs, exportTex, exportZip, exportDocx, exportAsWeb, exportSerial, exportPdf,
}: DialogHostProps) {
  return (
    <>
      {settingsDialog && (
        <DocumentSettingsDialog
          settings={settings}
          customPreamble={customPreamble}
          availableFonts={appInfo?.availableFonts ?? ["Latin Modern Roman"]}
          initialSection={settingsDialog.section}
          onChooseBibliography={() => void chooseBibliography()}
          onApply={(next, preamble) => {
            setSettings(next);
            setCustomPreamble(preamble);
          }}
          onClose={() => setSettingsDialog(null)}
        />
      )}

      {commandDialog}

      {citationDialog && (
        <CitationDialog
          projectRoot={projectRoot}
          bibFile={settings.bibliography.file}
          initial={citationDialog.initial}
          initialTab={citationDialog.tab}
          onEnsureBibFile={ensureBibFile}
          onDone={(value) => {
            const pos = citationDialog.pos;
            setCitationDialog(null);
            if (value) insertCitationValue(value, pos);
          }}
        />
      )}

      {setupView && setupStatus && (
        <SetupScreen
          status={{ ...setupStatus, uninstallRequested: setupView === "uninstall" }}
          checkUpdates={prefs.checkUpdates}
          onCheckUpdatesChange={(checkUpdates) => setPrefs((current) => ({ ...current, checkUpdates }))}
          onClose={() => {
            setSetupView(null);
            void refreshSetup().catch(() => undefined);
          }}
          beforeQuit={prepareQuit}
        />
      )}
      {titleMenu && (
        <TitleContextMenu
          x={titleMenu.x}
          y={titleMenu.y}
          hasFile={Boolean(docState?.path && !docState.temporary)}
          onShare={() => setShareOpen(true)}
          onReveal={() => docState?.path && void revealItemInDir(docState.path)}
          onCopyPath={() => {
            if (!docState?.path) return;
            void navigator.clipboard.writeText(docState.path).then(() => notify(t("Dateipfad kopiert.")));
          }}
          onClose={() => setTitleMenu(null)}
        />
      )}
      {shareOpen && (
        <ShareDialog
          target={{
            path: docState?.path && !docState.temporary ? docState.path : null,
            name: docState?.name ?? "VisuTeX",
            savedAt: docState?.stamp?.modifiedMs ?? null,
            dirty,
            latexProject: docState?.kind === "tex",
            project: docState?.kind === "visutex",
          }}
          locale={languageInfo(prefs.language).locale}
          onSave={() => saveRef.current()}
          onShared={(message) => notify(message)}
          onClose={() => setShareOpen(false)}
        />
      )}
      {addonQueue.length > 0 && (
        <AddonInstallDialog
          key={addonQueue[0]}
          path={addonQueue[0]}
          onClose={() => setAddonQueue((queue) => queue.slice(1))}
          onInstalled={(manifest) => {
            setAddonQueue((queue) => queue.slice(1));
            reloadAddons();
            notify(
              `${t("Add-on installiert:")} ${manifest.name} ${manifest.version}` +
                (manifest.ribbon.length ? ` – ${t("Schaltflächen im Menüband unter „Add-ons“.")}` : ""),
            );
          }}
        />
      )}
      {updateInfo && (
        <UpdateDialog
          info={updateInfo}
          onSkip={() => {
            setPrefs((current) => ({ ...current, skipUpdate: updateInfo.latest }));
            setUpdateInfo(null);
          }}
          onClose={() => setUpdateInfo(null)}
          beforeQuit={prepareQuit}
        />
      )}

      {systemCheckOpen && (
        <SystemCheckDialog
          check={systemCheck}
          busy={systemCheckBusy}
          onRecheck={() => void runSystemCheck(false)}
          onChooseBundle={() => void chooseBundle()}
          onChoosePackageDir={() => void choosePackageDir()}
          onEnableOnline={() => void enableOnline()}
          onClose={() => setSystemCheckOpen(false)}
        />
      )}

      {slidesOpen && slidesSession && (
        <Suspense fallback={<div className="slide-editor loading">{t("Folien-Editor wird geladen …")}</div>}>
          <SlideEditor
            session={slidesSession}
            onSessionChange={(next) => {
              if (next.path && next.path !== slidesRef.current?.path) rememberRecent(next.path);
              setSlidesSession(next);
            }}
            onClose={() => setSlidesOpen(false)}
            onFileMenu={() => setBackstage("home")}
            onOpenFile={() => void openDocument()}
            actionsRef={slideActions}
            shortcuts={prefs.shortcuts}
            allowOnline={prefs.allowOnline}
            notify={notify}
          />
        </Suspense>
      )}
      {paletteOpen && (
        <CommandPalette
          shortcuts={prefs.shortcuts}
          language={prefs.language}
          isDisabled={(id) => SHORTCUT_COMMANDS.find((command) => command.id === id)?.scope === "editor" && (mode !== "visual" || backstage !== null)}
          onRun={(id) => void runShortcut(id)}
          onClose={() => setPaletteOpen(false)}
        />
      )}
      {backstage && (
        <Backstage
          key={backstage}
          initialView={backstage}
          mode={slidesOpen && slidesSession ? "slides" : "document"}
          slides={
            slidesOpen && slidesSession
              ? {
                  deck: slidesSession.deck,
                  path: slidesSession.path,
                  onMeta: (patch) => slideActions.current?.updateMeta(patch),
                  onExportPdf: () => {
                    setBackstage(null);
                    void slideActions.current?.exportPdf();
                  },
                  onExportLatex: () => {
                    setBackstage(null);
                    void slideActions.current?.exportLatex();
                  },
                }
              : null
          }
          canClose={Boolean(docState) || (slidesOpen && Boolean(slidesSession))}
          appInfo={appInfo}
          setup={setupStatus}
          onCheckUpdates={checkForUpdates}
          onSetupChanged={() => void refreshSetup().catch(() => undefined)}
          onShowSetup={(kind) => setSetupView(kind)}
          prefs={prefs}
          recent={recent}
          recovery={recovery ? { name: recovery.name, savedAt: recovery.savedAt } : null}
          onPrefsChange={setPrefs}
          onNew={(template) => void newDocument(template)}
          onNewPresentation={(layout) => void newPresentation(layout)}
          onOpenPresentation={slidesSession && !slidesOpen ? showSlides : null}
          onShowDocument={
            slidesOpen && docState
              ? () => {
                  setSlidesOpen(false);
                  setBackstage(null);
                }
              : null
          }
          onOpen={(path) => void openDocument(path)}
          onRestore={() => void restoreRecovery()}
          onDiscardRecovery={discardRecovery}
          onSave={() => {
            const saving = slidesOpen && slideActions.current ? slideActions.current.save(false) : saveRef.current();
            void saving.then((ok) => ok && setBackstage(null));
          }}
          onSaveAs={() => {
            const saving = slidesOpen && slideActions.current ? slideActions.current.save(true) : saveAs();
            void saving.then((ok) => ok && setBackstage(null));
          }}
          onExportTex={() => void exportTex()}
          onExportZip={() => void exportZip()}
          onExportDocx={() => void exportDocx()}
          onExportWeb={(format) => void exportAsWeb(format)}
          onExportSerial={() => void exportSerial()}
          onExportPdf={() => void exportPdf()}
          onAddonsChanged={reloadAddons}
          onChoosePackageDir={() => void choosePackageDir()}
          onChooseVersionDir={() => void chooseVersionDir()}
          onChooseBackupDir={() => void chooseBackupDir()}
          onChooseBundle={() => void chooseBundle()}
          onSystemCheck={() => {
            setSystemCheckOpen(true);
            void runSystemCheck(false);
          }}
          onClose={() => setBackstage(null)}
        />
      )}
    </>
  );
}
