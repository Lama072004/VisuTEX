#!/usr/bin/env node
// Fensterprüfung unter Linux: startet die gebaute App über WebKitWebDriver (W3C WebDriver) mit
// eigenem, leerem Profil und führt die Schritte aus `e2e-schritte.mjs` in der echten Oberfläche aus.
//   Bau:    npm run build && (cd src-tauri && cargo build --features tauri/custom-protocol)
//   Lauf:   node scripts/test/e2e-linux.mjs [Pfad zur App]
// Braucht WebKitWebDriver (Arch: Paket webkitgtk-6.0).
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { steps as basisSchritte } from "./e2e-schritte.mjs";
import { szenarien as szenarienHaupt } from "./e2e-szenarien.mjs";
// `E2E_ERKUNDEN=1`: lädt `e2e-erkunden.mjs` (eigene, nicht versionierte Wegwerf-Schritte zum Erkunden der Oberfläche)
const szenarien = process.env.E2E_ERKUNDEN ? (await import("./e2e-erkunden.mjs")).szenarien : szenarienHaupt;
import { createUi } from "./e2e-bedienung.mjs";

// `--nur <Teil des Namens>` führt nur passende Schritte aus (schneller beim Entwickeln)
const only = process.argv.includes("--nur") ? process.argv[process.argv.indexOf("--nur") + 1] : null;
const positional = process.argv.slice(2).filter((arg, index, all) => arg !== "--nur" && all[index - 1] !== "--nur");
// `E2E_MCP=<Datei.vtxaddon>`: zusätzlich das Add-on „MCP-Dienst“ an der echten App prüfen
const mcp = process.env.E2E_MCP ? (await import("./e2e-mcp.mjs")).mcpSchritte : [];
const teil = (process.env.E2E_TEIL ?? "").split("/").map(Number); // `E2E_TEIL=2/4`: nur dieser Teil (siehe e2e-parallel.mjs)
const selected = [...basisSchritte, ...szenarien, ...mcp].filter((step) => !only || only.split("|").some((part) => step.name.toLowerCase().includes(part.trim().toLowerCase())));

const steps = teil.length === 2 ? selected.filter((_, index) => Math.floor((index * teil[1]) / selected.length) === teil[0] - 1) : selected;
const suffix = teil.length === 2 ? `-${teil[0]}` : "";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const target = process.env.CARGO_TARGET_DIR ?? join(homedir(), ".cache/visutex-target/app");
const app = positional[0] ?? join(target, "debug/visutex");
if (!existsSync(app)) {
  console.error(`App fehlt: ${app}`);
  process.exit(2);
}

// Eigenes Profil: die Einstellungen und Sicherungen des Nutzers bleiben unberührt
const profile = mkdtempSync(join(tmpdir(), "visutex-e2e-"));
const env = {
  ...process.env,
  XDG_DATA_HOME: join(profile, "data"),
  XDG_CONFIG_HOME: join(profile, "config"),
  XDG_CACHE_HOME: join(profile, "cache"),
  TAURI_AUTOMATION: "true",
  TAURI_WEBVIEW_AUTOMATION: "true",
  // kein Single-Instance: sonst übernähme eine laufende App des Nutzers
  DBUS_SESSION_BUS_ADDRESS: "disabled:",
};
const port = 4445 + (teil.length === 2 ? teil[0] : 0);
const driver = spawn("WebKitWebDriver", [`--port=${port}`], { env, stdio: ["ignore", "ignore", "pipe"] });
let driverLog = "";
driver.stderr.on("data", (chunk) => (driverLog += chunk));

