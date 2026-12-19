// Einstellungen der App (lokal, `localStorage`) und zuletzt geöffnete Dateien.
import type { AppPrefs, RecentFile } from "../components/Backstage";
import { systemLanguage } from "../i18n";
import { DEFAULT_QUICK_ACCESS, normalizeQuickAccess } from "../shortcuts/quickAccess";

export const defaultPrefs: AppPrefs = {
  language: systemLanguage(),
  theme: "system",
  accent: "#2563eb",
  autosave: true,
  allowOnline: false,
  autoCompile: false,
  autoUpdateData: false,
  spellcheck: true,
  packageCacheDir: "",
  bundlePath: "",
  shortcuts: {},
  checkUpdates: true,
  skipUpdate: "",
  quickAccess: [...DEFAULT_QUICK_ACCESS],
  versionsInProject: true,
  versionLocation: "app",
  versionDir: "",
  backupDir: "",
  backupMinutes: 5,
  reviewerName: "",
  reviewerInitials: "",
};

export function loadPrefs(): AppPrefs {
  try {
    const stored = JSON.parse(localStorage.getItem("visutex-prefs") ?? "{}") as Partial<AppPrefs>;
    const legacyLanguage = localStorage.getItem("visutex-language");
    return {
      ...defaultPrefs,
      ...(legacyLanguage === "en" ? { language: "en" } : {}),
      ...(localStorage.getItem("visutex-accent-color") ? { accent: localStorage.getItem("visutex-accent-color") as string } : {}),
      ...stored,
      quickAccess: normalizeQuickAccess(stored.quickAccess ?? DEFAULT_QUICK_ACCESS),
    };
  } catch {
    return defaultPrefs;
  }
}

export function loadRecent(): RecentFile[] {
  try {
    const list = JSON.parse(localStorage.getItem("visutex-recent") ?? "[]") as RecentFile[];
    return Array.isArray(list) ? list.slice(0, 12) : [];
  } catch {
    return [];
  }
}
