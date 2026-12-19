// Versionsverlauf und Vergleich: Verlauf laden, Version anlegen/speichern/vergleichen/wiederherstellen/umbenennen/
// löschen. Aus App.tsx ausgelagert (nur Callbacks, keine Effekte).
import { useCallback, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { Editor } from "@tiptap/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import type { EmbeddedAsset, TextDiff, VersionInfo, VersionStore } from "../api";
import type { DialogApi } from "../components/Dialogs";
import { languageInfo } from "../i18n";
import { normalizeSettings } from "../latex/settings";
import type { DocumentSettings } from "../latex/settings";
import { fileName } from "./documentState";
import { lacksDocument } from "./partialFile";
import type { CodeBase, StateSnapshot } from "./documentState";

export type VersionHistoryContext = {
  editor: Editor | null;
  dialogs: DialogApi;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  stateRef: { current: StateSnapshot };
  docCode: { current: string | null };
  codeBase: { current: CodeBase | null };
  saveToRef: { current: (path: string, kind: "visutex" | "tex", sourceRoot: string | null, versionName?: string | null) => Promise<boolean> };
  currentLatex: (quiet?: boolean) => Promise<{ latex: string; assets: EmbeddedAsset[]; generatedPreamble: string }>;
  onCodeChange: (value: string) => void;
  markDirty: () => void;
  setContentVersion: Dispatch<SetStateAction<number>>;
  setSettingsState: Dispatch<SetStateAction<DocumentSettings>>;
  setCustomPreamble: Dispatch<SetStateAction<string | null>>;
  /** Von App vor dem Speichern-Teil angelegt (saveTo nutzt sie); hier gesetzt. */
  historyVisible: { current: boolean };
  loadHistoryRef: { current: () => Promise<void> };
  recordVersionRef: { current: (path: string, root: string, latex: string | null) => Promise<void> };
};

export function useVersionHistory(context: VersionHistoryContext) {
  const { editor, dialogs, t, notify, stateRef, docCode, codeBase, saveToRef, currentLatex, onCodeChange, markDirty, setContentVersion, setSettingsState, setCustomPreamble, historyVisible, loadHistoryRef, recordVersionRef } = context;
  const [history, setHistory] = useState<{ versions: VersionInfo[] | null; busy: boolean; location: string } | null>(null);
  historyVisible.current = history !== null;
  const [comparison, setComparison] = useState<{ oldLabel: string; newLabel: string; diff: TextDiff; version: VersionInfo | null } | null>(null);

  /** Ablage des Verlaufs: Projektdatei (reist mit) bzw. für .tex-Dateien nach Einstellung (null: ungespeichert). */
  const versionStore = (): VersionStore | null => {
    const current = stateRef.current.docState;
    if (!current?.path || current.temporary) return null;
    if (current.kind === "visutex") return { kind: "project", path: current.path };
    const { versionLocation, versionDir } = stateRef.current.prefs;
    return { kind: "file", path: current.path, location: versionLocation, dir: versionDir || undefined };
  };

  const loadHistory = useCallback(async () => {
    const store = versionStore();
    if (!store) {
      setHistory({ versions: null, busy: false, location: "" });
      return;
    }
    setHistory((current) => ({ versions: current?.versions ?? null, busy: true, location: current?.location ?? "" }));
    try {
      const [versions, location] = await Promise.all([api.historyList(store), api.historyLocation(store)]);
      setHistory({ versions, busy: false, location });
    } catch (error) {
      notify(errorText(error), "error");
      setHistory((current) => current && { ...current, busy: false });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [notify]);

  /** Nach dem Speichern einer .tex-Datei: Version anlegen (Projektdateien legt Rust beim Speichern selbst an). */
  const recordVersion = useCallback(
    async (path: string, root: string, latex: string | null) => {
      const { versionLocation, versionDir } = stateRef.current.prefs;
      const store: VersionStore = { kind: "file", path, location: versionLocation, dir: versionDir || undefined };
      try {
        const text = latex ?? (await currentLatex(true)).latex;
        const info = await api.historySnapshot(store, text, null, root);
        if (info && historyVisible.current) void loadHistory();
      } catch (error) {
        // Speichern hat geklappt – trotzdem sichtbar melden, sonst fehlt die Version unbemerkt
        notify(`${t("Version konnte nicht angelegt werden:")} ${errorText(error)}`, "error");
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [currentLatex, loadHistory, notify, t],
  );
  recordVersionRef.current = recordVersion;
  loadHistoryRef.current = loadHistory;

  const versionLabel = (version: VersionInfo) =>
    `${version.name || t("Version")} – ${new Date(version.created).toLocaleString(languageInfo(stateRef.current.prefs.language).locale, { dateStyle: "medium", timeStyle: "short" })}`;

  const saveVersion = useCallback(async () => {
    const store = versionStore();
    if (!store) {
      await dialogs.alert(t("Version speichern"), t("Versionen gibt es erst, wenn das Dokument gespeichert ist. Bitte zuerst speichern (Strg+S)."));
      return;
    }
    const values = await dialogs.form({
      title: t("Version speichern"),
      fields: [{ kind: "text", name: "name", label: t("Name der Version"), value: "", required: true, placeholder: t("z. B. Abgabe, Entwurf 2") }],
    });
    if (!values) return;
    try {
      const current = stateRef.current.docState;
      // Projektdatei: speichern und dabei die Version benennen (landet so auch in der Datei)
      if (store.kind === "project" && current) {
        if (!(await saveToRef.current(store.path, "visutex", current.root, String(values.name)))) return;
      } else {
        const { latex } = await currentLatex(true);
        await api.historySnapshot(store, latex, String(values.name), current?.root ?? null);
      }
      notify(`${t("Version gespeichert:")} ${String(values.name)}`);
      if (historyVisible.current) void loadHistory();
    } catch (error) {
      notify(errorText(error), "error");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [currentLatex, dialogs, loadHistory, notify, t]);

  const compareVersion = useCallback(
    async (version: VersionInfo) => {
      const store = versionStore();
      if (!store) return;
      try {
        const [old, { latex }] = await Promise.all([api.historyRead(store, version.id), currentLatex(true)]);
        setComparison({ oldLabel: versionLabel(version), newLabel: t("Aktueller Stand"), diff: await api.compareTexts(old, latex), version });
      } catch (error) {
        notify(errorText(error), "error");
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [currentLatex, notify, t],
  );

  const compareWithFile = useCallback(async () => {
    const file = await open({ multiple: false, title: t("Mit Datei vergleichen"), filters: [{ name: "LaTeX", extensions: ["tex", "ltx", "txt"] }] });
    if (typeof file !== "string") return;
    try {
      const [old, { latex }] = await Promise.all([api.readTextFile(file), currentLatex(true)]);
      setComparison({ oldLabel: fileName(file), newLabel: t("Aktueller Stand"), diff: await api.compareTexts(old, latex), version: null });
    } catch (error) {
      notify(errorText(error), "error");
    }
  }, [currentLatex, notify, t]);

  /** Version zurückholen; der aktuelle Stand wird vorher als Version gesichert. */
  const restoreVersion = useCallback(
    async (version: VersionInfo) => {
      const store = versionStore();
      const root = stateRef.current.docState?.root ?? null;
      if (!store || !editor) return;
      const answer = await dialogs.confirm({
        title: t("Version wiederherstellen"),
        message: `${versionLabel(version)}\n\n${t("Der aktuelle Stand wird vorher als Version gesichert. Übernommen ist die wiederhergestellte Fassung erst nach dem Speichern.")}`,
        confirmLabel: t("Wiederherstellen"),
      });
      if (answer !== true) return;
      try {
        const text = await api.historyRead(store, version.id);
        const { latex, generatedPreamble, assets } = await currentLatex(true);
        // aktuellen Stand (mit Bildern) sichern, dann Bilder/Literatur der Version zurückholen
        await api.historySnapshot(store, latex, null, root);
        const restoredFiles = root ? await api.historyRestoreFiles(store, version.id, root) : [];
        const current = stateRef.current;
        if (current.mode === "code") {
          onCodeChange(text);
        } else {
          const result = await api.codeToDocument({
            code: text,
            settings: current.settings,
            generatedPreamble,
            customPreamble: current.customPreamble,
            projectRoot: current.docState?.root ?? null,
          });
          editor.commands.setContent(result.document, { emitUpdate: false });
          setContentVersion((value) => value + 1);
          setSettingsState(normalizeSettings(result.settings));
          setCustomPreamble(result.customPreamble);
          // exakt die Fassung der Version (verlustfrei), bis wieder bearbeitet wird. Ältere Versionen einer
          // Teildatei enthalten noch ein vollständiges Dokument – dann entsteht der Inhalt neu aus dem Export
          docCode.current = current.docState?.partial && !lacksDocument(text) ? null : text;
          codeBase.current = { code: text, generatedPreamble, assets };
          markDirty();
        }
        setComparison(null);
        notify(t("Version wiederhergestellt – mit Strg+S speichern, um sie zu übernehmen."));
        if (restoredFiles.length) notify(`${t("Dateien der Version zurückgeholt:")} ${restoredFiles.join(", ")}`);
        if (historyVisible.current) void loadHistory();
      } catch (error) {
        await dialogs.alert(t("Version wiederherstellen"), errorText(error));
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [currentLatex, dialogs, editor, loadHistory, markDirty, notify, t],
  );

  const renameVersion = useCallback(
    async (version: VersionInfo) => {
      const store = versionStore();
      if (!store) return;
      const values = await dialogs.form({
        title: t("Version umbenennen"),
        fields: [{ kind: "text", name: "name", label: t("Name der Version"), value: version.name, placeholder: t("leer: automatisch") }],
      });
      if (!values) return;
      try {
        await api.historyRename(store, version.id, String(values.name));
        void loadHistory();
      } catch (error) {
        notify(errorText(error), "error");
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [dialogs, loadHistory, notify, t],
  );

  const deleteVersion = useCallback(
    async (version: VersionInfo) => {
      const store = versionStore();
      if (!store) return;
      const answer = await dialogs.confirm({ title: t("Version löschen"), message: versionLabel(version), confirmLabel: t("Löschen"), danger: true });
      if (answer !== true) return;
      try {
        await api.historyDelete(store, version.id);
        void loadHistory();
      } catch (error) {
        notify(errorText(error), "error");
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [dialogs, loadHistory, notify, t],
  );

  return {
    history,
    setHistory,
    comparison,
    setComparison,
    loadHistory,
    saveVersion,
    compareVersion,
    compareWithFile,
    restoreVersion,
    renameVersion,
    deleteVersion,
  };
}
