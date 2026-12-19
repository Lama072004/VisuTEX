// Vertrag zwischen Oberfläche und Rust: jeder in `src/api.ts` aufgerufene Befehl ist registriert,
// und die übergebenen Namen passen zu den Parametern (camelCase ↔ snake_case).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8").replace(/\r\n/g, "\n");
const rust = ["src-tauri/src/lib.rs", ...readdirSync(new URL("../src-tauri/src", import.meta.url), { recursive: true }).filter((name) => name.endsWith(".rs") && name !== "lib.rs").map((name) => `src-tauri/src/${name.replace(/\\/g, "/")}`)].map(read).join("\n");
const api = read("src/api.ts");

/** Teilt an Kommas der obersten Ebene (Klammern aller Art zählen mit). */
function split(text) {
  const parts = [];
  let depth = 0;
  let current = "";
  for (let i = 0; i < text.length; i += 1) {
    const c = text[i];
    if ("([{<".includes(c)) depth += 1;
    else if (")]}".includes(c) || (c === ">" && text[i - 1] !== "-" && text[i - 1] !== "=")) depth -= 1;
    if (c === "," && depth === 0) {
      parts.push(current);
      current = "";
    } else current += c;
  }
  parts.push(current);
  return parts.map((part) => part.trim()).filter(Boolean);
}

/** Text ab `from` bis zur passenden schließenden Klammer (ohne diese). */
function group(text, from, open, close) {
  let depth = 1;
  for (let i = from; i < text.length; i += 1) {
    if (text[i] === open) depth += 1;
    else if (text[i] === close && --depth === 0) return text.slice(from, i);
  }
  return "";
}

const camel = (name) => name.replace(/_([a-z])/g, (_, letter) => letter.toUpperCase());

function rustCommands() {
  const commands = new Map();
  const pattern = /#\[tauri::command[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)\s*\(/g;
  for (const match of rust.matchAll(pattern)) {
    const params = split(group(rust, match.index + match[0].length, "(", ")").replace(/\/\/[^\n]*/g, ""))
      .map((param) => param.split(":"))
      .filter(([, ...type]) => !/AppHandle|State<|Window\b|WebviewWindow|Webview\b/.test(type.join(":")))
      .map(([name, ...type]) => ({ name: camel(name.trim().replace(/^(mut )?_?/, "")), optional: type.join(":").trim().startsWith("Option<") }));
    commands.set(match[1], params);
  }
  return commands;
}

function apiCalls() {
  const calls = [];
  const pattern = /call(?:<(?:[^()]|\([^)]*\))*?>)?\("(\w+)"(?:,\s*\{)?/g;
  for (const match of api.matchAll(pattern)) {
    let keys = null;
    if (match[0].endsWith("{")) {
      const body = group(api, match.index + match[0].length, "{", "}");
      keys = body.includes("...") ? null : split(body).map((part) => part.split(":")[0].trim());
    }
    calls.push({ command: match[1], keys: match[0].endsWith("{") ? keys : api[match.index + match[0].length] === ")" ? [] : null });
  }
  return calls;
}

test("Jeder Befehl der Oberfläche existiert in Rust mit passenden Namen", () => {
  const commands = rustCommands();
  const calls = apiCalls();
  assert.ok(commands.size > 90 && calls.length > 90, `${commands.size} Befehle, ${calls.length} Aufrufe`);
  const registered = read("src-tauri/src/lib.rs");
  const problems = [];
  for (const { command, keys } of calls) {
    const params = commands.get(command);
    if (!params) {
      problems.push(`${command}: in Rust nicht gefunden`);
      continue;
    }
    if (!new RegExp(`generate_handler![\\s\\S]*\\b${command}\\b`).test(registered)) problems.push(`${command}: nicht registriert`);
    if (!keys) continue;
    for (const key of keys) if (!params.some((param) => param.name === key)) problems.push(`${command}: „${key}“ kennt Rust nicht`);
    for (const param of params) if (!param.optional && !keys.includes(param.name)) problems.push(`${command}: „${param.name}“ fehlt`);
  }
  assert.deepEqual(problems, []);
});
