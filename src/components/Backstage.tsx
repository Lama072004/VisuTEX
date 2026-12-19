/** Datei-Bereich (wie „Datei“ in Word): Neu/Vorlagen, Öffnen, Speichern, Export, Add-ons, Optionen, Info.
 *  Gemeinsam für Dokument und Präsentation: Speichern/Exportieren wirken auf den aktiven Bereich, Neu/Öffnen wechseln
 *  bei Bedarf zwischen Dokument und Folien. */
import { useEffect, useRef, useState } from "react";
import type { ReactNode } from "react";
import {
  ArrowLeft,
  FileArchive,
  BookOpen,
  FileDown,
  Globe,
  Hash,
  Mails,
  FilePlus,
  FileText,
  FileType,
  FolderOpen,
  LayoutTemplate,
  GraduationCap,
  History,
  Info,
  Keyboard,
  Presentation,
  Puzzle,
  Save,
  Settings,
  SlidersHorizontal,
} from "lucide-react";
import { api, errorText } from "../api";
import type { AppInfo, SetupStatus, TemplateInfo } from "../api";
import { useT } from "../i18n";
import type { UiLanguage } from "../i18n";
import { UI_LANGUAGES } from "../i18n";
import { AddonManager } from "./AddonManager";
import { QuickAccessPanel } from "./QuickAccess";
import { ShortcutsPanel } from "../shortcuts/ShortcutsPanel";
import type { ShortcutOverrides } from "../shortcuts/shortcuts";
import type { SlideDeck } from "../slides/model";
import { DOCUMENT_LANGUAGES } from "../latex/languages";

export type AppPrefs = {
  language: UiLanguage;
  theme: "system" | "light" | "dark";
  accent: string;
  autosave: boolean;
  allowOnline: boolean;
  autoCompile: boolean;
  /** Verknüpfte Daten (CSV/Excel) beim Öffnen automatisch aktualisieren */
  autoUpdateData: boolean;
  /** Rechtschreibprüfung mit System-Wörterbüchern */
  spellcheck: boolean;
  /** Speicherort für online nachgeladene TeX-Pakete (leer = Standard im App-Datenordner). */
  packageCacheDir: string;
  /** Eigene TeX-Bundle-Datei statt der mitgelieferten (leer = mitgeliefert). */
  bundlePath: string;
  /** Abweichungen von der Standardbelegung der Tastenkürzel. */
  shortcuts: ShortcutOverrides;
  /** Beim Start bei GitHub nach einer neueren Version suchen. */
  checkUpdates: boolean;
  /** Übersprungene Version (kein Hinweis mehr beim Start). */
  skipUpdate: string;
  /** Symbolleiste für den Schnellzugriff (Befehls-IDs, siehe shortcuts/quickAccess.ts) */
  quickAccess: string[];
  /** Versionsverlauf in der Projektdatei (.visutex) mitspeichern – reist mit der Datei */
  versionsInProject: boolean;
  /** Verlauf einzelner .tex-Dateien: App-Datenordner, Ordner neben dem Dokument oder eigener Ordner */
  versionLocation: "app" | "beside" | "custom";
  versionDir: string;
  /** Sicherungsordner für die automatische Sicherung gespeicherter Dokumente (leer = aus). */
  backupDir: string;
  /** Abstand der automatischen Sicherung in Minuten. */
  backupMinutes: number;
  /** Name für Änderungen und Kommentare (Änderungen nachverfolgen, PDF-Notizen) */
  reviewerName: string;
  /** Kürzel für Änderungen (`id` im Paket changes): Buchstaben/Ziffern */
  reviewerInitials: string;
};

export type RecentFile = { path: string; name: string; openedAt: number };

export type BackstageView = "home" | "open" | "export" | "properties" | "addons" | "shortcuts" | "options" | "info";

type DeckMeta = Partial<Pick<SlideDeck, "title" | "subtitle" | "author" | "date" | "language">>;

/** Angaben zur offenen Präsentation, wenn der Datei-Bereich aus dem Folien-Editor geöffnet wurde. */
export type SlidesFileContext = {
  deck: SlideDeck;
  path: string | null;
  onMeta: (patch: DeckMeta) => void;
  onExportPdf: () => void;
  onExportLatex: () => void;
};

