// Dokumentinhalt als Daten für Rust (Sicherung, Analyse, Export) – sparsam: nur Geändertes neu umwandeln.
import type { Editor, JSONContent } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";

/** Vorschaubilder (SVG als data-URL) entfernen – Rust braucht sie nicht, sie würden jeden Aufruf aufblähen. */
export function stripPreviews(node: JSONContent): JSONContent {
  const copy: JSONContent = { ...node };
  if (copy.type === "tikzBlock" && copy.attrs) copy.attrs = { ...copy.attrs, preview: "", previewCode: "" };
  if (copy.content) copy.content = copy.content.map(stripPreviews);
  return copy;
}

// ProseMirror-Knoten sind unveränderlich: nach einer Änderung bleiben alle anderen Blöcke dieselben Objekte.
const blocks = new WeakMap<PMNode, JSONContent>();

/**
 * Wie `stripPreviews(editor.getJSON())`, merkt sich aber jeden obersten Block. Bei langen Dokumenten spart das
 * nach jeder Tipp-Pause mehrere vollständige Umwandlungen. **Das Ergebnis nicht verändern.**
 */
export function documentJson(editor: Pick<Editor, "state">): JSONContent {
  const doc = editor.state.doc;
  const content: JSONContent[] = [];
  doc.forEach((node) => {
    let json = blocks.get(node);
    if (!json) {
      json = stripPreviews(node.toJSON() as JSONContent);
      blocks.set(node, json);
    }
    content.push(json);
  });
  const attrs = Object.keys(doc.attrs).length ? { attrs: { ...doc.attrs } } : {};
  return { type: doc.type.name, ...attrs, ...(content.length ? { content } : {}) };
}
