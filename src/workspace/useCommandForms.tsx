// Bedienelemente für unbekannte/eigene Befehle und Umgebungen (R4): Dialog zum Bearbeiten (Doppelklick auf den Chip
// bzw. die Kopfzeile), Einfügen aus dem Menüband (Gruppe „Dokumentbefehle“) und das Flicken des Originalcodes,
// damit im .tex nur das geänderte Argument abweicht. Zerlegen/Zusammensetzen macht Rust (api.parseInvocation/replaceArgs).
import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import type { ReactNode } from "react";
import type { Editor } from "@tiptap/core";
import type { Node as PmNode } from "@tiptap/pm/model";
import type { Transaction } from "@tiptap/pm/state";
import { api, errorText } from "../api";
import type { Analysis, CommandSignature, ParsedInvocation } from "../api";
import { buildFields, environmentArgs, ribbonSignatures, skeletonFor } from "../latex/commandForm";
import type { DocumentSettings } from "../latex/settings";

const CommandDialog = lazy(() => import("../components/CommandDialog"));

type DialogState = {
  parsed: ParsedInvocation;
  code: string;
  isNew: boolean;
  onApply: (code: string) => void;
  onCode: ((current: string) => void) | null;
};

type JsonNode = { attrs?: Record<string, unknown>; content?: JsonNode[] };

/**
 * Überträgt `sourceLatex`/`sourceKey` aus dem von Rust gelieferten Block auf die Knoten der Transaktion
 * (gleiche Struktur, nur diese Attribute unterscheiden sich); Größen ändern sich nicht, Positionen bleiben gültig.
 */
function syncSourceAttrs(tr: Transaction, start: number, json: JsonNode): Transaction {
  const walk = (pmNode: PmNode, node: JsonNode, pos: number) => {
    for (const key of ["sourceLatex", "sourceKey"]) {
      const next = (node.attrs?.[key] ?? null) as unknown;
      if ((pmNode.attrs[key] ?? null) !== next) {
        const current = tr.doc.nodeAt(pos);
        if (current) tr.setNodeMarkup(pos, undefined, { ...current.attrs, [key]: next });
      }
    }
    let offset = pos + 1;
    pmNode.forEach((child, _o, childIndex) => {
      const childJson = node.content?.[childIndex];
      if (childJson) walk(child, childJson, offset);
      offset += child.nodeSize;
    });
  };
  const block = tr.doc.nodeAt(start);
  if (block) walk(block, json, start);
  return tr;
}

export type CommandFormsContext = {
  editor: Editor | null;
  t: (text: string) => string;
  notify: (message: string, kind?: "info" | "error") => void;
  analysis: Analysis | null;
  customPreamble: string | null;
  settings: DocumentSettings;
};

