/**
 * Leistung: React sichert vor **jeder** eigenen Aktualisierung die Auswahl eines fokussierten
 * `contenteditable`-Elements und durchläuft dazu dessen ganzen Inhalt (bei 190 Seiten ≈ 12 000 Knoten, mit
 * erzwungenem Layout). Den Dokumentinhalt verwaltet ProseMirror, nicht React – die Sicherung ist hier
 * nutzlos. React erkennt solche Elemente an der Eigenschaft `contentEditable === "true"`; sie wird nur für die
 * Editor-Wurzel umgebogen. Das HTML-Attribut (und damit die Bearbeitbarkeit) bleibt unverändert;
 * ProseMirror liest die Eigenschaft nur an Kindelementen.
 */
import { Extension } from "@tiptap/core";
import { Plugin } from "@tiptap/pm/state";

export const ReactCommitShortcut = Extension.create({
  name: "reactCommitShortcut",

  addProseMirrorPlugins() {
    return [
      new Plugin({
        view: (view) => {
          Object.defineProperty(view.dom, "contentEditable", { configurable: true, get: () => "inherit" });
          return {
            destroy: () => {
              delete (view.dom as unknown as { contentEditable?: string }).contentEditable;
            },
          };
        },
      }),
    ];
  },
});