type Props = {
  initialView: BackstageView;
  /** Aktiver Bereich: Speichern/Exportieren wirken darauf. */
  mode: "document" | "slides";
  /** Folien-Bereich (nur bei mode = "slides") */
  slides: SlidesFileContext | null;
  /** Zurück möglich (Dokument offen bzw. Folien-Editor aktiv) */
  canClose: boolean;
  appInfo: AppInfo | null;
  /** Installationsstand (null: Browser bzw. noch unbekannt) */
  setup: SetupStatus | null;
  /** Manuelle Update-Suche; liefert eine Meldung, falls kein Update-Dialog erscheint. */
  onCheckUpdates: () => Promise<string>;
  onSetupChanged: () => void;
  onShowSetup: (kind: "setup" | "uninstall") => void;
  prefs: AppPrefs;
  recent: RecentFile[];
  recovery: { name: string; savedAt: number } | null;
  onPrefsChange: (prefs: AppPrefs) => void;
  onNew: (template: TemplateInfo | null) => void;
  /** Neue Präsentation im Folien-Editor */
  onNewPresentation: (layout: "title" | "blank") => void;
  /** Zur offenen Präsentation wechseln (null: keine offen bzw. schon aktiv) */
  onOpenPresentation: (() => void) | null;
  /** Zum offenen Dokument wechseln (null: keines offen bzw. schon aktiv) */
  onShowDocument: (() => void) | null;
  onOpen: (path?: string) => void;
  onRestore: () => void;
  onDiscardRecovery: () => void;
  onSave: () => void;
  onSaveAs: () => void;
  onExportTex: () => void;
  onExportZip: () => void;
  onExportDocx: () => void;
  onExportWeb: (format: "html" | "md" | "epub") => void;
  onExportSerial: () => void;
  onExportPdf: () => void;
  onAddonsChanged: () => void;
  onChoosePackageDir: () => void;
  onChooseVersionDir: () => void;
  onChooseBackupDir: () => void;
  onChooseBundle: () => void;
  onSystemCheck: () => void;
  onClose: () => void;
};

function NavButton({ active, onClick, icon, label }: { active?: boolean; onClick: () => void; icon: ReactNode; label: string }) {
  return (
    <button type="button" className={`backstage-nav-button${active ? " active" : ""}`} onClick={onClick}>
      {icon}
      <span>{label}</span>
    </button>
  );
}

