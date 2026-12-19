/**
 * Nur für die Entwicklung im reinen Browser (`npm run dev` ohne Tauri):
 * minimale Antworten der Rust-Commands, damit sich die Oberfläche ansehen
 * lässt. In der Desktop-App wird dieses Modul nie geladen.
 */
import type { JSONContent } from "@tiptap/core";
import { defaultDocumentSettings } from "./latex/settings";

function outline(document: JSONContent) {
  const result: Array<{ level: number; title: string; blockIndex: number }> = [];
  const labels: Array<{ label: string; kind: string; title: string }> = [];
  let words = 0;
  const text = (node: JSONContent): string => (node.text ?? "") + (node.content ?? []).map(text).join(" ");
  (document.content ?? []).forEach((block, blockIndex) => {
    if (block.type === "heading") {
      result.push({ level: Number(block.attrs?.level ?? 1), title: text(block), blockIndex });
      if (block.attrs?.label) labels.push({ label: String(block.attrs.label), kind: "heading", title: text(block) });
    }
    words += text(block).split(/\s+/).filter(Boolean).length;
  });
  return { outline: result, labels, citationKeys: [], acronyms: [], glossary: [], words, characters: words * 6, duplicateLabels: [], previewLimits: [] };
}

const mockData = [
  ["Zeit in s", "Spannung in V"],
  ["0", "0,0"],
  ["1", "3,2"],
  ["2", "4,6"],
];

/** Sehr einfacher Bereich `A1:B4` für das Beispielblatt. */
function mockRange(range?: string): string[][] {
  const match = /^([AB])(\d+)(?::([AB])(\d+))?$/i.exec(range ?? "");
  if (!match) return mockData;
  const column = (letter: string) => (letter.toUpperCase() === "A" ? 0 : 1);
  return mockData.slice(Number(match[2]) - 1, Number(match[4] ?? match[2])).map((row) => row.slice(column(match[1]), column(match[3] ?? match[1]) + 1));
}

