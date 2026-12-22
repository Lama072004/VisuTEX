#!/usr/bin/env node
// Prüft die Übersetzungen der Oberfläche: sammelt alle Texte aus t("…") bzw.
// translate(…, "…") in src/ und meldet je Sprache fehlende und überzählige
// Einträge in src/i18n/locales/*.json.
//
//   node scripts/i18n-check.mjs            Bericht
//   node scripts/i18n-check.mjs --json     fehlende Texte als JSON (für Übersetzer)
//   node scripts/i18n-check.mjs --strict   Exit-Code 1 bei fehlenden Texten (CI)
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const sourceDir = join(root, "src");

function walk(dir, files = []) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      if (name !== "locales") walk(path, files);
    } else if (/\.(tsx?|mjs)$/.test(name) && !name.endsWith(".d.ts")) files.push(path);
  }
  return files;
}

/** Zeichenkette ab `start` (Anführungszeichen) lesen – mit Escapes. */
function readString(text, start) {
  const quote = text[start];
  let value = "";
  for (let index = start + 1; index < text.length; index += 1) {
    const character = text[index];
    if (character === "\\") {
      const next = text[index + 1];
      value += next === "n" ? "\n" : next;
      index += 1;
    } else if (character === quote) {
      return value;
    } else if (quote === "`" && character === "$" && text[index + 1] === "{") {
      return null; // Vorlagen mit Platzhaltern werden nicht übersetzt
    } else {
      value += character;
    }
  }
  return null;
}

/** Dateien mit Tabellen übersetzbarer Texte (Befehle, Layouts, Formen …). */
const TABLE_FILES = [
  "shortcuts/shortcuts.ts",
  "slides/model.ts",
  "slides/SlideEditor.tsx",
  "sketch/SketchPad.tsx",
  "components/Ribbon.tsx",
  "editor/schema.ts",
  "components/ReviewPanel.tsx",
  "components/PdfNotesDialog.tsx",
  "latex/texErrors.ts",
  "latex/previewNotice.ts",
  "latex/settings.ts",
  "components/Backstage.tsx",
  "components/DocumentSettingsDialog.tsx",
  "editor/nodeViews.tsx",
  "math/mathCatalog.ts",
];

/** Beschriftungs-Schlüssel in Tabellen: jeder Wert ist ein Text (auch „n-te Wurzel“). */
const LABEL_KEYS = /\b(?:label|title|category):\s*"((?:[^"\\]|\\.)*)"/g;
// Schlüssel auch in camelCase (`thesisType: "Art der Arbeit"`, `headerLeft: "Kopfzeile links"`)
/**
 * Sonstige Schlüssel: Wert beginnt mit einem Großbuchstaben, danach Kleinbuchstabe oder eine Abkürzung mit
 * Leerzeichen/Bindestrich („PDF kompilieren“, „IEEE (numerisch)“) – Kennungen wie `"global"` bleiben außen vor.
 */
const TEXT_VALUES = /\b[a-z][A-Za-z]*:\s*"([A-ZÄÖÜ](?:[a-zäöüß]|[A-ZÄÖÜ]+[\s-])[^"\\]*)"/g;

