// Fenster-Abgleich (F41): Fenstertitel, Zustand dieses Fensters an Rust melden, Einstellungen/zuletzt geöffnete
// Dateien aus anderen Fenstern übernehmen, Fensterliste/neues Fenster/Fensterwechsel. Aus App.tsx ausgelagert.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, isTauri } from "../api";
import type { WindowDoc } from "../api";
import type { AppPrefs, RecentFile } from "../components/Backstage";
import type { WindowEntry } from "../components/Ribbon";
import type { SlidesSession } from "../slides/model";
import { loadPrefs, loadRecent } from "./appPrefs";
import { fileName } from "./documentState";
import type { DocState } from "./documentState";
import { SESSION_ID, WINDOW_LABEL } from "./windowContext";

export type WindowSyncContext = {
  docState: DocState | null;
  dirty: boolean;
  slidesOpen: boolean;
  slidesSession: SlidesSession | null;
  setPrefs: Dispatch<SetStateAction<AppPrefs>>;
  setRecent: Dispatch<SetStateAction<RecentFile[]>>;
  notify: (message: string, kind?: "info" | "error") => void;
};

export function useWindowSync({ docState, dirty, slidesOpen, slidesSession, setPrefs, setRecent, notify }: WindowSyncContext) {
  // Fenstertitel
  useEffect(() => {
    if (!isTauri) return;
    const name = docState?.name ?? "VisuTeX";
    void getCurrentWindow().setTitle(`${dirty ? "● " : ""}${name} – VisuTeX`).catch(() => undefined);
  }, [docState?.name, dirty]);

  // Zustand dieses Fensters an Rust melden (Verteilen beim Öffnen, Fensterliste, lebende Sitzungen)
  const slidesPath = slidesSession?.path ?? null;
  const slidesDirty = Boolean(slidesSession?.dirty);
  // Nach dem Abarbeiten bereitliegender Dateien (auch wenn das Öffnen scheiterte) einmal „abgeschlossen“
  // melden – das hebt die vorläufige Belegung in Rust auf.
  const [reportTick, setReportTick] = useState(0);
  const settledPending = useRef(false);
  useEffect(() => {
    if (!isTauri) return;
    const settled = settledPending.current;
    settledPending.current = false;
    const path = docState && !docState.temporary ? docState.path : null;
    const report: WindowDoc = {
      label: WINDOW_LABEL,
      path,
      slidesPath,
      name: slidesOpen && slidesPath ? fileName(slidesPath) : (docState?.name ?? ""),
      // leer: unbenannt, unverändert, kein Folien-Editor offen (und keine ungespeicherte Präsentation)
      empty: Boolean(docState) && !path && !dirty && !slidesOpen && !slidesDirty,
      dirty: dirty || slidesDirty,
      session: SESSION_ID,
      lastFocus: 0,
      settled,
    };
    void api.windowReport(report).catch(() => undefined);
  }, [docState, dirty, slidesOpen, slidesPath, slidesDirty, reportTick]);

  // Einstellungen und zuletzt geöffnete Dateien aus anderen Fenstern übernehmen
  // (nur bei inhaltlicher Änderung – sonst schrieben sich zwei Fenster endlos gegenseitig)
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.storageArea !== localStorage) return;
      if (event.key === "visutex-prefs" && event.newValue) {
        const next = loadPrefs();
        setPrefs((current) => (JSON.stringify(current) === JSON.stringify(next) ? current : next));
      } else if (event.key === "visutex-recent") {
        const next = loadRecent();
        setRecent((current) => (JSON.stringify(current) === JSON.stringify(next) ? current : next));
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, []);

  // ---------------------------------------------------------------- Fenster (F41)

  const listWindows = useCallback(async (): Promise<WindowEntry[]> => {
    if (!isTauri) return [];
    const list = await api.windowsList();
    return list.map((entry) => ({ ...entry, current: entry.label === WINDOW_LABEL }));
  }, []);
  const openNewWindow = useCallback(async () => {
    if (!isTauri) return;
    await api.windowNew().catch((error) => notify(errorText(error), "error"));
  }, [notify]);
  /** Strg+Tab / Strg+Umschalt+Tab: reihum zum nächsten bzw. vorherigen Fenster. */
  const cycleWindow = useCallback(async (step: 1 | -1) => {
    if (!isTauri) return;
    const list = await api.windowsList().catch(() => [] as WindowDoc[]);
    if (list.length < 2) return;
    const index = Math.max(0, list.findIndex((entry) => entry.label === WINDOW_LABEL));
    const next = list[(index + step + list.length) % list.length];
    await api.windowFocus(next.label).catch((error) => notify(errorText(error), "error"));
  }, [notify]);

  return { setReportTick, settledPending, listWindows, openNewWindow, cycleWindow };
}