export function useCommandForms({ editor, t, notify, analysis, customPreamble, settings }: CommandFormsContext) {
  const [dialog, setDialog] = useState<DialogState | null>(null);
  const [documentCommands, setDocumentCommands] = useState<CommandSignature[]>([]);
  const preamble = customPreamble ?? "";

  // Eigene Befehle/Umgebungen des Dokuments und der eingeschalteten Add-ons (`latexCommands`, R4-j) für die
  // Menüband-Gruppe (sie erscheint nur, wenn es welche gibt)
  useEffect(() => {
    let cancelled = false;
    api
      .commandSignatures(preamble, null)
      .then((list) => !cancelled && setDocumentCommands(ribbonSignatures(list)))
      .catch(() => !cancelled && setDocumentCommands([]));
    return () => {
      cancelled = true;
    };
  }, [preamble]);

  /**
   * Knoten ändern und den Originalcode flicken: geändert wird nur das Argument; der Rest des Absatzes bzw.
   * der Umgebung bleibt zeichengleich (Rust: patch_block_source). Ohne Original: normaler Neuaufbau.
   * Alles geschieht in EINER Transaktion (ein Undo-Schritt, Cursor bleibt): der Knoten bekommt neue Attribute,
   * das Flicken ändert danach nur `sourceLatex`/`sourceKey` der betroffenen Knoten.
   */
  const applyEdit = useCallback(
    async (pos: number, patch: Record<string, unknown>, oldFragment: string, newFragment: string) => {
      if (!editor) return;
      const before = editor.state.doc;
      const node = before.nodeAt(pos);
      const currentCode = node ? (node.type.name === "rawLatexInline" ? String(node.attrs.latex ?? "") : `\\begin{${String(node.attrs.name ?? "")}}${String(node.attrs.args ?? "")}`) : null;
      if (!node || currentCode !== oldFragment) {
        notify(t("Der Text wurde inzwischen geändert; die Änderung wurde nicht übernommen."), "error");
        return;
      }
      const plain = editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...patch });
      const $pos = before.resolve(pos);
      const index = $pos.index(0);
      const start = $pos.depth >= 1 ? $pos.before(1) : pos;
      let flicked = plain;
      try {
        const result = await api.patchBlockSource(plain.doc.toJSON(), index, oldFragment, newFragment, settings, customPreamble);
        if (result.patched && result.block && editor.state.doc === before) {
          flicked = syncSourceAttrs(editor.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, ...patch }), start, result.block as JsonNode);
        }
      } catch {
        // Flicken ist nur eine Verfeinerung; der geänderte Knoten wird trotzdem übernommen
      }
      if (editor.state.doc !== before) {
        // zwischenzeitlich geändert: nur übernehmen, wenn derselbe Knoten noch an derselben Stelle steht
        const latest = editor.state.doc.nodeAt(pos);
        if (!latest || latest.type !== node.type || latest.attrs !== node.attrs) {
          notify(t("Der Text wurde inzwischen geändert; die Änderung wurde nicht übernommen."), "error");
          return;
        }
        flicked = editor.state.tr.setNodeMarkup(pos, undefined, { ...latest.attrs, ...patch });
      }
      editor.view.dispatch(flicked);
      editor.commands.focus();
    },
    [editor, settings, customPreamble, notify, t],
  );

  /**
   * Öffnet den Argument-Dialog für den Knoten an `pos`; false = nicht zerlegbar (Aufrufer nimmt den Code-Dialog).
   * `asCode` bekommt beim Rückfall den aktuellen (ggf. schon geänderten) Code der Feldeingaben.
   */
  const openForNode = useCallback(
    async (pos: number, asCode: (current?: string) => Promise<void>): Promise<boolean> => {
      if (!editor) return false;
      const node = editor.state.doc.nodeAt(pos);
      if (!node) return false;
      const inline = node.type.name === "rawLatexInline";
      if (!inline && node.type.name !== "environmentBlock") return false;
      const name = String(node.attrs.name ?? "");
      const oldArgs = String(node.attrs.args ?? "");
      const code = inline ? String(node.attrs.latex ?? "") : `\\begin{${name}}${oldArgs}`;
      let parsed: ParsedInvocation | null = null;
      try {
        parsed = await api.parseInvocation(code, preamble, null);
      } catch {
        parsed = null;
      }
      if (!parsed || buildFields(parsed).length === 0) return false;
      setDialog({
        parsed,
        code,
        isNew: false,
        onCode: (current) => {
          setDialog(null);
          void asCode(current);
        },
        onApply: (next) => {
          setDialog(null);
          if (next === code) return;
          if (inline) void applyEdit(pos, { latex: next }, code, next);
          else void applyEdit(pos, { args: environmentArgs(next, name) }, code, next);
        },
      });
      return true;
    },
    [editor, preamble, applyEdit],
  );

  /** Menüband: Befehl/Umgebung des Dokuments einfügen – zuerst Dialog mit leeren Feldern. */
  const insertCommand = useCallback(
    async (signature: CommandSignature) => {
      if (!editor) return;
      const code = skeletonFor(signature);
      let parsed: ParsedInvocation | null = null;
      try {
        parsed = await api.parseInvocation(code, preamble, null);
      } catch (error) {
        notify(errorText(error), "error");
        return;
      }
      if (!parsed) {
        notify(t("Dieser Befehl lässt sich nicht in Felder zerlegen."), "error");
        return;
      }
      const insert = (next: string) => {
        if (signature.kind === "command") {
          editor.chain().focus().insertContent({ type: "rawLatexInline", attrs: { latex: next } }).run();
          return;
        }
        const attrs = { name: signature.name, args: environmentArgs(next, signature.name) };
        if (!editor.state.selection.empty && editor.can().wrapIn("environmentBlock", attrs)) {
          editor.chain().focus().wrapIn("environmentBlock", attrs).run();
        } else {
          editor.chain().focus().insertContent({ type: "environmentBlock", attrs, content: [{ type: "paragraph" }] }).run();
        }
      };
      // Ohne Felder gibt es nichts auszufüllen: sofort einfügen
      if (buildFields(parsed).length === 0) {
        insert(code);
        return;
      }
      setDialog({
        parsed,
        code,
        isNew: true,
        onCode: null,
        onApply: (next) => {
          setDialog(null);
          insert(next);
        },
      });
    },
    [editor, preamble, notify, t],
  );

  const dialogNode: ReactNode = dialog ? (
    <Suspense fallback={null}>
      <CommandDialog
        parsed={dialog.parsed}
        code={dialog.code}
        preamble={preamble}
        isNew={dialog.isNew}
        analysis={analysis}
        onApply={dialog.onApply}
        onCode={dialog.onCode}
        onCancel={() => setDialog(null)}
      />
    </Suspense>
  ) : null;

  return { commandDialog: dialogNode, documentCommands, openCommandForNode: openForNode, insertDocumentCommand: insertCommand };
}