export function collectKeys() {
  const keys = new Map();
  const add = (value, file) => {
    // verschachteltes `t(` (kein Text) ausschließen, „Abschnitt(e)“ aber nicht
    if (value && /[A-Za-zÄÖÜäöüß]/.test(value) && !/\bt\(/.test(value) && !keys.has(value)) {
      keys.set(value, relative(root, file).replace(/\\/g, "/"));
    }
  };
  for (const file of walk(sourceDir)) {
    const text = readFileSync(file, "utf8");
    // t("…"), translate(sprache, "…")
    for (const match of text.matchAll(/\b(?:t\(|translate\([^,]+,)\s*(["'`])/g)) {
      add(readString(text, match.index + match[0].length - 1), file);
    }
    // t(bedingung ? "A" : "B") – nur die Ergebnisse, nicht die Vergleichswerte
    for (const match of text.matchAll(/\bt\(([^()]*\?[^()]*)\)/g)) {
      for (const literal of match[1].matchAll(/[?:]\s*"((?:[^"\\]|\\.)*)"/g)) add(JSON.parse(`"${literal[1]}"`), file);
    }
    // Tabellen: label: "…", category: "…", Werte deutscher Bezeichnungen
    const relativePath = relative(sourceDir, file).replace(/\\/g, "/");
    if (TABLE_FILES.includes(relativePath)) {
      // nur Wörter (mind. 4 Buchstaben am Stück) – Listenmuster wie „a)  b)  c)“ bleiben unübersetzt
      for (const match of text.matchAll(LABEL_KEYS)) {
        if (/[A-Za-zÄÖÜäöüß]{4,}/.test(match[1])) add(JSON.parse(`"${match[1]}"`), file);
      }
      for (const match of text.matchAll(TEXT_VALUES)) add(match[1], file);
    }
    // Kurzbeschreibungen der Schaltflächen: `"kennung": "Text"`
    if (relativePath === "components/commandHints.ts") {
      for (const match of text.matchAll(/^\s*"[^"]+":\s*"((?:[^"\\]|\\.)*)"/gm)) add(JSON.parse(`"${match[1]}"`), file);
    }
    // Formel-Galerien: Vorlagen `t(String.raw`…`, "Titel")` und Symboltitel `{ "\\circ": "Grad" }`
    if (relativePath === "math/mathCatalog.ts") {
      for (const match of text.matchAll(/`,\s*"((?:[^"\\]|\\.)*)"\s*\)/g)) add(JSON.parse(`"${match[1]}"`), file);
      for (const match of text.matchAll(/"\s*:\s*"((?:[^"\\]|\\.)*)"/g)) add(JSON.parse(`"${match[1]}"`), file);
    }
  }
  // Katalog häufiger Paketbefehle (gemeinsam mit Rust): Beschriftungen und Gruppen sind übersetzbar
  const catalog = JSON.parse(readFileSync(join(sourceDir, "latex", "command-signatures.json"), "utf8"));
  const catalogFile = join(sourceDir, "latex", "command-signatures.json");
  for (const entry of catalog) {
    add(entry.label, catalogFile);
    add(entry.group, catalogFile);
    for (const arg of entry.args) add(arg.label, catalogFile);
  }
  // feste Beschriftungen, die Rust für abgeleitete Argumente erzeugt
  for (const label of ["Optionen", "Sternvariante", "Zusatz"]) add(label, catalogFile);
  return keys;
}

export function readLocale(code) {
  return new Map(Object.entries(JSON.parse(readFileSync(join(sourceDir, "i18n", "locales", `${code}.json`), "utf8"))));
}

const isMain = process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1];
if (isMain) {
  const keys = collectKeys();
  const locales = readdirSync(join(sourceDir, "i18n", "locales")).filter((name) => name.endsWith(".json")).map((name) => name.slice(0, -5));
  const report = {};
  let missingTotal = 0;
  for (const code of locales) {
    const entries = readLocale(code);
    const missing = [...keys.keys()].filter((key) => !entries.has(key));
    const unused = [...entries.keys()].filter((key) => !keys.has(key));
    // Platzhalter ({0}, {1} …) müssen in der Übersetzung genauso vorkommen wie im deutschen Text
    const placeholders = (text) => [...text.matchAll(/\{\d+\}/g)].map((match) => match[0]).sort().join(",");
    const broken = [...keys.keys()].filter((key) => entries.has(key) && placeholders(key) !== placeholders(entries.get(key)));
    missingTotal += missing.length + broken.length;
    report[code] = { missing, unused, broken };
  }
  if (process.argv.includes("--json")) {
    console.log(JSON.stringify(Object.fromEntries(Object.entries(report).map(([code, value]) => [code, value.missing])), null, 2));
  } else {
    console.log(`${keys.size} übersetzbare Texte in src/`);
    for (const [code, { missing, unused, broken }] of Object.entries(report)) {
      console.log(`  ${code}: ${missing.length} fehlen, ${unused.length} ungenutzt${broken.length ? `, ${broken.length} mit falschen Platzhaltern` : ""}`);
      for (const key of broken.slice(0, 15)) console.log(`      ! Platzhalter: ${JSON.stringify(key)}`);
      for (const key of missing.slice(0, 15)) console.log(`      – ${JSON.stringify(key)} (${keys.get(key)})`);
      if (missing.length > 15) console.log(`      … und ${missing.length - 15} weitere`);
    }
  }
  if (process.argv.includes("--strict") && missingTotal > 0) process.exit(1);
}
