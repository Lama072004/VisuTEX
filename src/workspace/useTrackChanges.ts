/**
 * Änderungen nachverfolgen (R2.1) – Zustand der Oberfläche: Umschalter, Liste der Änderungen,
 * Annehmen/Ablehnen, Navigation, Anzeige-Filter und Darstellung im PDF (`settings.review.markup`).
 * Die Transaktionslogik liegt in `editor/trackChanges.ts`, Export/Import in Rust.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Editor } from "@tiptap/core";
import type { DocumentSettings, ReviewAuthor } from "../latex/settings";
import type { TrackedChangeEntry } from "../editor/trackChanges";
import {
  changesAtSelection,
  documentChanges,
  gotoChange,
  resolveDocumentChanges,
  setTrackChanges,
} from "../editor/trackChangesExtension";

/** Anzeige im Editor: alles markiert · nur Endfassung (Löschungen ausgeblendet) · Original (Einfügungen ausgeblendet) */
export type ChangeFilter = "markup" | "final" | "original";

/** Feste Farbpalette (xcolor-Namen, im PDF gleich) für neue Autoren */
export const AUTHOR_COLORS = ["blue", "red", "teal", "orange", "violet", "olive", "magenta", "brown"] as const;

/** Kürzel aus einem Namen: Anfangsbuchstaben (ASCII), sonst „ICH“. */
export function initialsOf(name: string): string {
  const letters = name
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .split(/\s+/)
    .map((part) => part.replace(/[^A-Za-z0-9]/g, "").charAt(0).toUpperCase())
    .join("");
  return letters.slice(0, 4) || "ICH";
}

type Options = {
  editor: Editor | null;
  settings: DocumentSettings;
  updateSettings: (patch: Partial<DocumentSettings>) => void;
  reviewerName: string;
  reviewerInitials: string;
  notify: (message: string, kind?: "info" | "error") => void;
  t: (text: string) => string;
};

