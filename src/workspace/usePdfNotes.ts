/**
 * PDF-Notizen übernehmen (R2.3): Datei wählen → Notizen lesen (Rust) → über SyncTeX der aktuellen
 * Kompilierung und die Blockzeilen einem Block zuordnen → gewählte Notizen als Randkommentare hinter dem
 * Block einfügen (eine Transaktion, ein Rückgängig-Schritt; schon vorhandene gleiche Kommentare werden übersprungen).
 */
import { useCallback, useState } from "react";
import type { MutableRefObject } from "react";
import type { Editor } from "@tiptap/core";
import { open } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "../api";
import type { PdfNote } from "../api";
import { noteComment, noteQuality } from "../editor/comments";
import type { NoteLabels } from "../editor/comments";
import { blockForLine } from "../editor/syncLines";
import type { BlockLines } from "../editor/syncLines";
import type { LocatedNote } from "../components/PdfNotesDialog";
import { fileName } from "./documentState";

type Options = {
  editor: Editor | null;
  lastCompiled: MutableRefObject<{ pdfId: number; blockLines: BlockLines | null } | null>;
  /** LaTeX der letzten erfolgreichen Kompilierung (zu `lastCompiled`) */
  lastCompiledLatex: MutableRefObject<string>;
  /** LaTeX des aktuellen Dokumentstands */
  currentLatex: (quiet?: boolean) => Promise<{ latex: string }>;
  compile: () => Promise<number | null>;
  notify: (message: string, kind?: "info" | "error") => void;
  t: (text: string) => string;
  locale: string;
};

export type PdfNotesState = { fileName: string; notes: LocatedNote[]; truncated: boolean };

function snippet(text: string, max = 50): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length > max ? `${flat.slice(0, max - 1)}…` : flat;
}

export function usePdfNotes({ editor, lastCompiled, lastCompiledLatex, currentLatex, compile, notify, t, locale }: Options) {
  const [state, setState] = useState<PdfNotesState | null>(null);
  const labels = useCallback((): NoteLabels => ({ note: t("Notiz"), page: t("S."), reply: t("Antwort"), markOnly: t("(Markierung ohne Notiz)") }), [t]);

  const openNotes = useCallback(async () => {
    if (!editor) return;
    const file = await open({ multiple: false, title: t("PDF-Notizen übernehmen"), filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof file !== "string") return;
    try {
      const read = await api.pdfNotesRead(file);
      // Zuordnung nur über eine Kompilierung des **aktuellen** Stands (Plan 3.4 Schritt 2): sonst erst kompilieren;
      // schlägt das fehl, gilt die letzte Kompilierung nur „ungefähr“.
      const { latex } = await currentLatex(true);
      if (!lastCompiled.current || lastCompiledLatex.current !== latex) await compile();
      const compiled = lastCompiled.current;
      const compiledIsCurrent = lastCompiledLatex.current === latex;
      const locations = compiled
        ? await api.pdfNotesLocate(compiled.pdfId, read.fingerprints, read.notes.map((note) => ({ page: note.page, x: note.x, y: note.y })))
        : read.notes.map(() => ({ line: null, quality: "none" as const }));
      const doc = editor.state.doc;
      const existing = new Map<number, Set<string>>();
      doc.forEach((node, _offset, index) => {
        if (node.type.name === "rawLatexBlock" && index > 0) {
          // Kommentar gehört zum vorigen Inhaltsblock
          let owner = index - 1;
          while (owner > 0 && doc.child(owner).type.name === "rawLatexBlock") owner -= 1;
          const list = existing.get(owner) ?? new Set<string>();
          list.add(String(node.attrs.rawLatex ?? ""));
          existing.set(owner, list);
        }
      });
      const notes: LocatedNote[] = read.notes.map((note: PdfNote, index) => {
        const location = locations[index] ?? { line: null, quality: "none" as const };
        const block = location.line !== null && compiled?.blockLines ? blockForLine(compiled.blockLines, location.line) : -1;
        const valid = block >= 0 && block < doc.childCount;
        const comment = noteComment(note, labels(), locale);
        return {
          note,
          block: valid ? block : null,
          target: valid ? snippet(doc.child(block).textContent || doc.child(block).type.name) : "",
          quality: valid ? noteQuality(location.quality, note.approximate, compiledIsCurrent) : "none",
          duplicate: valid && (existing.get(block)?.has(comment) ?? false),
        };
      });
      setState({ fileName: fileName(file), notes, truncated: read.truncated });
    } catch (error) {
      notify(errorText(error), "error");
    }
  }, [compile, currentLatex, editor, labels, lastCompiled, lastCompiledLatex, locale, notify, t]);

  const apply = useCallback(
    (chosen: LocatedNote[]) => {
      if (!editor) return;
      const doc = editor.state.doc;
      const byBlock = new Map<number, string[]>();
      for (const entry of chosen) {
        if (entry.duplicate) continue;
        const key = entry.block ?? doc.childCount;
        const list = byBlock.get(key) ?? [];
        list.push(noteComment(entry.note, labels(), locale));
        byBlock.set(key, list);
      }
      const type = editor.schema.nodes.rawLatexBlock;
      if (!type || byBlock.size === 0) {
        setState(null);
        return;
      }
      // Blockende-Positionen vor dem Einfügen; von hinten nach vorn einfügen (Positionen bleiben gültig)
      const ends: number[] = [];
      let position = 0;
      doc.forEach((node) => {
        position += node.nodeSize;
        ends.push(position);
      });
      const tr = editor.state.tr;
      let placed = 0;
      let unplaced = 0;
      for (const block of [...byBlock.keys()].sort((a, b) => b - a)) {
        const comments = byBlock.get(block) ?? [];
        const at = block >= doc.childCount ? doc.content.size : ends[block];
        tr.insert(at, comments.map((rawLatex) => type.create({ rawLatex })));
        if (block >= doc.childCount) unplaced += comments.length;
        else placed += comments.length;
      }
      // Kommentarblöcke sind keine Textänderung (Änderungen nachverfolgen: nicht markieren, kein Hinweis)
      tr.setMeta("trackChanges", "ignore");
      editor.view.dispatch(tr.scrollIntoView());
      setState(null);
      const text = `${placed + unplaced} ${t("Notizen übernommen")}${unplaced ? ` (${unplaced} ${t("am Dokumentende")})` : ""}.`;
      notify(text);
    },
    [editor, labels, locale, notify, t],
  );

  return { pdfNotes: state, openPdfNotes: openNotes, applyPdfNotes: apply, closePdfNotes: () => setState(null) };
}
