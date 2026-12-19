/**
 * Bindet die Fenster-Seite der Add-on-Host-API (`hostBridge.ts`) an dieses Fenster: hört auf
 * `addon-request`/`addon-cancel`, meldet die Bereitschaft (`addon_host_ready`) und zählt die Revision
 * bei jeder Dokument-, Code- und Ansichtsänderung hoch. Dazu (AD-9/AD-10):
 *
 * - weitere Primitive: `compile`/`compileMessages` (gleicher Weg wie der Kompilieren-Knopf),
 *   `uiNotify`, `uiDialog` (Dialoge der Add-ons, `AddonDialog.tsx`; Abbruch durch Rust schließt sie),
 * - Statuszeilen-Einträge und Fortschritt aller Add-ons (Ereignis `addon-ui`),
 * - Ereignisse an die Add-ons (`addonEvents.ts`: Änderung/Auswahl entprellt, Ansicht, Fokus),
 * - Sprache/Farbschema der App für `app.info`/`initialize`.
 *
 * Klein gehalten – die Logik liegt in `hostBridge.ts`/`addonUi.ts`/`addonEvents.ts` (ohne React
 * testbar) und in Rust (`addon_runtime/host.rs`, `bridge.rs`).
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { MutableRefObject } from "react";
import type { Editor } from "@tiptap/react";
import type { Transaction } from "@tiptap/pm/state";
import { api, errorText, isTauri } from "../api";
import type { AddonUiItem, TexMessage } from "../api";
import type { CodeViewHandle } from "../components/CodeView";
import type { DialogApi } from "../components/Dialogs";
import { RUNTIME_META } from "../editor/nodeViews";
import { flashBlock } from "../editor/syncFlash";
import { stripPreviews } from "../workspace/documentState";
import type { StateSnapshot } from "../workspace/documentState";
import { WINDOW_LABEL } from "../workspace/windowContext";
import { addonEvents } from "./addonEvents";
import { compileMessages, itemsForWindow, notifyText, parseDialog } from "./addonUi";
import type { AddonDialogRequest } from "./addonUi";
import type { AddonDialogResult } from "./AddonDialog";
import { HostError, createHostBridge } from "./hostBridge";
import type { HostBridge } from "./hostBridge";

type Options = {
  editor: Editor | null;
  stateRef: MutableRefObject<StateSnapshot>;
  docCode: MutableRefObject<string | null>;
  codeViewHandle: MutableRefObject<CodeViewHandle | null>;
  slidesOpen: boolean;
  saveRef: MutableRefObject<() => Promise<boolean>>;
  markDirty: () => void;
  notify: (message: string, kind?: "info" | "error") => void;
  dialogs: DialogApi;
  t: (text: string) => string;
  mode: "visual" | "code";
  contentVersion: number;
  /** Text der Code-Ansicht (Änderungen → `documentChanged`) */
  code: string;
  /** Kompilieren wie der Knopf (`useCompile`), läuft gerade eines, Meldungen des letzten Laufs */
  compileRef: MutableRefObject<() => Promise<number | null>>;
  compiling: boolean;
  /** Sperre des laufenden Kompilierens (sofort, ohne Render) */
  compileBusy?: () => boolean;
  lastMessages: MutableRefObject<TexMessage[]>;
  /** App-Sprache und aufgelöstes Farbschema */
  locale: string;
  theme: "light" | "dark";
  /** Projektordner des gespeicherten Dokuments (`null` = ungespeichert) */
  projectRoot: string | null;
};

/** Offener Dialog eines Add-ons */
export type PendingAddonDialog = { requestId: string; request: AddonDialogRequest; resolve: (result: AddonDialogResult | "cancelled") => void };

export type AddonHost = HostBridge & {
  /** Erster offener Dialog (weitere warten, höchstens einer je Add-on – Rust) */
  dialog: PendingAddonDialog | null;
  dialogDone: (requestId: string, result: AddonDialogResult) => void;
  /** Statuszeilen-Einträge und Fortschritt für dieses Fenster */
  statusItems: AddonUiItem[];
  clickStatusItem: (item: AddonUiItem) => void;
};

const FLASH_MS = 1200;

