// Systemteil des Arbeitsbereichs: Add-ons laden, TeX-Optionen an Rust, Systemprüfung, Einrichtung/Deinstallation,
// Update-Suche und die Ordner-/Bundle-Wahl. Aus App.tsx ausgelagert (zusammenhängender Block, gleiche Effekt-Reihenfolge).
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText, isTauri } from "../api";
import type { AppInfo, InstalledAddon, SetupStatus, SystemCheck, UpdateInfo } from "../api";
import type { AppPrefs } from "../components/Backstage";
import { IS_MAIN_WINDOW } from "./windowContext";

export type SystemSetupContext = {
  prefs: AppPrefs;
  setPrefs: Dispatch<SetStateAction<AppPrefs>>;
  stateRef: { current: { prefs: AppPrefs } };
  notify: (message: string, kind?: "info" | "error") => void;
  t: (text: string) => string;
};

export function useSystemSetup({ prefs, setPrefs, stateRef, notify, t }: SystemSetupContext) {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  // Einrichtung (erster Start der heruntergeladenen EXE), Deinstallation und Updates
  const [setupStatus, setSetupStatus] = useState<SetupStatus | null>(null);
  const [setupView, setSetupView] = useState<"setup" | "uninstall" | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [addons, setAddons] = useState<InstalledAddon[]>([]);
  const [systemCheck, setSystemCheck] = useState<SystemCheck | null>(null);
  const [systemCheckOpen, setSystemCheckOpen] = useState(false);
  const [systemCheckBusy, setSystemCheckBusy] = useState(false);
  const systemCheckOpenRef = useRef(false);
  systemCheckOpenRef.current = systemCheckOpen;

  const reloadAddons = useCallback(() => {
    void api.addonsList().then(setAddons).catch(() => setAddons([]));
  }, []);
  // Add-ons übernehmen, die inzwischen eine andere VisuTeX-Instanz installiert hat (Doppelklick)
  useEffect(() => {
    if (!isTauri) return;
    window.addEventListener("focus", reloadAddons);
    return () => window.removeEventListener("focus", reloadAddons);
  }, [reloadAddons]);
  // TeX-Optionen (Online-Nachladen, Speicherort, eigenes Bundle) an Rust übergeben.
  const texOptions = useCallback(
    (next: AppPrefs) => ({ allowOnline: next.allowOnline, packageCacheDir: next.packageCacheDir || null, bundlePath: next.bundlePath || null }),
    [],
  );
  const runSystemCheck = useCallback(async (openIfProblems: boolean) => {
    setSystemCheckBusy(true);
    try {
      const result = await api.systemCheck();
      setSystemCheck(result);
      if (openIfProblems && result.items.some((item) => item.status === "error")) setSystemCheckOpen(true);
    } catch (error) {
      notify(errorText(error), "error");
    } finally {
      setSystemCheckBusy(false);
    }
  }, [notify]);
  const startupCheckDone = useRef(false);
  useEffect(() => {
    void api
      .setTexOptions(texOptions(prefs))
      .then(() => api.appInfo(prefs.allowOnline))
      .then(setAppInfo)
      .catch(() => setAppInfo(null))
      .then(() => {
        if (!startupCheckDone.current) {
          startupCheckDone.current = true;
          // Probleme nur im ersten Fenster melden (weitere Fenster prüfen still)
          void runSystemCheck(IS_MAIN_WINDOW);
        } else if (systemCheckOpenRef.current) {
          void runSystemCheck(false);
        }
      });
    reloadAddons();
  }, [prefs, texOptions, reloadAddons, runSystemCheck]);

  const refreshSetup = useCallback(async () => {
    const status = await api.setupStatus();
    setSetupStatus(status);
    return status;
  }, []);
  // Beim Start: Einrichtung bzw. Deinstallation anzeigen, sonst (falls gewünscht) nach Updates suchen
  const startupUpdateDone = useRef(false);
  useEffect(() => {
    if (!isTauri) return;
    void refreshSetup()
      .then((status) => {
        // Einrichtung, Deinstallation und Update-Suche nur im ersten Fenster
        if (!IS_MAIN_WINDOW) return;
        if (status.uninstallRequested) setSetupView("uninstall");
        else if (status.showSetup) setSetupView("setup");
        else if (!import.meta.env.DEV && !startupUpdateDone.current && stateRef.current.prefs.checkUpdates) {
          startupUpdateDone.current = true;
          void api
            .updateCheck()
            .then((info) => {
              if (info.newer && info.latest !== stateRef.current.prefs.skipUpdate) setUpdateInfo(info);
            })
            .catch(() => undefined); // offline – beim nächsten Start erneut
        }
      })
      .catch(() => undefined);
  }, [refreshSetup]);

  /** Manuelle Update-Suche (Datei → Info); liefert eine Meldung, wenn kein Dialog folgt. */
  const checkForUpdates = useCallback(async (): Promise<string> => {
    try {
      const info = await api.updateCheck();
      if (info.newer) {
        setUpdateInfo(info);
        return "";
      }
      return `${t("VisuTeX ist aktuell")} (${info.current}).`;
    } catch (error) {
      return `${t("Update-Suche fehlgeschlagen")}: ${errorText(error)}`;
    }
  }, [t]);

  /** Fragt nach einem Ordner für nachgeladene TeX-Pakete; aktiviert das Nachladen. */
  const choosePackageDir = useCallback(async (): Promise<boolean> => {
    const dir = await open({ directory: true, title: t("Speicherort für nachgeladene TeX-Pakete wählen") });
    if (!dir || Array.isArray(dir)) return false;
    const next = { ...stateRef.current.prefs, packageCacheDir: dir, allowOnline: true };
    await api.setTexOptions(texOptions(next)).catch(() => undefined);
    setPrefs(next);
    return true;
  }, [t, texOptions]);

  /** Eigenen Ordner für den Verlauf von .tex-Dateien wählen. */
  const chooseVersionDir = useCallback(async () => {
    const dir = await open({ directory: true, title: t("Ordner für den Versionsverlauf wählen") });
    if (!dir || Array.isArray(dir)) return;
    setPrefs({ ...stateRef.current.prefs, versionDir: dir, versionLocation: "custom" });
  }, [t]);

  /** Sicherungsordner für die automatische Sicherung wählen (F45). */
  const chooseBackupDir = useCallback(async () => {
    const dir = await open({ directory: true, title: t("Sicherungsordner wählen") });
    if (!dir || Array.isArray(dir)) return;
    setPrefs({ ...stateRef.current.prefs, backupDir: dir });
  }, [t]);

  const chooseBundle = useCallback(async () => {
    const file = await open({ title: t("TeX-Bundle wählen"), filters: [{ name: t("TeX-Bundle (ZIP)"), extensions: ["zip"] }] });
    if (!file || Array.isArray(file)) return;
    const next = { ...stateRef.current.prefs, bundlePath: file };
    await api.setTexOptions(texOptions(next)).catch(() => undefined);
    setPrefs(next);
  }, [t, texOptions]);

  const enableOnline = useCallback(async () => {
    const next = { ...stateRef.current.prefs, allowOnline: true };
    await api.setTexOptions(texOptions(next)).catch(() => undefined);
    setPrefs(next);
  }, [texOptions]);

  return {
    appInfo,
    setupStatus,
    setupView,
    setSetupView,
    updateInfo,
    setUpdateInfo,
    addons,
    reloadAddons,
    systemCheck,
    systemCheckOpen,
    setSystemCheckOpen,
    systemCheckBusy,
    runSystemCheck,
    refreshSetup,
    checkForUpdates,
    choosePackageDir,
    chooseVersionDir,
    chooseBackupDir,
    chooseBundle,
    enableOnline,
  };
}
