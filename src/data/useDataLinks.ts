// Verknüpfte Daten in der App: Zustand prüfen (nach Änderungen und beim Zurückkehren ins Fenster),
// aktualisieren, bearbeiten, lösen, neu einfügen.
import { useCallback, useEffect, useRef, useState } from "react";
import type { Editor } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { api, errorText } from "../api";
import type { DataLink, DataLinkStatus } from "../api";
import type { DataLinkResult } from "../components/DataLinkDialog";
import type { DialogApi } from "../components/Dialogs";
import { applyUpdates, buildTable, collectLinks, findItem, fingerprint, itemNode, tableRows } from "./links";
import type { LinkedItem, LinkUpdate } from "./links";

export type DataDialog = { item: LinkedItem | null; purpose: "table" | "value" };

type Options = {
  editor: Editor | null;
  root: string | null;
  /** Dokumentsprache */
  language: string;
  /** Pfad des geöffneten Dokuments (für „beim Öffnen aktualisieren“) */
  documentPath: string | null;
  autoUpdate: boolean;
  dialogs: DialogApi;
  notify: (message: string) => void;
  t: (text: string) => string;
};

/** Woran ein Element nach dem asynchronen Auslesen wiedererkannt wird. */
function keyOf(item: LinkedItem, node: PMNode | null): string {
  return `${item.kind}\n${JSON.stringify(item.link)}${item.kind === "chart" ? `\n${String(node?.attrs.code ?? "")}` : ""}`;
}