export function useAddonHost(options: Options): AddonHost {
  const live = useRef(options);
  live.current = options;
  const [dialogs, setDialogs] = useState<PendingAddonDialog[]>([]);
  const dialogsRef = useRef(dialogs);
  dialogsRef.current = dialogs;
  const [items, setItems] = useState<AddonUiItem[]>([]);

  const closeDialog = useCallback((requestId: string, result: AddonDialogResult | "cancelled") => {
    const entry = dialogsRef.current.find((dialog) => dialog.requestId === requestId);
    setDialogs((current) => current.filter((dialog) => dialog.requestId !== requestId));
    entry?.resolve(result);
  }, []);

  const bridge = useMemo(
    () =>
      createHostBridge({
        editor: () => live.current.editor,
        code: () => (live.current.stateRef.current.mode === "code" ? live.current.codeViewHandle.current : null),
        state: () => {
          const current = live.current.stateRef.current;
          const doc = current.docState;
          // Ungespeicherte Dokumente liegen in einem temporären Ordner – der wird nicht herausgegeben
          const saved = !!doc?.path && !doc.temporary;
          return {
            mode: current.mode,
            slidesOpen: live.current.slidesOpen,
            path: saved ? (doc?.path ?? null) : null,
            projectRoot: saved ? (doc?.root ?? null) : null,
            includedFiles: saved ? (doc?.includedFiles ?? []) : [],
            saved,
            dirty: current.dirty,
            settings: current.settings,
            customPreamble: current.customPreamble,
            docCode: live.current.docCode.current,
            codeText: current.code,
          };
        },
        stripPreviews,
        respond: (requestId, payload) => api.addonRespond(requestId, payload).catch(() => undefined),
        markDirty: () => live.current.markDirty(),
        save: async () => {
          const ok = await live.current.saveRef.current();
          if (!ok) return null;
          // „Speichern unter“ setzt den neuen Pfad erst mit dem nächsten Rendern
          await new Promise((resolve) => window.setTimeout(resolve, 50));
          const doc = live.current.stateRef.current.docState;
          return { path: doc?.path ?? "", kind: doc?.kind ?? "visutex" };
        },
        confirmReplace: async (addonName, count) => {
          const { dialogs: dialogApi, t } = live.current;
          const answer = await dialogApi.confirm({
            title: t("Ersetzen durch ein Add-on"),
            message: t("{name} möchte {count} Stellen ersetzen.").replace("{name}", addonName).replace("{count}", String(count)),
            confirmLabel: t("Übernehmen"),
            cancelLabel: t("Verwerfen"),
          });
          return answer === true;
        },
        notify: (message) => live.current.notify(message),
        t: (text) => live.current.t(text),
        flash: (positions) => {
          // Als Dekoration (`flashBlock`), sonst entfernt ProseMirror die Klasse beim Neuzeichnen
          const view = live.current.editor?.view;
          const pos = positions[0];
          if (!view || pos === undefined) return;
          const node = view.state.doc.nodeAt(pos);
          if (node) flashBlock(view, pos, pos + node.nodeSize, FLASH_MS);
        },
        onCancel: (requestId) => {
          if (dialogsRef.current.some((dialog) => dialog.requestId === requestId)) closeDialog(requestId, "cancelled");
        },
        extra: (request, isCancelled) => {
          const params = request.params ?? {};
          const { t } = live.current;
          switch (request.method) {
            case "uiNotify": {
              const level = params.level === "error" ? "error" : "info";
              live.current.notify(notifyText(request.addonName, String(params.text ?? "")), level);
              return Promise.resolve({});
            }
            case "uiDialog": {
              const parsed = parseDialog(params);
              if (!parsed) return Promise.reject(new HostError("InvalidParams", "Unbekannte Dialogart."));
              if (isCancelled()) return Promise.reject(new HostError("Cancelled", "Die Anfrage wurde abgebrochen."));
              return new Promise((resolve, reject) => {
                const entry: PendingAddonDialog = {
                  requestId: request.requestId,
                  request: parsed,
                  resolve: (result) => {
                    if (result === "cancelled") reject(new HostError("Cancelled", "Der Dialog wurde geschlossen."));
                    else if (result === null) reject(new HostError("UserDeclined", "Der Nutzer hat abgebrochen."));
                    else resolve(result);
                  },
                };
                setDialogs((current) => [...current, entry]);
              });
            }
            case "compile":
              return (async () => {
                if (live.current.compiling || live.current.compileBusy?.()) throw new HostError("Busy", "Es wird gerade kompiliert.");
                if (live.current.slidesOpen) throw new HostError("Unsupported", "Im Fenster ist der Folien-Editor geöffnet.");
                if (params.wait === false) {
                  void live.current.compileRef.current();
                  return { started: true };
                }
                const started = Date.now();
                const pdfId = await live.current.compileRef.current();
                return { ok: pdfId !== null, durationMs: Date.now() - started, messages: compileMessages(live.current.lastMessages.current, t) };
              })();
            case "compileMessages":
              return Promise.resolve({ messages: compileMessages(live.current.lastMessages.current, t) });
            default:
              return undefined;
          }
        },
      }),
    [closeDialog],
  );

  // Anfragen empfangen; Bereitschaft erst melden, wenn beide Empfänger stehen
  useEffect(() => {
    if (!isTauri) return;
    let disposed = false;
    const stops: Array<() => void> = [];
    void Promise.all([
      api.onAddonRequest((request) => void bridge.handle(request)),
      api.onAddonCancel((requestId) => bridge.cancel(requestId)),
      api.onAddonUi((list) => setItems(list)),
    ]).then((list) => {
      if (disposed) {
        list.forEach((stop) => stop());
        return;
      }
      stops.push(...list);
      void api.addonHostReady(true).catch(() => undefined);
      void api
        .addonUiItems()
        .then(setItems)
        .catch(() => undefined);
    });
    const unload = () => void api.addonHostReady(false).catch(() => undefined);
    window.addEventListener("beforeunload", unload);
    return () => {
      // Kein „nicht bereit“ beim Abbau: Schließen meldet Rust selbst (WindowClosed), Neuladen ersetzt die Anmeldung
      disposed = true;
      window.removeEventListener("beforeunload", unload);
      stops.forEach((stop) => stop());
    };
  }, [bridge]);

  // Ereignisse an die Add-ons (Rust verteilt nur an Abonnenten)
  useEffect(() => {
    if (!isTauri) return;
    addonEvents.connect((event, params) => void api.addonEmitEvent(event, params).catch(() => undefined), () => bridge.revision());
    const focus = () => addonEvents.windowFocused();
    window.addEventListener("focus", focus);
    return () => {
      window.removeEventListener("focus", focus);
      addonEvents.connect(null);
    };
  }, [bridge]);

  // Revision: jede Dokumentänderung ohne Laufzeit-Meta (Vorschaubilder), jeder Ansichtswechsel, jedes Laden
  useEffect(() => {
    const editor = options.editor;
    if (!editor) return;
    const onUpdate = ({ transaction }: { transaction: Transaction }) => {
      if (transaction.getMeta(RUNTIME_META)) return;
      bridge.bump();
      addonEvents.documentChanged("visual");
    };
    const onSelection = () => {
      if (live.current.stateRef.current.mode === "visual") addonEvents.selectionChanged(editor.state.selection.empty);
    };
    editor.on("update", onUpdate);
    editor.on("selectionUpdate", onSelection);
    return () => {
      editor.off("update", onUpdate);
      editor.off("selectionUpdate", onSelection);
    };
  }, [options.editor, bridge]);
  useEffect(() => {
    bridge.bump();
  }, [options.mode, options.contentVersion, bridge]);
  const firstMode = useRef(true);
  useEffect(() => {
    if (firstMode.current) {
      firstMode.current = false;
      return;
    }
    addonEvents.modeChanged(options.mode);
  }, [options.mode]);
  useEffect(() => {
    if (live.current.stateRef.current.mode === "code") addonEvents.documentChanged("code");
  }, [options.code]);

  // Ansicht und Projektordner für window.list
  useEffect(() => {
    if (!isTauri) return;
    void api.addonWindowView(options.mode, options.projectRoot).catch(() => undefined);
  }, [options.mode, options.projectRoot]);

  // Sprache/Farbschema für app.info und initialize
  useEffect(() => {
    if (!isTauri) return;
    void api.addonsSetAppPrefs(options.locale, options.theme).catch(() => undefined);
  }, [options.locale, options.theme]);

  const dialogDone = useCallback((requestId: string, result: AddonDialogResult) => closeDialog(requestId, result), [closeDialog]);
  const clickStatusItem = useCallback((item: AddonUiItem) => {
    if (!item.command) return;
    void api.addonStatusClick(item.addonId, item.id).catch((error) => live.current.notify(notifyText(item.addonName, errorText(error)), "error"));
  }, []);
  const statusItems = useMemo(() => itemsForWindow(items, WINDOW_LABEL), [items]);

  return useMemo(
    () => ({ ...bridge, dialog: dialogs[0] ?? null, dialogDone, statusItems, clickStatusItem }),
    [bridge, dialogs, dialogDone, statusItems, clickStatusItem],
  );
}