export function Backstage(props: Props) {
  const t = useT();
  const [view, setView] = useState<BackstageView>(props.initialView);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateMessage, setUpdateMessage] = useState("");
  const installed = props.setup?.state?.mode === "installed" ? props.setup.state : null;
  const checkUpdates = async () => {
    setUpdateBusy(true);
    setUpdateMessage("");
    setUpdateMessage(await props.onCheckUpdates());
    setUpdateBusy(false);
  };
  const setAutostart = async (enabled: boolean) => {
    try {
      await api.setupSetAutostart(enabled);
      setUpdateMessage("");
    } catch (error) {
      setUpdateMessage(errorText(error));
    }
    props.onSetupChanged();
  };
  const [templates, setTemplates] = useState<TemplateInfo[]>([]);
  useEffect(() => {
    void api.templatesList().then(setTemplates).catch(() => setTemplates([]));
  }, []);
  const { prefs, onPrefsChange, slides } = props;
  const setPref = (patch: Partial<AppPrefs>) => onPrefsChange({ ...prefs, ...patch });
  const isSlides = props.mode === "slides" && slides !== null;
  const closeRef = useRef(props.onClose);
  closeRef.current = props.onClose;
  useEffect(() => {
    if (!props.canClose) return;
    const listener = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      // offene Dialoge (z. B. Rückfragen) zuerst
      if (document.querySelector('.modal-backdrop, [aria-modal="true"]')) return;
      event.preventDefault();
      closeRef.current();
    };
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, [props.canClose]);

  const presentationCards = (
    <>
      <button type="button" className="template-card" onClick={() => props.onNewPresentation("title")}>
        <div className="template-thumb thumb-slides">
          <Presentation size={34} />
        </div>
        <strong>{t("Neue Präsentation")}</strong>
        <small>{t("Mit Titelfolie")} – {t("Export als LaTeX-Beamer bzw. PDF")}</small>
      </button>
      <button type="button" className="template-card" onClick={() => props.onNewPresentation("blank")}>
        <div className="template-thumb thumb-slides">
          <LayoutTemplate size={34} />
        </div>
        <strong>{t("Leere Präsentation")}</strong>
        <small>{t("Eine leere Folie zum freien Gestalten")}</small>
      </button>
      {props.onOpenPresentation && (
        <button type="button" className="template-card" onClick={props.onOpenPresentation}>
          <div className="template-thumb thumb-slides">
            <Presentation size={34} />
          </div>
          <strong>{t("Zur offenen Präsentation")}</strong>
          <small>{t("Folien-Editor mit der zuletzt bearbeiteten Präsentation öffnen")}</small>
        </button>
      )}
    </>
  );
  const documentCards = (
    <>
      {templates.map((template) => (
        <button key={`${template.source}-${template.id}`} type="button" className="template-card" onClick={() => props.onNew(template)}>
          <div className={`template-thumb thumb-${template.id}`}>
            {["abschlussarbeit", "projektbericht-englisch", "seminararbeit", "laborprotokoll", "praktikumsbericht"].includes(template.id) ? <GraduationCap size={34} /> : <FileText size={34} />}
          </div>
          <strong>{t(template.name)}</strong>
          <small>{t(template.description)}</small>
        </button>
      ))}
      {props.onShowDocument && (
        <button type="button" className="template-card" onClick={props.onShowDocument}>
          <div className="template-thumb">
            <FileText size={34} />
          </div>
          <strong>{t("Zum offenen Dokument")}</strong>
          <small>{t("Zurück zum Dokument – die Präsentation bleibt geöffnet")}</small>
        </button>
      )}
    </>
  );

  return (
    <div className="backstage" role="dialog" aria-label={t("Datei")}>
      <nav className="backstage-nav">
        <button type="button" className="backstage-back" onClick={props.onClose} disabled={!props.canClose} aria-label={isSlides ? t("Zurück zu den Folien") : t("Zurück zum Dokument")}>
          <ArrowLeft size={20} />
        </button>
        <NavButton active={view === "home"} onClick={() => setView("home")} icon={<FilePlus size={18} />} label={t("Neu")} />
        <NavButton active={view === "open"} onClick={() => setView("open")} icon={<FolderOpen size={18} />} label={t("Öffnen")} />
        <NavButton onClick={props.onSave} icon={<Save size={18} />} label={t("Speichern")} />
        <NavButton onClick={props.onSaveAs} icon={<Save size={18} />} label={t("Speichern unter")} />
        <NavButton active={view === "export"} onClick={() => setView("export")} icon={<FileDown size={18} />} label={t("Exportieren")} />
        {isSlides && (
          <NavButton active={view === "properties"} onClick={() => setView("properties")} icon={<SlidersHorizontal size={18} />} label={t("Eigenschaften")} />
        )}
        <div className="backstage-nav-spacer" />
        <NavButton active={view === "addons"} onClick={() => setView("addons")} icon={<Puzzle size={18} />} label={t("Add-ons")} />
        <NavButton active={view === "shortcuts"} onClick={() => setView("shortcuts")} icon={<Keyboard size={18} />} label={t("Tastenkürzel")} />
        <NavButton active={view === "options"} onClick={() => setView("options")} icon={<Settings size={18} />} label={t("Optionen")} />
        <NavButton active={view === "info"} onClick={() => setView("info")} icon={<Info size={18} />} label={t("Info")} />
      </nav>
      <main className="backstage-main">
        {view === "home" && (
          <>
            <h1>{t("Neu")}</h1>
            {props.recovery && (
              <div className="recovery-banner">
                <History size={20} />
                <div>
                  <strong>{t("Nicht gespeicherte Änderungen gefunden")}</strong>
                  <p>{props.recovery.name} · {new Date(props.recovery.savedAt).toLocaleString()}</p>
                </div>
                <button type="button" className="primary" onClick={props.onRestore}>{t("Wiederherstellen")}</button>
                <button type="button" onClick={props.onDiscardRecovery}>{t("Verwerfen")}</button>
              </div>
            )}
            {isSlides ? (
              <>
                <h2>{t("Präsentation")}</h2>
                <div className="template-grid">{presentationCards}</div>
                <h2>{t("Dokument")}</h2>
                <div className="template-grid">{documentCards}</div>
              </>
            ) : (
              <>
                <h2>{t("Dokument")}</h2>
                <div className="template-grid">{documentCards}</div>
                <h2>{t("Präsentation")}</h2>
                <div className="template-grid">{presentationCards}</div>
              </>
            )}
            {props.recent.length > 0 && (
              <>
                <h2>{t("Zuletzt verwendet")}</h2>
                <RecentList recent={props.recent} onOpen={props.onOpen} />
              </>
            )}
          </>
        )}
        {view === "open" && (
          <>
            <h1>{t("Öffnen")}</h1>
            <button type="button" className="primary big" onClick={() => props.onOpen()}>
              <FolderOpen size={18} /> {t("Datei auswählen …")}
            </button>
            <p className="muted">{t("VisuTeX-Projekte (.visutex, ältere .json), LaTeX-Dateien (.tex) aus beliebigen Quellen, Word-Dokumente (.docx, werden als neues Dokument übernommen) und Präsentationen (.vtxslides).")}</p>
            <h2>{t("Zuletzt verwendet")}</h2>
            <RecentList recent={props.recent} onOpen={props.onOpen} />
          </>
        )}
        {view === "export" && (
          <>
            <h1>{t("Exportieren")}</h1>
            {isSlides ? (
              <div className="export-options">
                <button type="button" className="export-card" onClick={slides.onExportPdf}>
                  <FileDown size={28} />
                  <strong>{t("PDF")}</strong>
                  <small>{t("Kompiliert die Präsentation mit der eingebauten Engine und speichert das PDF.")}</small>
                </button>
                <button type="button" className="export-card" onClick={slides.onExportLatex}>
                  <FileText size={28} />
                  <strong>{t("LaTeX-Beamer (.tex)")}</strong>
                  <small>{t("Vollständiges Beamer-Dokument inkl. Bilder – kompiliert mit pdfLaTeX, XeLaTeX und LuaLaTeX.")}</small>
                </button>
              </div>
            ) : (
            <div className="export-options">
              <button type="button" className="export-card" onClick={props.onExportTex}>
                <FileText size={28} />
                <strong>{t("LaTeX-Dokument (.tex)")}</strong>
                <small>{t("Vollständiges Dokument inkl. Bilder, Literatur und Add-on-Dateien – kompiliert mit pdfLaTeX, XeLaTeX und LuaLaTeX (TeX Live, MiKTeX, Overleaf).")}</small>
              </button>
              <button type="button" className="export-card" onClick={props.onExportZip}>
                <FileArchive size={28} />
                <strong>{t("LaTeX-Projekt (ZIP)")}</strong>
                <small>{t("Eine ZIP-Datei mit .tex, Bildern und Literatur – zum Hochladen bei Overleaf oder für jeden anderen LaTeX-Editor.")}</small>
              </button>
              <button type="button" className="export-card" onClick={props.onExportDocx}>
                <FileType size={28} />
                <strong>{t("Word-Dokument (.docx)")}</strong>
                <small>{t("Für Betreuer und Kollegen ohne LaTeX: Text, Tabellen, Bilder, Formeln, Fußnoten, Kommentare und Änderungen als bearbeitbare Word-Elemente.")}</small>
              </button>
              <button type="button" className="export-card" onClick={() => props.onExportWeb("html")}>
                <Globe size={28} />
                <strong>{t("Webseite (.html)")}</strong>
                <small>{t("Eine Datei mit Bildern und Formeln – zum Lesen im Browser oder Veröffentlichen.")}</small>
              </button>
              <button type="button" className="export-card" onClick={() => props.onExportWeb("epub")}>
                <BookOpen size={28} />
                <strong>{t("E-Book (.epub)")}</strong>
                <small>{t("Für Lesegeräte und Tablets, mit Inhaltsverzeichnis und einem Kapitel je Abschnitt.")}</small>
              </button>
              <button type="button" className="export-card" onClick={() => props.onExportWeb("md")}>
                <Hash size={28} />
                <strong>{t("Markdown (.md)")}</strong>
                <small>{t("Schlichter Text mit Überschriften, Listen, Tabellen und Formeln als TeX.")}</small>
              </button>
              <button type="button" className="export-card" onClick={props.onExportSerial}>
                <Mails size={28} />
                <strong>{t("Serienbriefe (viele PDFs)")}</strong>
                <small>{t("Je Zeile einer CSV- oder Excel-Datei ein PDF; Platzhalter wie {{Name}} im Text werden ersetzt.")}</small>
              </button>
              <button type="button" className="export-card" onClick={props.onExportPdf}>
                <FileDown size={28} />
                <strong>{t("PDF")}</strong>
                <small>{t("Kompiliert das Dokument mit der eingebauten Engine und speichert das PDF.")}</small>
              </button>
            </div>
            )}
          </>
        )}
        {view === "properties" && isSlides && (
          <>
            <h1>{t("Eigenschaften")}</h1>
            <div className="form-grid two-columns options-grid">
              {(["title", "subtitle", "author", "date"] as const).map((key) => (
                <label key={key} className="form-field">
                  <span>{t({ title: "Titel", subtitle: "Untertitel", author: "Autor/in", date: "Datum" }[key])}</span>
                  <input value={slides.deck[key]} onChange={(event) => slides.onMeta({ [key]: event.currentTarget.value })} />
                </label>
              ))}
              <label className="form-field">
                <span>{t("Sprache")}</span>
                <select value={slides.deck.language} onChange={(event) => slides.onMeta({ language: event.currentTarget.value })}>
                  {DOCUMENT_LANGUAGES.map((language) => (
                    <option key={language.id} value={language.id}>{language.name}</option>
                  ))}
                </select>
              </label>
            </div>
            <dl className="info-list">
              <dt>{t("Datei")}</dt>
              <dd>{slides.path ?? t("noch nicht gespeichert")}</dd>
              <dt>{t("Folien")}</dt>
              <dd>{slides.deck.slides.length}</dd>
              <dt>{t("Foliengröße")}</dt>
              <dd>{slides.deck.aspect}</dd>
            </dl>
          </>
        )}
        {view === "addons" && (
          <>
            <h1>{t("Add-ons")}</h1>
            <AddonManager onChanged={props.onAddonsChanged} />
          </>
        )}
        {view === "shortcuts" && (
          <>
            <h1>{t("Tastenkürzel")}</h1>
            <ShortcutsPanel overrides={prefs.shortcuts} onChange={(shortcuts) => setPref({ shortcuts })} />
          </>
        )}
        {view === "options" && (
          <>
            <h1>{t("Optionen")}</h1>
            <div className="form-grid two-columns options-grid">
              <label className="form-field">
                <span>{t("Sprache der Oberfläche")}</span>
                <select value={prefs.language} onChange={(event) => setPref({ language: event.currentTarget.value as UiLanguage })}>
                  {UI_LANGUAGES.map((language) => (
                    <option key={language.code} value={language.code}>{language.name}</option>
                  ))}
                </select>
              </label>
              <label className="form-field">
                <span>{t("Erscheinungsbild")}</span>
                <select value={prefs.theme} onChange={(event) => setPref({ theme: event.currentTarget.value as AppPrefs["theme"] })}>
                  <option value="system">{t("Wie System")}</option>
                  <option value="light">{t("Hell")}</option>
                  <option value="dark">{t("Dunkel")}</option>
                </select>
              </label>
              <label className="form-field">
                <span>{t("Akzentfarbe")}</span>
                <input type="color" value={prefs.accent} onChange={(event) => setPref({ accent: event.currentTarget.value })} />
              </label>
              <span />
              <label className="form-field">
                <span>{t("Name für Änderungen und Kommentare")}</span>
                <input
                  type="text"
                  value={prefs.reviewerName}
                  maxLength={100}
                  placeholder={t("z. B. Anna Beispiel")}
                  onChange={(event) => setPref({ reviewerName: event.currentTarget.value })}
                />
              </label>
              <label className="form-field">
                <span>{t("Kürzel (Buchstaben und Ziffern)")}</span>
                <input
                  type="text"
                  value={prefs.reviewerInitials}
                  maxLength={16}
                  placeholder={t("z. B. AB")}
                  onChange={(event) => setPref({ reviewerInitials: event.currentTarget.value.replace(/[^A-Za-z0-9]/g, "") })}
                />
              </label>
              <label className="checkbox form-checkbox span-2">
                <input type="checkbox" checked={prefs.autosave} onChange={(event) => setPref({ autosave: event.currentTarget.checked })} />
                {t("Wiederherstellungsdaten automatisch sichern")}
              </label>
              <label className="checkbox form-checkbox span-2">
                <input type="checkbox" checked={prefs.autoCompile} onChange={(event) => setPref({ autoCompile: event.currentTarget.checked })} />
                {t("PDF-Vorschau automatisch aktualisieren (bei geöffneter Vorschau)")}
              </label>
              <label className="checkbox form-checkbox span-2">
                <input type="checkbox" checked={prefs.checkUpdates} onChange={(event) => setPref({ checkUpdates: event.currentTarget.checked })} />
                {t("Beim Start nach Updates suchen (GitHub)")}
              </label>
              {installed && (
                <label className="checkbox form-checkbox span-2">
                  <input type="checkbox" checked={installed.autostart} onChange={(event) => void setAutostart(event.currentTarget.checked)} />
                  {props.setup?.platform === "windows" ? t("Mit Windows starten") : t("Beim Anmelden starten")}
                </label>
              )}
              <label className="checkbox form-checkbox span-2">
                <input type="checkbox" checked={prefs.allowOnline} onChange={(event) => setPref({ allowOnline: event.currentTarget.checked })} />
                {t("Fehlende TeX-Pakete online nachladen (sonst nur mitgeliefertes Bundle, vollständig offline)")}
              </label>
              <div className="form-field span-2" id="optionen-schnellzugriff">
                <span>{t("Symbolleiste für den Schnellzugriff")}</span>
                <QuickAccessPanel items={prefs.quickAccess} onChange={(quickAccess) => setPref({ quickAccess })} />
              </div>
              <label className="checkbox form-checkbox span-2">
                <input type="checkbox" checked={prefs.versionsInProject} onChange={(event) => setPref({ versionsInProject: event.currentTarget.checked })} />
                {t("Versionsverlauf in der Projektdatei speichern (reist beim Verschieben mit; Teilen und Exportieren geben ihn nur auf Wunsch weiter)")}
              </label>
              <div className="form-field span-2">
                <span>{t("Versionsverlauf einzelner .tex-Dateien")}</span>
                <span className="path-field">
                  <select value={prefs.versionLocation} onChange={(event) => setPref({ versionLocation: event.currentTarget.value as AppPrefs["versionLocation"] })}>
                    <option value="app">{t("Auf diesem Computer (App-Datenordner)")}</option>
                    <option value="beside">{t("Neben dem Dokument (Ordner .visutex-versionen)")}</option>
                    <option value="custom">{t("Eigener Ordner")}</option>
                  </select>
                  {prefs.versionLocation === "custom" && <code>{prefs.versionDir || t("noch kein Ordner gewählt")}</code>}
                  {prefs.versionLocation === "custom" && (
                    <button type="button" className="small" onClick={props.onChooseVersionDir}>{t("Ändern …")}</button>
                  )}
                </span>
              </div>
              <div className="form-field span-2">
                <span>{t("Automatische Sicherung in eigenen Ordner (gespeicherte Dokumente mit ungespeicherten Änderungen)")}</span>
                <span className="path-field">
                  <code>{prefs.backupDir || t("aus (kein Sicherungsordner gewählt)")}</code>
                  <button type="button" className="small" onClick={props.onChooseBackupDir}>{t("Ändern …")}</button>
                  {prefs.backupDir && (
                    <button type="button" className="small" onClick={() => setPref({ backupDir: "" })}>{t("Ausschalten")}</button>
                  )}
                  {prefs.backupDir && (
                    <select value={prefs.backupMinutes} onChange={(event) => setPref({ backupMinutes: Number(event.currentTarget.value) })}>
                      {[1, 2, 5, 10, 15, 30].map((minutes) => (
                        <option key={minutes} value={minutes}>{t("alle {n} Minuten").replace("{n}", String(minutes))}</option>
                      ))}
                    </select>
                  )}
                </span>
              </div>
              <div className="form-field span-2">
                <span>{t("Speicherort für nachgeladene TeX-Pakete")}</span>
                <span className="path-field">
                  <code>{prefs.packageCacheDir || t("Standard (App-Datenordner)")}</code>
                  <button type="button" className="small" onClick={props.onChoosePackageDir}>{t("Ändern …")}</button>
                  {prefs.packageCacheDir && (
                    <button type="button" className="small" onClick={() => setPref({ packageCacheDir: "" })}>{t("Standard")}</button>
                  )}
                </span>
              </div>
              <div className="form-field span-2">
                <span>{t("TeX-Paketbundle")}</span>
                <span className="path-field">
                  <code>{prefs.bundlePath || t("Mitgeliefert")}</code>
                  <button type="button" className="small" onClick={props.onChooseBundle}>{t("Andere Datei …")}</button>
                  {prefs.bundlePath && (
                    <button type="button" className="small" onClick={() => setPref({ bundlePath: "" })}>{t("Standard")}</button>
                  )}
                </span>
              </div>
            </div>
          </>
        )}
        {view === "info" && (
          <>
            <h1>VisuTeX</h1>
            <p>{t("WYSIWYG-LaTeX-Editor mit eingebauter TeX-Engine (Tectonic).")}</p>
            <dl className="info-list">
              <dt>{t("Version")}</dt>
              <dd>
                {props.appInfo?.version ?? "–"}
                {props.appInfo?.updateTestfeed && <strong> · {t("Testversion (lokaler Update-Feed)")}</strong>}
              </dd>
              {props.setup && (
                <>
                  <dt>{t("Installation")}</dt>
                  <dd>
                    {installed?.installDir
                      ? `${t("Installiert in")} ${installed.installDir}`
                      : props.setup.packaged
                        ? t("Über das Installationsprogramm installiert")
                        : t("Ohne Installation (portabel)")}
                  </dd>
                </>
              )}
              <dt>{t("TeX-Bundle")}</dt>
              <dd>
                {props.appInfo?.bundle.kind === "online"
                  ? t("Kein mitgeliefertes Bundle gefunden – Pakete werden aus dem Tectonic-Cache bzw. online geladen.")
                  : `${t("Mitgeliefert")} (${props.appInfo?.bundle.fileCount ?? "?"} ${t("Dateien")})${props.appInfo?.bundle.kind === "embedded+online" ? ` + ${t("online")}` : ""}`}
              </dd>
              <dt>{t("Installierte Schriften")}</dt>
              <dd>{props.appInfo?.availableFonts.join(", ") ?? "–"}</dd>
            </dl>
            <div className="button-row left">
              <button type="button" className="primary" onClick={props.onSystemCheck}>{t("Systemprüfung …")}</button>
              {props.setup && (
                <button type="button" onClick={() => void checkUpdates()} disabled={updateBusy}>
                  {updateBusy ? t("Suche läuft …") : t("Nach Updates suchen")}
                </button>
              )}
              {props.setup && !installed && !props.setup.packaged && (
                <button type="button" onClick={() => props.onShowSetup("setup")}>{t("Installieren …")}</button>
              )}
              {installed && props.setup?.runningInstalled && (
                <button type="button" onClick={() => props.onShowSetup("uninstall")}>{t("Deinstallieren …")}</button>
              )}
            </div>
            {updateMessage && <p className="muted">{updateMessage}</p>}
          </>
        )}
      </main>
    </div>
  );
}

function RecentList({ recent, onOpen }: { recent: RecentFile[]; onOpen: (path: string) => void }) {
  const t = useT();
  if (recent.length === 0) return <p className="muted">{t("Noch keine Dateien geöffnet.")}</p>;
  return (
    <ul className="recent-list">
      {recent.map((file) => (
        <li key={file.path}>
          <button type="button" onClick={() => onOpen(file.path)}>
            <FileText size={18} />
            <span>
              <strong>{file.name}</strong>
              <small>{file.path}</small>
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
}
