// Export nach HTML, Markdown und EPUB: Formeln setzt KaTeX hier als MathML, alles andere macht Rust.
import type { JSONContent } from "@tiptap/core";
import { save } from "@tauri-apps/plugin-dialog";
import katex from "katex";
import { api } from "../api";
import { katexMacros } from "../latex/miniRender";
import type { DocumentSettings } from "../latex/settings";
import { getRuntime } from "../state/runtime";

export type WebFormat = "html" | "md" | "epub";

const FORMATS: Record<WebFormat, { name: string; extension: string }> = {
  html: { name: "HTML", extension: "html" },
  md: { name: "Markdown", extension: "md" },
  epub: { name: "EPUB", extension: "epub" },
};

/** LaTeX jeder Formel → MathML. */
export function mathMarkup(document: JSONContent): Record<string, string> {
  const result: Record<string, string> = {};
  const macros = katexMacros(getRuntime().macros);
  const visit = (node: JSONContent) => {
    if (node.type === "inlineMath" || node.type === "mathBlock") {
      const latex = String(node.attrs?.latex ?? "");
      if (latex && !(latex in result)) {
        const html = katex.renderToString(latex, { output: "mathml", displayMode: node.type === "mathBlock", throwOnError: false, macros: { ...macros } });
        // nur das <math>-Element (ohne die Hülle von KaTeX)
        const math = /<math[\s\S]*<\/math>/.exec(html)?.[0];
        if (math) result[latex] = math;
      }
    }
    node.content?.forEach(visit);
  };
  visit(document);
  return result;
}

export type WebExportInput = {
  format: WebFormat;
  document: JSONContent;
  settings: DocumentSettings;
  customPreamble: string | null;
  projectRoot: string | null;
  /** Vorschlag für den Dateinamen (ohne Endung) */
  name: string;
};

/** Fragt nach dem Ziel und schreibt die Datei; `null`: abgebrochen. */
export async function exportWeb(input: WebExportInput): Promise<{ path: string; warnings: string[] } | null> {
  const format = FORMATS[input.format];
  const path = await save({ defaultPath: `${input.name}.${format.extension}`, filters: [{ name: format.name, extensions: [format.extension] }] });
  if (!path) return null;
  const warnings = await api.exportWeb({
    path,
    format: input.format,
    document: input.document,
    settings: input.settings,
    customPreamble: input.customPreamble,
    projectRoot: input.projectRoot,
    math: input.format === "md" ? {} : mathMarkup(input.document),
    modified: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  });
  return { path, warnings };
}