export async function mockInvoke(command: string, args: Record<string, unknown> = {}): Promise<unknown> {
  switch (command) {
    case "app_info":
      return { version: "dev", bundle: { kind: "online", embeddedPath: null, fileCount: null }, availableFonts: ["Latin Modern Roman", "Arial", "Times New Roman", "Georgia"] };
    case "templates_list":
      return [
        { id: "leer-bericht", name: "Leerer Bericht", description: "KOMA-Bericht (scrreprt) mit Kapiteln, A4", source: "builtin" },
        { id: "demo", name: "Volltest-Dokument", description: "Alle Knotentypen (Entwicklung)", source: "builtin" },
      ];
    case "new_project": {
      const demo = args.template === "demo" || args.template === null;
      let document: JSONContent = demo
        ? ((await import("../tests/fixtures/full-document.json")).default as JSONContent)
        : { type: "doc", content: [{ type: "heading", attrs: { level: 1 }, content: [{ type: "text", text: "Einleitung" }] }, { type: "paragraph" }] };
      // Leistungsmessung: `?kopien=10` hängt das Testdokument so oft aneinander (≈ 19 Seiten je Kopie)
      const copies = Number(new URLSearchParams(window.location.search).get("kopien") ?? "1");
      if (demo && copies > 1) {
        const blocks = document.content ?? [];
        document = { ...document, content: Array.from({ length: copies }, () => blocks).flat() };
      }
      return {
        project: { format: "visutex-project", version: 2, settings: { ...defaultDocumentSettings, bibliography: { ...defaultDocumentSettings.bibliography, file: "literatur.bib" }, headerFooter: { ...defaultDocumentSettings.headerFooter, enabled: true } }, document, customPreamble: null, lastMode: "visual", code: null },
        root: "/mock",
        path: null,
        kind: "visutex",
        warnings: [],
        missingFiles: [],
        stamp: null,
        temporary: true,
        includedFiles: [],
      };
    }
    case "analyze_document":
      return outline(args.document as JSONContent);
    case "export_document":
      return {
        latex: "% Im Browser-Modus steht der Rust-Kern nicht zur Verfügung.\n\\documentclass{scrreprt}\n\\begin{document}\n\\end{document}\n",
        preamble: "",
        generatedPreamble: "",
        body: "",
        assets: [],
        warnings: [],
        missingPackages: [],
        blockLines: [],
        blockLinesLocated: false,
      };
    case "cursor_to_code": {
      const lines = (args.blockLines as Array<[number, number]>) ?? [];
      return { line: lines[args.block as number]?.[0] || 1, column: 1, quality: "block" };
    }
    case "cursor_to_block":
      return null;
    case "addons_list":
    case "preamble_macros":
    case "command_signatures":
      return [];
    case "parse_invocation":
      return null;
    case "replace_args":
      return args.latex ?? "";
    case "patch_block_source":
      return { block: null, patched: false };
    case "render_latex_previews":
      return ((args.blocks as string[]) ?? []).map(() => ({ image: null, error: "Vorschau nur in der Desktop-App" }));
    case "resolve_image":
      return { file: null, relative: null, dataUrl: null, kind: "missing" };
    case "sketch_to_latex":
      return { code: "% Skizze (nur in der Desktop-App)", environment: "tikzpicture" };
    case "sketch_from_code":
    case "chart_from_code":
      return null;
    case "chart_to_latex":
      return `% VisuTeX-Diagramm: ${JSON.stringify(args.chart)}\n% Diagramm (nur in der Desktop-App)`;
    case "spell_check":
      return {
        available: true,
        blocks: (args.texts as string[]).map((text) =>
          [...text.matchAll(/Huas|Feler|Vorrausetzung/g)].map((match) => ({ from: match.index, to: match.index + match[0].length, word: match[0] })),
        ),
      };
    case "spell_suggest":
      return ["Haus", "Hase"];
    case "spell_add_word":
      return null;
    case "bib_report":
      return {
        entries: [
          { key: "knuth1984", entryType: "book", author: "Donald E. Knuth", year: "1984", title: "The TeXbook", container: "Addison-Wesley", cited: true, missing: [], duplicates: [] },
          { key: "lamport1994", entryType: "book", author: "Leslie Lamport", year: "1994", title: "LaTeX: A Document Preparation System", container: "", cited: false, missing: ["publisher"], duplicates: [] },
        ],
        unknown: ["fehlt2020"],
      };
    case "bib_search": {
      const all = [
        { key: "knuth1984", author: "Donald E. Knuth", year: "1984", title: "The TeXbook", entryType: "book" },
        { key: "lamport1994", author: "Leslie Lamport", year: "1994", title: "LaTeX: A Document Preparation System", entryType: "book" },
      ];
      const query = String(args.query ?? "").toLowerCase();
      return all.filter((hit) => `${hit.key} ${hit.author} ${hit.title}`.toLowerCase().includes(query));
    }
    // Verknüpfte Daten: Beispielblatt
    case "data_link_file":
      return "Daten/messung.csv";
    case "data_inspect":
      return { sheets: [{ name: "Messung", top: 0, left: 0, rows: mockData.length, columns: 2, preview: mockData }], warnings: [], hasOrigin: false };
    case "data_extract":
      return { rows: mockRange((args.link as { range?: string }).range), fingerprint: "0123456789ab", warnings: [] };
    case "data_links_status":
      return (args.links as unknown[]).map(() => ({ state: "ok", message: "", originNewer: false }));
    case "chart_parse_table":
      return String(args.text ?? "")
        .split(/\r?\n/)
        .filter((line) => line.trim())
        .map((line) => line.split(line.includes("\t") ? "\t" : ";").map((cell) => cell.trim()));
    case "allow_project_dir":
    case "window_report":
    case "window_focus":
    case "windows_side_by_side":
      return null;
    case "open_documents":
      return "here";
    case "windows_list":
      return [];
    case "startup_files":
      return { documents: [], addons: [], newDocument: null };
    case "addons_inspect": {
      // Beispiel-Vorschau eines Add-ons mit Code (nur für die Oberfläche im Browser)
      const manifest = { id: "beispiel", name: "Beispiel mit Code", version: "1.0.0", author: "Erika Muster", description: "Zählt Wörter.", texFiles: [], preamble: [], snippets: [], ribbon: [], templates: [] };
      return {
        manifest,
        icons: {},
        fileCount: 4,
        size: 20480,
        installedVersion: null,
        installedBuiltin: false,
        inPlace: false,
        code: {
          apiVersion: "1.0",
          start: "onActivate",
          cwd: "data",
          platforms: ["linux", "windows"],
          thisPlatform: true,
          command: "python3 -u <Add-on-Ordner>/main.py",
          requires: [{ name: "Python 3", command: "python3", hint: "https://www.python.org", found: false }],
          commands: [{ id: "zaehlen", title: "Wörter zählen", group: "Text" }],
          events: ["documentSaved"],
          settings: [],
          executables: ["main.py"],
          changes: null,
        },
      };
    }
    case "addons_install":
      return { id: "beispiel", name: "Beispiel mit Code", version: "1.0.0", author: "", description: "", texFiles: [], preamble: [], snippets: [], ribbon: [], templates: [] };
    case "addons_runtime_status":
      return [];
    case "addons_log":
      return [];
    case "addons_set_code_enabled":
    case "addons_remove_with_data":
    case "addons_restart":
    case "addon_respond":
    case "addon_cancel":
    case "addon_host_ready":
    case "addon_emit_event":
    case "addons_set_app_prefs":
    case "addon_status_click":
    case "addon_window_view":
    case "addons_run_command":
    case "addons_stop":
    case "addons_set_dev_mode":
    case "addons_open_data_folder":
    case "addons_open_log_folder":
      return null;
    case "addons_dynamic_commands":
      return [];
    case "addons_cancel_command":
      return false;
    case "addon_ui_items":
      return [];
    case "addons_settings_get":
      return { schema: [], values: {} };
    case "addons_settings_set":
      return {};
    case "sketch_catalog":
      return { pxPerCm: 85, categories: [], symbols: [], arrowTips: ["Stealth", "Latex"], lineWidths: ["thin", "thick"], dashPatterns: ["dashed", "dotted"], fontSizes: ["small", "large"] };
    case "slides_to_latex":
      return { latex: "% Beamer-Export nur in der Desktop-App", assets: [], warnings: [] };
    default:
      throw new Error(`„${command}“ ist nur in der Desktop-App verfügbar.`);
  }
}