const base = `http://127.0.0.1:${port}`;
async function call(method, path, body) {
  const response = await fetch(base + path, { method, headers: { "content-type": "application/json" }, body: body ? JSON.stringify(body) : undefined, signal: AbortSignal.timeout(path.endsWith("/execute/async") ? 130000 : 20000) }).catch((error) => { throw new Error(`${method} ${path.replace(/\/session\/[^/]+/, "")}: ${error.message}`); });
  const data = await response.json();
  if (!response.ok) throw new Error(data.value?.message ?? response.statusText);
  return data.value;
}
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let session = null;
let failed = 0;
const report = [`Fensterprüfung ${new Date().toISOString()} · ${app}`];
try {
  for (let attempt = 0; attempt < 50; attempt += 1) {
    if (await call("GET", "/status").catch(() => null)) break;
    await wait(200);
  }
  const created = await call("POST", "/session", {
    capabilities: { alwaysMatch: { "webkitgtk:browserOptions": { binary: app, args: ["--automation"] } } },
  });
  session = created.sessionId;
  const at = `/session/${session}`;
  await call("POST", `${at}/timeouts`, { script: 120000 });
  /** Führt `body` (async, Rückgabewert) in der Oberfläche aus. */
  const run = (body) =>
    call("POST", `${at}/execute/async`, {
      script: `const done = arguments[arguments.length - 1];
        window.nap = (ms) => new Promise((r) => setTimeout(r, ms));
        (async () => { ${body} })().then((value) => done({ ok: true, value }), (error) => done({ ok: false, error: String(error && error.message || error) }));`,
      args: [],
    }).then((result) => {
      if (!result.ok) throw new Error(result.error);
      return result.value;
    });
  const screenshot = async (name) => {
    const data = await call("GET", `${at}/screenshot`);
    mkdirSync(join(root, "artifacts/screenshots"), { recursive: true });
    writeFileSync(join(root, "artifacts/screenshots", `${name}.png`), Buffer.from(data, "base64"));
  };
  /** Fenster der App (jedes Dokument hat sein eigenes). */
  const windows = () => call("GET", `${at}/window/handles`);
  const current = () => call("GET", `${at}/window`);
  const switchTo = (handle) => call("POST", `${at}/window`, { handle });
  /**
   * Schließt das aktuelle Fenster über WebDriver (danach mit `switchTo` in ein anderes wechseln). Das Fenster
   * bleibt dabei im Fensterverzeichnis der App stehen; darum Fenster über ihr Dokument suchen (`ui.windowFor`).
   * (Schließt die App selbst per `destroy`, verliert WebKitWebDriver die Sitzung.)
   */
  const closeWindow = () => call("DELETE", `${at}/window`);
  await wait(3000);
  // breites Fenster: das Menüband zeigt alle Gruppen offen (in schmalen Fenstern klappen sie ein)
  await call("POST", `${at}/window/rect`, { width: Number(process.env.E2E_BREITE ?? 1700), height: 1000 }).catch(() => undefined);
  await wait(500);
  await run(`for (let i = 0; i < 150 && !document.querySelector(".ProseMirror"); i++) await nap(200);`);
  const href = await run(`return location.href;`);
  if (!href.startsWith("tauri://") && !href.startsWith("http://tauri.localhost")) {
    throw new Error(`Die App zeigt „${href}“ statt der Oberfläche: sie wurde ohne eingebettete Oberfläche gebaut. Neu bauen: npm run build && (cd src-tauri && cargo build --features tauri/custom-protocol) – nach jedem cargo test nötig.`);
  }
  // Update-Suche aus: sonst legt sich „Update verfügbar“ über das Fenster, sobald es ein neueres Release gibt
  await run(`localStorage.setItem("visutex-prefs", JSON.stringify({ ...JSON.parse(localStorage.getItem("visutex-prefs") ?? "{}"), checkUpdates: false })); setTimeout(() => location.reload(), 50);`);
  await wait(1500);
  await run(`for (let i = 0; i < 150 && !document.querySelector(".ProseMirror"); i++) await nap(200); await nap(800);`);
  const ui = createUi({ call, at, run, screenshot, wait, profile });
  for (const step of steps) {
    try {
      // Zeitgrenze je Schritt: ein hängender Schritt darf nicht die ganze Prüfung blockieren
      let timer;
      const limit = new Promise((_, reject) => { timer = setTimeout(() => reject(new Error(`Zeitgrenze (${Number(process.env.E2E_LIMIT ?? 120)} s) überschritten`)), Number(process.env.E2E_LIMIT ?? 120) * 1000); });
      const detail = await Promise.race([step.run({ run, screenshot, wait, profile, windows, current, switchTo, closeWindow, ui }), limit]).finally(() => clearTimeout(timer));
      report.push(`ok     ${step.name}${detail ? ` – ${detail}` : ""}`);
    } catch (error) {
      failed += 1;
      report.push(`FEHLER ${step.name} – ${error.message}${process.env.E2E_STACK ? `\n${error.stack}` : ""}`);
      await screenshot(`fehler${suffix}-${failed}`).catch(() => undefined);
    }
    console.log(report.at(-1));
  }
} catch (error) {
  failed += 1;
  report.push(`FEHLER Start – ${error.message}`, driverLog.split("\n").slice(-15).join("\n"));
  console.log(report.at(-2), "\n", report.at(-1));
} finally {
  if (session) await call("DELETE", `/session/${session}`).catch(() => undefined);
  driver.kill();
}
report.push(failed ? `${failed} Schritt(e) fehlgeschlagen` : "Alle Schritte bestanden");
mkdirSync(join(root, "artifacts"), { recursive: true });
writeFileSync(join(root, `artifacts/e2e-report${suffix}.txt`), `${report.join("\n")}\n`);
console.log(report.at(-1), `· Bericht: artifacts/e2e-report${suffix}.txt`);
process.exit(failed ? 1 : 0);