export function useTrackChanges({ editor, settings, updateSettings, reviewerName, reviewerInitials, notify, t }: Options) {
  const [enabled, setEnabled] = useState(false);
  const [entries, setEntriesState] = useState<TrackedChangeEntry[]>([]);
  const [filter, setFilter] = useState<ChangeFilter>("markup");
  const structuralShown = useRef(0);
  const entriesKey = useRef("");
  const author = (reviewerInitials.trim() || initialsOf(reviewerName || settings.metadata.author)).replace(/[^A-Za-z0-9]/g, "").slice(0, 16);

  // Nur bei echter Änderung der Liste neu zeichnen (sonst rendert die App nach jeder Tipp-Pause neu).
  const setEntries = useCallback((next: TrackedChangeEntry[]) => {
    const key = JSON.stringify(next);
    if (key === entriesKey.current) return;
    entriesKey.current = key;
    setEntriesState(next);
  }, []);

  // Liste aktuell halten (nach jeder Dokumentänderung, entprellt) – auch nach `setContent` ohne
  // Update-Ereignis (Laden, Wechsel aus der Code-Ansicht, Version wiederherstellen).
  useEffect(() => {
    if (!editor) return;
    let timer = 0;
    const refresh = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (!editor.isDestroyed) setEntries(documentChanges(editor));
      }, 150);
    };
    const onTransaction = ({ transaction }: { transaction: { docChanged: boolean } }) => {
      if (transaction.docChanged) refresh();
    };
    refresh();
    editor.on("transaction", onTransaction);
    editor.on("create", refresh);
    return () => {
      window.clearTimeout(timer);
      editor.off("transaction", onTransaction);
      editor.off("create", refresh);
    };
  }, [editor, setEntries]);

  // Editor-Speicher (Plugin) folgt dem Umschalter und dem Autor
  useEffect(() => {
    if (!editor) return;
    setTrackChanges(editor, enabled, author, () => {
      // Je Vorfall (nicht nur einmal je Sitzung), aber höchstens alle 5 s – Enter-Folgen sollen nicht nerven.
      const now = Date.now();
      if (now - structuralShown.current < 5000) return;
      structuralShown.current = now;
      notify(t("Absatz- und Objektänderungen (neue Absätze, Tabellen, Bilder …) werden nicht als Änderung markiert."));
    });
  }, [editor, enabled, author, notify, t]);

  // Eigenen Autor in den Dokumenteinstellungen führen (Name und Farbe für \definechangesauthor) – erst, wenn
  // es eine eigene Änderung gibt: Einschalten allein ändert das Dokument nicht.
  const hasOwnChange = entries.some((entry) => entry.author === author);
  useEffect(() => {
    if (!enabled || !author || !hasOwnChange) return;
    const known = settings.review.authors.find((entry) => entry.id === author);
    const name = reviewerName.trim() || settings.metadata.author.trim();
    if (known && (known.name || !name)) return;
    const used = new Set(settings.review.authors.map((entry) => entry.color));
    const color = known?.color || AUTHOR_COLORS.find((candidate) => !used.has(candidate)) || "blue";
    const next: ReviewAuthor = { id: author, name, color };
    updateSettings({
      review: { ...settings.review, authors: [...settings.review.authors.filter((entry) => entry.id !== author), next] },
    });
  }, [enabled, author, hasOwnChange, reviewerName, settings.review, settings.metadata.author, updateSettings]);

  const toggle = useCallback(() => {
    setEnabled((value) => {
      notify(value ? t("Änderungen nachverfolgen ist aus.") : t("Änderungen nachverfolgen ist an."));
      return !value;
    });
  }, [notify, t]);

  const resolve = useCallback(
    (list: TrackedChangeEntry[], accept: boolean) => {
      if (!editor || list.length === 0) return;
      const done = resolveDocumentChanges(editor, list, accept);
      setEntries(documentChanges(editor));
      // Veraltete Einträge (Dokument inzwischen geändert) werden nie blind angewendet.
      if (done < list.length) notify(t("Die Änderung hat sich inzwischen geändert – die Liste wurde aktualisiert. Bitte erneut wählen."), "error");
    },
    [editor, notify, setEntries, t],
  );

  const resolveCurrent = useCallback(
    (accept: boolean) => {
      if (!editor) return;
      const here = changesAtSelection(editor);
      if (here.length === 0) {
        notify(t("An der Schreibmarke steht keine Änderung."));
        return;
      }
      resolve(here, accept);
      gotoChange(editor, 1);
    },
    [editor, notify, resolve, t],
  );

  const resolveAll = useCallback((accept: boolean) => editor && resolve(documentChanges(editor), accept), [editor, resolve]);

  const resolveAuthor = useCallback(
    (id: string, accept: boolean) => editor && resolve(documentChanges(editor).filter((entry) => entry.author === id), accept),
    [editor, resolve],
  );

  const goto = useCallback(
    (direction: 1 | -1) => {
      if (!editor) return;
      if (!gotoChange(editor, direction)) notify(t("Das Dokument enthält keine Änderungen."));
    },
    [editor, notify, t],
  );

  const authorName = useCallback(
    (id: string) => settings.review.authors.find((entry) => entry.id === id)?.name || id,
    [settings.review.authors],
  );

  const authors = useMemo(() => Array.from(new Set(entries.map((entry) => entry.author).filter(Boolean))), [entries]);

  return {
    enabled,
    toggle,
    author,
    entries,
    authors,
    authorName,
    filter,
    setFilter,
    markup: settings.review.markup,
    setMarkup: (markup: DocumentSettings["review"]["markup"]) => updateSettings({ review: { ...settings.review, markup } }),
    resolve,
    resolveCurrent,
    resolveAll,
    resolveAuthor,
    goto,
    jump: (entry: TrackedChangeEntry) => {
      if (!editor) return;
      if (!gotoChange(editor, 1, entry)) {
        setEntries(documentChanges(editor));
        notify(t("Die Änderung hat sich inzwischen geändert – die Liste wurde aktualisiert. Bitte erneut wählen."), "error");
      }
    },
  };
}

export type TrackChangesUi = ReturnType<typeof useTrackChanges>;