export function useDataLinks({ editor, root, language, documentPath, autoUpdate, dialogs, notify, t }: Options) {
  const [items, setItems] = useState<LinkedItem[]>([]);
  // nach Verknüpfung statt nach Reihenfolge: die Liste ändert sich, während geprüft wird
  const [statuses, setStatuses] = useState<Map<string, DataLinkStatus>>(new Map());
  const [dialog, setDialog] = useState<DataDialog | null>(null);
  const [managing, setManaging] = useState(false);
  const [dismissed, setDismissed] = useState("");
  const signature = items.map((item) => `${item.kind} ${JSON.stringify(item.link)}`).join("\n");
  const statusOf = (item: LinkedItem) => statuses.get(JSON.stringify(item.link));

  /** Nur bei Änderungen übernehmen (sonst zeichnete die App nach jeder Tipp-Pause neu). */
  const show = useCallback((next: LinkedItem[]) => {
    setItems((current) =>
      current.length === next.length && current.every((item, index) => item.pos === next[index].pos && item.kind === next[index].kind && item.link === next[index].link)
        ? current
        : next,
    );
  }, []);

  // Verknüpfungen nach Tipp-Pausen neu einsammeln
  useEffect(() => {
    if (!editor) return;
    let timer = 0;
    const collect = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => show(collectLinks(editor.state.doc)), 600);
    };
    collect();
    editor.on("update", collect);
    return () => {
      window.clearTimeout(timer);
      editor.off("update", collect);
    };
  }, [editor, documentPath, show]);

  const run = useRef(0);
  const check = useCallback(async () => {
    const id = ++run.current;
    if (!editor || !root) return setStatuses(new Map());
    const asked = collectLinks(editor.state.doc).map((item) => item.link);
    if (asked.length === 0) return setStatuses(new Map());
    try {
      const result = await api.dataLinksStatus(root, asked, language);
      if (id !== run.current) return;
      // Positionen erst jetzt einsammeln: während der Prüfung kann weitergeschrieben worden sein
      show(collectLinks(editor.state.doc));
      setStatuses(new Map(asked.map((link, index) => [JSON.stringify(link), result[index]])));
    } catch {
      if (id === run.current) setStatuses(new Map());
    }
  }, [editor, root, language, show]);

  useEffect(() => {
    void check();
  }, [check, signature]);
  useEffect(() => {
    const focused = () => void check();
    window.addEventListener("focus", focused);
    return () => window.removeEventListener("focus", focused);
  }, [check]);

  /** Liest die Dateien neu und ersetzt die Werte in **einem** Undo-Schritt. */
  const update = useCallback(
    async (targets: LinkedItem[]) => {
      if (!editor || !root || targets.length === 0) return;
      const wanted = new Set(
        targets.flatMap((target) => {
          const item = findItem(editor.state.doc, target);
          return item ? [keyOf(item, editor.state.doc.nodeAt(item.pos))] : [];
        }),
      );
      const results = new Map<string, (node: PMNode) => PMNode>();
      const errors: string[] = [];
      let edited = false;
      for (const item of collectLinks(editor.state.doc)) {
        const node = editor.state.doc.nodeAt(item.pos);
        const key = keyOf(item, node);
        if (!node || !wanted.has(key)) continue;
        if (item.kind === "table" && item.link.fingerprint && (await fingerprint(tableRows(node))) !== item.link.fingerprint) edited = true;
        if (results.has(key)) continue;
        try {
          const extract = await api.dataExtract(root, item.link, language);
          const link: DataLink = { ...item.link, fingerprint: extract.fingerprint };
          if (item.kind === "table") {
            results.set(key, (old) => buildTable(editor.schema, extract.rows, link, old));
          } else if (item.kind === "value") {
            if (extract.rows.length !== 1 || extract.rows[0].length !== 1) throw new Error(t("Ein Wert im Text braucht genau eine Zelle."));
            const text = extract.rows[0][0];
            results.set(key, (old) => old.type.create({ link, text }, null, old.marks));
          } else {
            const model = await api.chartFromCode(String(node.attrs.code ?? ""));
            if (!model) continue;
            const code = await api.chartToLatex({ ...model, data: extract.rows, source: link });
            results.set(key, (old) => old.type.create({ ...old.attrs, code, preview: "", previewCode: "" }, null, old.marks));
          }
        } catch (error) {
          errors.push(errorText(error));
        }
      }
      if (
        edited &&
        (await dialogs.confirm({
          title: t("Verknüpfte Daten aktualisieren"),
          message: t("Eine verknüpfte Tabelle wurde im Dokument geändert. Diese Änderungen werden durch die Werte aus der Datei ersetzt."),
          confirmLabel: t("Ersetzen"),
        })) !== true
      )
        return;
      const updates: LinkUpdate[] = [];
      for (const item of collectLinks(editor.state.doc)) {
        const node = editor.state.doc.nodeAt(item.pos);
        const make = results.get(keyOf(item, node));
        if (node && make) updates.push({ pos: item.pos, node: make(node) });
      }
      if (updates.length) editor.view.dispatch(applyUpdates(editor.state.tr, updates));
      if (errors.length) notify(errors[0]);
      else if (updates.length) notify(`${updates.length} × ${t("aus Datei aktualisiert.")}`);
      await check();
    },
    [editor, root, language, dialogs, notify, t, check],
  );

  const changed = items.filter((item) => statusOf(item)?.state === "changed");
  const missing = items.filter((item) => statusOf(item)?.state === "missing" || statusOf(item)?.state === "error");

  // beim Öffnen einmal automatisch, wenn gewünscht
  const automatic = useRef<string | null>(null);
  useEffect(() => {
    if (!autoUpdate || !documentPath || automatic.current === documentPath || statuses.size === 0) return;
    automatic.current = documentPath;
    if (changed.length) void update(changed);
  }, [autoUpdate, documentPath, statuses]);

  const unlink = useCallback(
    async (target: LinkedItem) => {
      if (!editor) return;
      const item = findItem(editor.state.doc, target);
      const node = item && itemNode(editor.state.doc, item);
      if (!item || !node) return;
      const tr = editor.state.tr;
      if (item.kind === "table") tr.setNodeMarkup(item.pos, undefined, { ...node.attrs, dataLink: null });
      else if (item.kind === "value") {
        const text = String(node.attrs.text ?? "");
        if (text) tr.replaceWith(item.pos, item.pos + node.nodeSize, editor.schema.text(text, node.marks));
        else tr.delete(item.pos, item.pos + node.nodeSize);
      } else {
        const model = await api.chartFromCode(String(node.attrs.code ?? "")).catch(() => null);
        if (!model) return;
        const code = await api.chartToLatex({ ...model, source: undefined });
        const current = editor.state.doc.nodeAt(item.pos);
        if (current?.attrs.code !== node.attrs.code) return;
        editor.view.dispatch(editor.state.tr.setNodeMarkup(item.pos, undefined, { ...current!.attrs, code }));
        return;
      }
      editor.view.dispatch(tr);
    },
    [editor],
  );

  const insert = useCallback(() => {
    if (!root) return notify(t("Kein Projektordner vorhanden."));
    setDialog({ item: null, purpose: "table" });
  }, [root, notify, t]);

  const edit = useCallback(
    (item: LinkedItem) => {
      // Diagramme werden im Diagramm-Dialog bearbeitet
      if (item.kind !== "chart") setDialog({ item, purpose: item.kind });
    },
    [],
  );

  const editValueAt = useCallback(
    (pos: number) => {
      const node = editor?.state.doc.nodeAt(pos);
      if (node?.type.name === "dataValue" && node.attrs.link) edit({ kind: "value", pos, link: node.attrs.link as DataLink });
    },
    [editor, edit],
  );

  const finishDialog = useCallback(
    (result: DataLinkResult | null) => {
      const request = dialog;
      setDialog(null);
      if (!result || !request || !editor) return;
      if (request.item) {
        const item = findItem(editor.state.doc, request.item);
        const node = item && itemNode(editor.state.doc, item);
        if (!item || !node) return;
        const next =
          item.kind === "table"
            ? buildTable(editor.schema, result.rows, result.link, node)
            : node.type.create({ link: result.link, text: result.rows[0][0] }, null, node.marks);
        editor.view.dispatch(applyUpdates(editor.state.tr, [{ pos: item.pos, node: next }]));
        return;
      }
      if (result.asValue) {
        const text = result.rows[0]?.[0] ?? "";
        if (!text) return notify(t("Die Zelle ist leer."));
        const { $from } = editor.state.selection;
        // nur Absätze und Überschriften der obersten Ebene behalten die Verknüpfung im Code
        const topLevel = $from.depth === 1 && ($from.parent.type.name === "paragraph" || $from.parent.type.name === "heading");
        if (result.keepLink && topLevel) editor.chain().focus().insertContent({ type: "dataValue", attrs: { link: result.link, text } }).run();
        else {
          editor.chain().focus().insertContent({ type: "text", text }).run();
          if (result.keepLink) notify(t("Verknüpfte Werte gibt es nur in Absätzen und Überschriften – der Wert wurde als Text eingefügt."));
        }
        return;
      }
      const table = buildTable(editor.schema, result.rows, result.keepLink ? result.link : null);
      // in einer Tabellenzelle stünde die Verknüpfung nicht im Code: hinter der äußeren Tabelle einfügen
      const { $from } = editor.state.selection;
      let outer = 0;
      for (let depth = $from.depth; depth > 0; depth--) if ($from.node(depth).type.name === "table") outer = depth;
      if (outer) editor.chain().focus().insertContentAt($from.after(outer), table.toJSON()).run();
      else editor.chain().focus().insertContent(table.toJSON()).run();
    },
    [dialog, editor, notify, t],
  );

  const banner = `${changed.map((item) => item.link.file).join("|")}#${missing.map((item) => item.link.file).join("|")}`;
  return {
    items,
    statusOf,
    changed,
    missing,
    dialog,
    managing,
    setManaging,
    showBar: (changed.length > 0 || missing.length > 0) && dismissed !== banner,
    dismiss: () => setDismissed(banner),
    check,
    update,
    unlink,
    insert,
    edit,
    editValueAt,
    finishDialog,
  };
}

export type DataLinks = ReturnType<typeof useDataLinks>;
