/**
 * Leistungsmessung der Oberfläche: liefert den gebauten Stand aus, lädt ihn in Chrome/Chromium (eigenes,
 * leeres Profil, ohne Fenster) mit gedrosselter CPU, führt `leistung-probe.js` aus und zeigt auf Wunsch,
 * welche Funktionen beim Start, Tippen und Scrollen die Zeit verbrauchen.
 *
 *   npx vite build --outDir <ordner>
 *   node scripts/leistung.mjs --dist <ordner> [--kopien 10] [--drossel 6] [--profil] [--roh <ordner>]
 *                             [--probe <datei>]   (z. B. scripts/umbruch-probe.js)
 *
 * Für lesbare Funktionsnamen mit `TAURI_ENV_DEBUG=1` bauen. Chrome-Pfad über `CHROME` wählbar.
 */
import { spawn } from "node:child_process";
import { createReadStream, existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const args = process.argv.slice(2);
const option = (name, fallback) => {
  const at = args.indexOf(`--${name}`);
  return at >= 0 ? args[at + 1] : fallback;
};
const dist = option("dist", "dist");
const copies = Number(option("kopien", "10"));
const throttle = Number(option("drossel", "6"));
const profiling = args.includes("--profil");
const dump = option("roh", ""); // Ordner für die Rohprofile (.cpuprofile)
const here = dirname(fileURLToPath(import.meta.url));

const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json", ".woff2": "font/woff2" };
const server = createServer((request, response) => {
  const path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname)).replace(/^(\.\.[/\\])+/, "");
  let file = join(dist, path);
  if (!existsSync(file) || statSync(file).isDirectory()) file = join(dist, "index.html");
  response.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream" });
  createReadStream(file).pipe(response);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

const profileDir = mkdtempSync(join(tmpdir(), "visutex-leistung-"));
const chrome = spawn(process.env.CHROME ?? "google-chrome-stable", [
  "--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profileDir}`,
  "--no-first-run", "--no-default-browser-check", "--window-size=1400,900", "about:blank",
], { stdio: "ignore" });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const cleanup = () => {
  chrome.kill();
  server.close();
  setTimeout(() => rmSync(profileDir, { recursive: true, force: true }), 500);
};

let port;
for (let i = 0; i < 100 && !port; i++) {
  await sleep(100);
  const marker = join(profileDir, "DevToolsActivePort");
  if (existsSync(marker)) port = readFileSync(marker, "utf8").split("\n")[0];
}
const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
const socket = new WebSocket(targets.find((target) => target.type === "page").webSocketDebuggerUrl);
await new Promise((resolve) => socket.addEventListener("open", resolve));
let next = 0;
const pending = new Map();
const listeners = [];
socket.addEventListener("message", ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) {
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  } else listeners.forEach((listener) => listener(message));
});
const send = (method, params = {}) =>
  new Promise((resolve, reject) => {
    const id = ++next;
    pending.set(id, (message) => (message.error ? reject(new Error(`${method}: ${message.error.message}`)) : resolve(message.result)));
    socket.send(JSON.stringify({ id, method, params }));
  });

await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setCPUThrottlingRate", { rate: throttle });

// Profile je Abschnitt: die Messung meldet Abschnittswechsel über `window.__phase(name)`
const profiles = new Map();
let current = null;
let chain = Promise.resolve();
const spent = new Map(); // je Abschnitt: Sekunden für Skript, Layout, Stil und alle Aufgaben
const metrics = async () => {
  const list = (await send("Performance.getMetrics")).metrics;
  return Object.fromEntries(list.filter((m) => /(Script|Layout|RecalcStyle|Task)Duration/.test(m.name)).map((m) => [m.name.replace("Duration", ""), m.value]));
};
let before = null;
const phase = (name) => {
  chain = chain.then(async () => {
    if (current) {
      profiles.set(current, (await send("Profiler.stop")).profile);
      const after = await metrics();
      spent.set(current, Object.entries(after).map(([key, value]) => `${key} ${Math.round((value - before[key]) * 1000)} ms`).join(", "));
    }
    current = name || null;
    if (current) {
      before = await metrics();
      await send("Profiler.start");
    }
  });
  return chain;
};
if (profiling) {
  await send("Performance.enable");
  await send("Profiler.enable");
  await send("Profiler.setSamplingInterval", { interval: 500 });
  await send("Runtime.addBinding", { name: "__phase" });
  listeners.push((message) => {
    if (message.method === "Runtime.bindingCalled") void phase(message.params.payload);
  });
  await phase("start");
}

await send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/?kopien=${copies}` });
await sleep(500);
const probe = readFileSync(option("probe", join(here, "leistung-probe.js")), "utf8");
const result = await send("Runtime.evaluate", { expression: probe, awaitPromise: true, returnByValue: true });
if (profiling) await phase("");
console.log(`Kopien ${copies}, CPU-Drosselung ${throttle}×`);
console.log(JSON.stringify(result.result.value ?? result.exceptionDetails));

for (const [name, profile] of profiles) {
  if (dump) writeFileSync(join(dump, `${name}.cpuprofile`), JSON.stringify(profile));
  const nodes = new Map(profile.nodes.map((node) => [node.id, node]));
  const parent = new Map();
  for (const node of profile.nodes) for (const child of node.children ?? []) parent.set(child, node.id);
  const self = new Map();
  const total = new Map();
  let sum = 0;
  const label = ({ callFrame }) => `${callFrame.functionName || "(anonym)"} ${callFrame.url.split("/").pop()}:${callFrame.lineNumber + 1}`;
  profile.samples.forEach((id, index) => {
    const time = (profile.timeDeltas[index] ?? 0) / 1000;
    const node = nodes.get(id);
    if (["(idle)", "(root)", "(program)"].includes(node.callFrame.functionName)) return;
    sum += time;
    self.set(label(node), (self.get(label(node)) ?? 0) + time);
    const seen = new Set();
    for (let at = id; at; at = parent.get(at)) {
      const key = label(nodes.get(at));
      if (!seen.has(key)) total.set(key, (total.get(key) ?? 0) + time);
      seen.add(key);
    }
  });
  const top = (map, count) => [...map].sort((a, b) => b[1] - a[1]).slice(0, count).map(([key, time]) => `  ${Math.round(time)} ms  ${key}`);
  console.log(`\n=== ${name}: ${Math.round(sum)} ms JavaScript; ${spent.get(name)}\n-- eigene Zeit`);
  console.log(top(self, 14).join("\n"));
  console.log("-- einschließlich Aufgerufenem (nur eigener Code)");
  console.log(top(new Map([...total].filter(([key]) => /index-|devMock|pagination/.test(key))), 30).join("\n"));
}
cleanup();
