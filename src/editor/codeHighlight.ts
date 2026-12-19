/**
 * Syntaxhervorhebung in Code-Listings des Editors (reine Anzeige über Dekorationen: Dokument, Verlauf und
 * LaTeX-Export bleiben unverändert). Die Zerlegung steht in `codeTokens.ts`.
 */
import { Extension } from "@tiptap/core";
import type { Node as PMNode } from "@tiptap/pm/model";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import { tokenize } from "./codeTokens";
import type { Token } from "./codeTokens";

const key = new PluginKey<DecorationSet>("vtxCodeHighlight");

/** Unveränderte Knoten behalten ihre Zerlegung (ProseMirror-Knoten sind unveränderlich). */
const cache = new WeakMap<PMNode, { language: string; tokens: Token[] }>();

function tokensOf(node: PMNode): Token[] {
  const language = String(node.attrs.language ?? "");
  const cached = cache.get(node);
  if (cached && cached.language === language) return cached.tokens;
  const tokens = tokenize(node.textContent, language);
  cache.set(node, { language, tokens });
  return tokens;
}

function decorate(doc: PMNode): DecorationSet {
  const decorations: Decoration[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name !== "codeBlock") return true;
    // Inhalt: reiner Text, Zeichenpositionen entsprechen den Positionen im Dokument (+1 hinter dem Knotenanfang)
    for (const token of tokensOf(node)) {
      decorations.push(Decoration.inline(pos + 1 + token.from, pos + 1 + token.to, { class: `tok-${token.kind}` }));
    }
    return false;
  });
  return DecorationSet.create(doc, decorations);
}

export const CodeHighlight = Extension.create({
  name: "codeHighlight",
  addProseMirrorPlugins() {
    return [
      new Plugin<DecorationSet>({
        key,
        state: {
          init: (_config, state) => decorate(state.doc),
          apply: (transaction, previous) => (transaction.docChanged || transaction.getMeta("vtxCodeLanguage") ? decorate(transaction.doc) : previous),
        },
        props: {
          decorations: (state) => key.getState(state),
        },
      }),
    ];
  },
});
