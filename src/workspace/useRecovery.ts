// Wiederherstellung, externe Änderungen, Schließen (F41/F45): Sicherung je Fenster, Sofort-Sicherung vor erzwungenem
// Beenden, automatische Sicherung in einen Ordner, verwaiste Sicherungen anbieten, Lebenszeichen, externe Änderung,
// Rückfrage beim Schließen, Erststart. Aus App.tsx ausgelagert (zusammenhängender Block, gleiche Effekt-Reihenfolge).
import { useCallback, useEffect, useRef } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, isTauri } from "../api";
import type { EmbeddedAsset, NewDocumentRequest, OpenedProject, SetupStatus, VersionStore, WindowDoc } from "../api";
import type { BackstageView } from "../components/Backstage";
import type { DialogApi } from "../components/Dialogs";
import type { DocumentSettings } from "../latex/settings";
import { normalizeDeck } from "../slides/model";
import type { SlideFileActions, SlidesSession } from "../slides/model";
import {
  HEARTBEAT_INTERVAL_MS,
  HEARTBEAT_MAX_AGE_MS,
  SLIDES_RECOVERY_PREFIX,
  adoptRecovery,
  listRecoveries,
  pruneHeartbeats,
  removeHeartbeat,
  waitingRecoveries,
  writeHeartbeat,
} from "../windowSession";
import { fileName, loadRecovery, documentJson } from "./documentState";
import { partialBody } from "./partialFile";
import type { DocState, OfferedRecovery, Recovery, StateSnapshot } from "./documentState";
import { IS_MAIN_WINDOW, RECOVERY_KEY, SESSION_ID, SLIDES_RECOVERY_KEY, WINDOW_LABEL } from "./windowContext";

export type RecoveryContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  stateRef: { current: StateSnapshot };
  docCode: { current: string | null };
  prefs: StateSnapshot["prefs"];
  dirty: boolean;
  docState: DocState | null;
  code: string;
  settings: DocumentSettings;
  customPreamble: string | null;
  recovery: OfferedRecovery | null;
  setRecovery: Dispatch<SetStateAction<OfferedRecovery | null>>;
  setDirty: Dispatch<SetStateAction<boolean>>;
  setDocState: Dispatch<SetStateAction<DocState | null>>;
  setBackstage: Dispatch<SetStateAction<BackstageView | null>>;
  currentLatex: (quiet?: boolean) => Promise<{ latex: string; assets: EmbeddedAsset[]; generatedPreamble: string }>;
  applyOpened: (opened: OpenedProject, name?: string) => void;
  confirmDiscard: () => Promise<boolean>;
  routeHere: (paths: string[], request?: NewDocumentRequest | null) => Promise<boolean>;
  restoreFromKeyRef: { current: (key: string) => Promise<void> };
  slidesRef: { current: SlidesSession | null };
  slidesKeyWritten: { current: boolean };
  slideActions: { current: SlideFileActions | null };
  setSlidesSession: Dispatch<SetStateAction<SlidesSession | null>>;
  setSlidesOpen: Dispatch<SetStateAction<boolean>>;
  setupStatus: SetupStatus | null;
  setupView: "setup" | "uninstall" | null;
  codeBase: { current: { generatedPreamble: string } | null };
};

