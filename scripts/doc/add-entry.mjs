#!/usr/bin/env node
// Schreibt einen Eintrag in das Projekt-Gedächtnis (docs/html), siehe docs/README.md.
// Aufruf: node scripts/doc/add-entry.mjs <art> "<Titel>" [--status s] [--refs a,b] [--body "<html>" | --body-file datei]
// Arten: journal, prompts, decisions, problems, tests, reviews
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const PREFIX = { journal: ["J", 4], prompts: ["PR", 4], decisions: ["D", 3], problems: ["P", 3], tests: ["T", 4], reviews: ["R", 3] };
const MARKER = "<!-- ENTRIES-END -->";

const [kind, title, ...rest] = process.argv.slice(2);
const option = (name, fallback = "") => {
  const at = rest.indexOf(`--${name}`);
  return at >= 0 ? (rest[at + 1] ?? fallback) : fallback;
};
if (!PREFIX[kind] || !title) {
  console.error(`Aufruf: add-entry.mjs <${Object.keys(PREFIX).join("|")}> "<Titel>" [--status s] [--refs a,b] [--body html | --body-file datei]`);
  process.exit(2);
}

const file = join(dirname(fileURLToPath(import.meta.url)), "../../docs/html", `${kind}.html`);
if (!existsSync(file)) {
  console.error(`Fehlt: ${file}`);
  process.exit(1);
}
const html = readFileSync(file, "utf8");
if (!html.includes(MARKER)) {
  console.error(`Marke ${MARKER} fehlt in ${file}`);
  process.exit(1);
}

const escape = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const [prefix, width] = PREFIX[kind];
const numbers = [...html.matchAll(new RegExp(`<article id="${prefix}-(\\d+)"`, "g"))].map((match) => Number(match[1]));
const id = `${prefix}-${String(Math.max(0, ...numbers) + 1).padStart(width, "0")}`;

// Ortszeit mit Zeitzone, auf die Sekunde (ISO 8601)
const now = new Date();
const pad = (value) => String(Math.trunc(Math.abs(value))).padStart(2, "0");
const offset = -now.getTimezoneOffset();
const time = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}${offset >= 0 ? "+" : "-"}${pad(offset / 60)}:${pad(offset % 60)}`;

const bodyFile = option("body-file");
const body = bodyFile ? readFileSync(bodyFile, "utf8").trim() : option("body");
const entry = `<article id="${id}" class="entry ${kind}" data-type="${kind}" data-status="${escape(option("status", "offen"))}" data-time="${time}" data-refs="${escape(option("refs"))}">
  <h3>${id} · ${escape(title)}</h3>
  <time datetime="${time}">${time.replace("T", " ")}</time>
  ${body}
</article>
${MARKER}`;
// Funktion als Ersatz: „$“ im Text bleibt wörtlich
writeFileSync(file, html.replace(MARKER, () => entry), "utf8");
console.log(id);
