// Fenster-Kontext (F41): Kennung und Sitzung dieses Fensters – beim Laden des Moduls einmal bestimmt.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauri } from "../api";
import { SLIDES_RECOVERY_PREFIX, isMainWindow, recoveryKey, sessionId } from "../windowSession";

/** Kennung dieses Fensters (`main` = erstes Fenster; weitere `dok-<n>`). */
export const WINDOW_LABEL = isTauri ? getCurrentWindow().label : "main";
/** Nur das erste Fenster: Einrichtung, Update-Suche, Systemprüfung, verwaiste Sicherungen. */
export const IS_MAIN_WINDOW = isMainWindow(WINDOW_LABEL);
/** Sitzung dieses Fensters – Wiederherstellung je Fenster (überlebt Neuladen). */
export const SESSION_ID = sessionId(typeof sessionStorage === "undefined" ? null : sessionStorage);
export const RECOVERY_KEY = recoveryKey(SESSION_ID);
export const SLIDES_RECOVERY_KEY = recoveryKey(SESSION_ID, SLIDES_RECOVERY_PREFIX);