export function useRecovery(context: RecoveryContext) {
  const {
    editor,
    dialogs,
    t,
    notify,
    stateRef,
    docCode,
    prefs,
    dirty,
    docState,
    code,
    settings,
    customPreamble,
    recovery,
    setRecovery,
    setDirty,
    setDocState,
    setBackstage,
    currentLatex,
    applyOpened,
    confirmDiscard,
    routeHere,
    restoreFromKeyRef,
    slidesRef,
    slidesKeyWritten,
    slideActions,
    setSlidesSession,
    setSlidesOpen,
    setupStatus,
    setupView,
    codeBase,
  } = context;
  const recoveryWritten = useRef(0);
  /** Sicherung dieses Fensters sofort schreiben (nur bei ungespeicherten Änderungen). */
  const writeRecoveryNow = useCallback(() => {
    const current = stateRef.current;
    const doc = current.docState;
    if (!editor || !doc || !current.dirty) return;
    recoveryWritten.current = Date.now();
    const value: Recovery = {
      name: doc.name,
      savedAt: Date.now(),
      root: doc.root,
      path: doc.path,
      kind: doc.kind,
      temporary: doc.temporary,
      partial: doc.partial === true,
      project: {
        format: "visutex-project",
        version: 2,
        settings: current.settings,
        document: documentJson(editor),
        customPreamble: current.customPreamble,
        lastMode: current.mode,
        // Teildatei: nur den Inhalt sichern – die erzeugte Präambel kann sich mit einem Update ändern
        code:
          current.mode !== "code"
            ? docCode.current
            : ((doc.partial ? partialBody(current.code, codeBase.current?.generatedPreamble ?? "") : null) ?? current.code),
      },
    };
    try {
      localStorage.setItem(RECOVERY_KEY, JSON.stringify(value));
    } catch {
      // Speicher voll – Wiederherstellung ist optional.
    }
  }, [editor]);
  const writeRecoveryRef = useRef(writeRecoveryNow);
  writeRecoveryRef.current = writeRecoveryNow;

  // Vor einem erzwungenen Beenden (Update, Einrichtung, Deinstallation – ausgelöst in einem anderen
  // Fenster): Sicherungen sofort schreiben und bestätigen (auch ohne automatische Sicherung).
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void api
      .onFlushRequest(() => {
        writeRecoveryRef.current();
        const slides = slidesRef.current;
        try {
          if (slides?.dirty) {
            localStorage.setItem(SLIDES_RECOVERY_KEY, JSON.stringify(slides));
            slidesKeyWritten.current = true;
          }
        } catch {
          // zu groß – Wiederherstellung entfällt
        }
        writeHeartbeat(localStorage, SESSION_ID);
        void api.reportFlushed(WINDOW_LABEL);
      })
      .then((handler) => {
        if (cancelled) handler();
        else unlisten = handler;
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    if (!prefs.autosave || !dirty || !editor || !docState) return;
    const write = () => writeRecoveryNow();
    // 3 s nach der letzten Änderung sichern, bei ununterbrochenem Tippen spätestens alle 20 s
    let timer: number | undefined;
    const schedule = () => {
      window.clearTimeout(timer);
      const overdue = Date.now() - recoveryWritten.current > 20000;
      timer = window.setTimeout(write, overdue ? 0 : 3000);
    };
    schedule();
    // Änderungen im visuellen Editor ändern keine der Abhängigkeiten unten – direkt auf den Editor hören
    editor.on("update", schedule);
    return () => {
      window.clearTimeout(timer);
      editor.off("update", schedule);
    };
  }, [dirty, editor, docState, prefs.autosave, code, settings, customPreamble, writeRecoveryNow]);

  /**
   * F45: Alle N Minuten eine Kopie des gespeicherten Dokuments mit ungespeicherten Änderungen in den
   * Sicherungsordner legen (nutzt `history_snapshot` mit eigenem Ordner; Aufbewahrung wie beim
   * Versionsverlauf). Ergänzt die Wiederherstellungsdaten, ersetzt sie nicht. Unbenannte Dokumente
   * sichert weiterhin nur die Wiederherstellung.
   */
  useEffect(() => {
    const { backupDir, backupMinutes } = prefs;
    if (!backupDir || !editor) return;
    let reported = false; // unerreichbarer Sicherungsordner: Fehler nur einmal melden, bis es wieder klappt
    const run = async () => {
      const current = stateRef.current;
      const doc = current.docState;
      if (!current.dirty || !doc || doc.temporary || !doc.path) return;
      const store: VersionStore = { kind: "file", path: doc.path, location: "custom", dir: backupDir };
      try {
        const { latex } = await currentLatex(true);
        await api.historySnapshot(store, latex, null, doc.root || null);
        reported = false;
      } catch (error) {
        if (!reported) notify(`${t("Automatische Sicherung fehlgeschlagen:")} ${errorText(error)}`, "error");
        reported = true;
      }
    };
    const timer = window.setInterval(() => void run(), Math.max(1, backupMinutes) * 60000);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [prefs.backupDir, prefs.backupMinutes, editor, currentLatex, notify, t]);

  /**
   * Vor Update/Einrichtung/Deinstallation (beendet alle Fenster): geänderte Fenster nennen und
   * bestätigen lassen, dann alle Fenster ihre Sicherung schreiben lassen (Frist 3 s).
   */
  const prepareQuit = useCallback(async (): Promise<boolean> => {
    if (!isTauri) return true;
    const windows = await api.windowsList().catch(() => [] as WindowDoc[]);
    const changed = windows.filter((entry) => entry.dirty);
    if (changed.length) {
      const names = changed.map((entry) => `„${entry.name || t("Unbenannt")}“`).join(", ");
      const answer = await dialogs.confirm({
        title: t("Ungespeicherte Änderungen"),
        message: `${t("VisuTeX wird dafür beendet. Ungespeicherte Änderungen in:")} ${names}. ${t("Sie werden gesichert und beim nächsten Start zur Wiederherstellung angeboten.")}`,
        confirmLabel: t("Fortfahren"),
        cancelLabel: t("Abbrechen"),
      });
      if (answer !== true) return false;
    }
    await api.flushAllWindows(windows.map((entry) => entry.label), 3000);
    return true;
  }, [dialogs, t]);

  /** Schon angebotene bzw. an ein anderes Fenster übergebene Sicherungen (nicht erneut anbieten). */
  const handledRecoveries = useRef(new Set<string>());
  /**
   * Nächste verwaiste Sicherung anbieten (F41: nur im ersten Fenster; Sitzungen offener Fenster
   * bleiben unberührt). `keepCurrent`: eine schon angebotene (eigene) Sicherung nicht ersetzen.
   */
  const offerNextRecovery = useCallback(async (keepCurrent = false) => {
    if (!IS_MAIN_WINDOW || !isTauri) {
      if (!keepCurrent) setRecovery(null);
      return;
    }
    const windows = await api.windowsList().catch(() => [] as WindowDoc[]);
    const alive = windows.map((window) => window.session).filter(Boolean);
    const keys = listRecoveries(localStorage, alive, SESSION_ID);
    const next = keys.filter((key) => !handledRecoveries.current.has(key)).map((key) => loadRecovery(key)).find(Boolean) ?? null;
    setRecovery((current) => (keepCurrent && current ? current : next));
    // Sitzungen mit frischem Lebenszeichen (anderer Prozess oder gerade abgestürzt): später erneut prüfen
    window.clearTimeout(recoveryRecheck.current);
    if (waitingRecoveries(localStorage, alive, SESSION_ID).length) {
      recoveryRecheck.current = window.setTimeout(() => void offerNextRecoveryRef.current(true), HEARTBEAT_MAX_AGE_MS + 5000);
    }
  }, []);
  const recoveryRecheck = useRef<number | undefined>(undefined);
  const offerNextRecoveryRef = useRef(offerNextRecovery);
  offerNextRecoveryRef.current = offerNextRecovery;

  const applyRecovery = useCallback(
    async (value: Recovery) => {
      if (isTauri) await api.allowProjectDir(value.root).catch(() => undefined);
      applyOpened(
        { project: value.project, root: value.root, path: value.path, kind: value.kind, warnings: [], missingFiles: [], stamp: null, temporary: value.temporary, includedFiles: [], partial: value.partial === true },
        value.name,
      );
      setDirty(true);
    },
    [applyOpened],
  );

  /** Folien-Sicherung `key` hier übernehmen (nur wenn lesbar; sonst bleibt sie liegen). */
  const restoreSlidesFromKey = useCallback((key: string): boolean => {
    try {
      const stored = JSON.parse(localStorage.getItem(key) ?? "null") as SlidesSession | null;
      if (!stored?.deck) return false;
      const session: SlidesSession = { ...stored, deck: normalizeDeck(stored.deck), dirty: true };
      adoptRecovery(localStorage, key, SLIDES_RECOVERY_KEY);
      slidesKeyWritten.current = true;
      if (slideActions.current) slideActions.current.replace(session);
      else setSlidesSession(session);
      setSlidesOpen(true);
      setBackstage(null);
      return true;
    } catch {
      return false;
    }
  }, []);

  /** Sicherung eines anderen (geschlossenen) Fensters hier übernehmen – neues Fenster aus „Wiederherstellen“. */
  const restoreFromKey = useCallback(
    async (key: string) => {
      if (key === SLIDES_RECOVERY_PREFIX || key.startsWith(`${SLIDES_RECOVERY_PREFIX}:`)) {
        restoreSlidesFromKey(key);
        return;
      }
      const value = loadRecovery(key);
      if (!value || !editor) return;
      adoptRecovery(localStorage, key, RECOVERY_KEY);
      await applyRecovery(value);
    },
    [applyRecovery, editor, restoreSlidesFromKey],
  );
  restoreFromKeyRef.current = restoreFromKey;

  const restoreRecovery = useCallback(async () => {
    const value = recovery;
    if (!value || !editor) return;
    handledRecoveries.current.add(value.key);
    if (value.key !== RECOVERY_KEY) {
      // verwaiste Sicherung: im leeren Fenster hier, sonst in einem neuen Fenster
      if (!(await routeHere([], { template: null, addon: null, recovery: value.key }))) {
        setBackstage(null);
        await offerNextRecovery();
        return;
      }
      adoptRecovery(localStorage, value.key, RECOVERY_KEY);
    }
    await applyRecovery(value);
    await offerNextRecovery();
  }, [applyRecovery, editor, offerNextRecovery, recovery, routeHere]);

  /** Verworfene Sicherung löschen (nur diese) und die nächste verwaiste anbieten. */
  const discardRecovery = useCallback(() => {
    if (!recovery) return;
    handledRecoveries.current.add(recovery.key);
    localStorage.removeItem(recovery.key);
    void offerNextRecovery();
  }, [offerNextRecovery, recovery]);

  // Start des ersten Fensters: verwaiste Sicherungen geschlossener Fenster (Absturz) anbieten – nie
  // automatisch übernehmen, nicht während Einrichtung/Deinstallation. Präsentationen einzeln per Rückfrage.
  const orphansChecked = useRef(false);
  useEffect(() => {
    if (!IS_MAIN_WINDOW || !isTauri || orphansChecked.current) return;
    if (!setupStatus || setupView || setupStatus.showSetup || setupStatus.uninstallRequested) return;
    orphansChecked.current = true;
    pruneHeartbeats(localStorage);
    void (async () => {
      await offerNextRecovery(true);
      const windows = await api.windowsList().catch(() => [] as WindowDoc[]);
      const alive = windows.map((window) => window.session).filter(Boolean);
      for (const key of listRecoveries(localStorage, alive, SESSION_ID, SLIDES_RECOVERY_PREFIX)) {
        let name = t("Präsentation");
        try {
          const stored = JSON.parse(localStorage.getItem(key) ?? "null") as SlidesSession | null;
          if (!stored?.deck) continue; // unlesbar: liegen lassen
          if (stored.path) name = fileName(stored.path);
        } catch {
          continue;
        }
        const answer = await dialogs.confirm({
          title: t("Präsentation wiederherstellen"),
          message: `${t("Nicht gespeicherte Änderungen gefunden")}: ${name}`,
          confirmLabel: t("Wiederherstellen"),
          thirdLabel: t("Verwerfen"),
          cancelLabel: t("Später"),
        });
        if (answer === "third") {
          localStorage.removeItem(key);
        } else if (answer === true) {
          // keine Präsentation hier: hier übernehmen, sonst in einem neuen Fenster
          if (!slidesRef.current) restoreSlidesFromKey(key);
          else await api.openDocuments([], { template: null, addon: null, recovery: key }).catch((error) => notify(errorText(error), "error"));
        }
      }
    })();
  }, [dialogs, notify, offerNextRecovery, restoreSlidesFromKey, setupStatus, setupView, t]);

  // Lebenszeichen dieser Sitzung (andere Prozesse erkennen daran, dass ihre Sicherungen nicht verwaist sind)
  useEffect(() => {
    if (!isTauri) return;
    writeHeartbeat(localStorage, SESSION_ID);
    const timer = window.setInterval(() => writeHeartbeat(localStorage, SESSION_ID), HEARTBEAT_INTERVAL_MS);
    const gone = () => removeHeartbeat(localStorage, SESSION_ID);
    window.addEventListener("pagehide", gone);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("pagehide", gone);
    };
  }, []);

  useEffect(() => {
    if (!isTauri) return;
    const onFocus = async () => {
      const current = stateRef.current.docState;
      if (!current?.path || current.temporary || !current.stamp) return;
      const stamp = await api.fileStamp(current.path).catch(() => null);
      if (!stamp || (stamp.modifiedMs === current.stamp.modifiedMs && stamp.size === current.stamp.size)) return;
      setDocState({ ...current, stamp });
      const answer = await dialogs.confirm({
        title: t("Datei wurde extern geändert"),
        message: `${fileName(current.path)} ${t("wurde außerhalb von VisuTeX geändert. Externe Version laden?")}${stateRef.current.dirty ? ` ${t("Ungespeicherte Änderungen gehen verloren.")}` : ""}`,
        confirmLabel: t("Externe Version laden"),
        cancelLabel: t("Behalten"),
      });
      if (answer === true) {
        try {
          applyOpened(await api.loadProject(current.path));
        } catch (error) {
          notify(errorText(error), "error");
        }
      }
    };
    const listener = () => void onFocus();
    window.addEventListener("focus", listener);
    return () => window.removeEventListener("focus", listener);
  }, [applyOpened, dialogs, notify, t]);

  useEffect(() => {
    if (!isTauri) return;
    const windowHandle = getCurrentWindow();
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void windowHandle
      .onCloseRequested(async (event) => {
        if (!stateRef.current.dirty) return;
        event.preventDefault();
        if (await confirmDiscard()) {
          localStorage.removeItem(RECOVERY_KEY);
          await windowHandle.destroy();
        }
      })
      .then((handler) => {
        if (cancelled) handler();
        else unlisten = handler;
      })
      .catch(() => undefined);
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [confirmDiscard]);

  // Erststart: Startseite mit Vorlagen; im Hintergrund ein leeres Dokument bereitstellen.
  const initialized = useRef(false);
  useEffect(() => {
    if (!editor || initialized.current) return;
    initialized.current = true;
    void api
      .newProject(null, null)
      .then((opened) => {
        applyOpened(opened, t("Unbenannt"));
        setBackstage("home");
      })
      .catch((error) => notify(errorText(error), "error"));
  }, [applyOpened, editor, notify, t]);

  return { prepareQuit, restoreRecovery, discardRecovery };
}
