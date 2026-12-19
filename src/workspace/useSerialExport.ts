// Serienbriefe: Datendatei und Zielordner wählen, je Zeile ein PDF, mit Fortschritt und Abbruch.
import { useCallback, useState } from "react";
import type { MutableRefObject } from "react";
import type { Editor } from "@tiptap/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import type { DialogApi } from "../components/Dialogs";
import type { DocumentSettings } from "../latex/settings";
import type { DocState } from "./documentState";
import { documentJson } from "./documentJson";

type Options = {
  editor: Editor | null;
  stateRef: MutableRefObject<{ settings: DocumentSettings; customPreamble: string | null; docState: DocState | null; prefs: { allowOnline: boolean } }>;
  syncFromCode: () => Promise<boolean>;
  dialogs: DialogApi;
  notify: (message: string) => void;
  t: (text: string) => string;
  onStart: () => void;
};

export function useSerialExport({ editor, stateRef, syncFromCode, dialogs, notify, t, onStart }: Options) {
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);

  const start = useCallback(async () => {
    const current = stateRef.current.docState;
    if (!editor || !current || progress) return;
    const data = await open({ title: t("Datendatei für Serienbriefe"), multiple: false, filters: [{ name: t("Tabellen (CSV, Excel, LibreOffice)"), extensions: ["csv", "tsv", "txt", "xlsx", "xlsm", "ods"] }] });
    if (typeof data !== "string") return;
    const folder = await open({ title: t("Zielordner für die PDF-Dateien"), directory: true, multiple: false });
    if (typeof folder !== "string") return;
    try {
      if (!(await syncFromCode())) return;
      const state = stateRef.current;
      onStart();
      setProgress({ done: 0, total: 0 });
      const unlisten = await api.onSerialProgress(setProgress).catch(() => null);
      const result = await api
        .serialExport({
          document: documentJson(editor),
          settings: state.settings,
          customPreamble: state.customPreamble,
          projectRoot: current.root,
          data,
          folder,
          allowOnline: state.prefs.allowOnline,
        })
        .finally(() => {
          unlisten?.();
          setProgress(null);
        });
      const summary = `${result.written} × ${t("PDF erzeugt")}${result.cancelled ? ` – ${t("abgebrochen")}` : ""}`;
      if (result.failed.length) await dialogs.alert(t("Serienbriefe"), `${summary}\n\n${result.failed.slice(0, 10).join("\n")}`);
      else notify(summary);
    } catch (error) {
      await dialogs.alert(t("Serienbriefe"), errorText(error));
    }
  }, [editor, stateRef, syncFromCode, dialogs, notify, t, onStart, progress]);

  return { progress, start, cancel: () => void api.cancelSerial() };
}
