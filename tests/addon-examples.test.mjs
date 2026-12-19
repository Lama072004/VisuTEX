// Beispiel-Add-ons mit Code (docs/addon-beispiel): SDK-Kopien, Manifeste und ein Lauf gegen den Probe-Host.
// Die Manifeste prüft zusätzlich der Rust-Test `src-tauri/tests/addon_examples.rs` mit dem echten Prüfer.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const beispiele = join(root, "docs", "addon-beispiel");
const probehost = join(beispiele, "sdk", "probehost.py");

const text = (...teile) => readFileSync(join(beispiele, ...teile), "utf8").replace(/\r\n/g, "\n");

/** Erster Python-Aufruf, der funktioniert (`python`, sonst `python3`, unter Windows `py`); `null` = keiner. */
function findePython() {
  for (const kandidat of [["python"], ["python3"], ["py", "-3"]]) {
    const lauf = spawnSync(kandidat[0], [...kandidat.slice(1), "-c", "import sys; print(sys.version_info >= (3, 8))"], { encoding: "utf8" });
    if (lauf.status === 0 && lauf.stdout.trim() === "True") return kandidat;
  }
  return null;
}

const python = findePython();
const node = spawnSync(process.execPath, ["--version"], { encoding: "utf8" }).status === 0;

function probe(ordner, optionen) {
  const lauf = spawnSync(python[0], [...python.slice(1), "-I", probehost, join(beispiele, ordner), "--json", ...optionen], {
    encoding: "utf8",
    timeout: 60_000,
  });
  assert.ok(lauf.stdout, `keine Ausgabe vom Probe-Host (stderr: ${lauf.stderr})`);
  return JSON.parse(lauf.stdout);
}

test("alle Dateien der Beispiele sind vorhanden und die SDK-Kopien stimmen mit sdk/ überein", () => {
  for (const datei of [
    "sdk/visutex_addon.py",
    "sdk/visutex-addon.mjs",
    "sdk/probehost.py",
    "sdk/README.md",
    "python-wortzaehler/addon.json",
    "python-wortzaehler/main.py",
    "python-wortzaehler/README.md",
    "node-abkuerzungen/addon.json",
    "node-abkuerzungen/main.mjs",
    "node-abkuerzungen/README.md",
    "rust-hallo/addon.json",
    "rust-hallo/Cargo.toml",
    "rust-hallo/src/main.rs",
    "rust-hallo/README.md",
  ]) {
    assert.ok(existsSync(join(beispiele, datei)), `${datei} fehlt`);
  }
  assert.equal(text("python-wortzaehler", "visutex_addon.py"), text("sdk", "visutex_addon.py"));
  assert.equal(text("node-abkuerzungen", "visutex-addon.mjs"), text("sdk", "visutex-addon.mjs"));
});

test("Manifeste: gültiges JSON, apiVersion 1.0, Plattform-Starts ohne Absolutpfade und .bat/.cmd", () => {
  for (const ordner of ["python-wortzaehler", "node-abkuerzungen", "rust-hallo"]) {
    const manifest = JSON.parse(text(ordner, "addon.json"));
    assert.equal(manifest.apiVersion, "1.0", ordner);
    assert.ok(manifest.run && manifest.commands?.length > 0, ordner);
    for (const [schluessel, start] of Object.entries(manifest.run)) {
      if (!start?.command) continue; // cwd/env/start
      assert.doesNotMatch(start.command, /^([a-z]:|\/|\\)/i, `${ordner}/${schluessel}: Absolutpfad`);
      assert.doesNotMatch(start.command, /\.(bat|cmd)$/i, `${ordner}/${schluessel}: .bat/.cmd`);
      assert.ok(!start.command.includes(".."), `${ordner}/${schluessel}: ..`);
    }
  }
});

test("Python-Beispiel läuft gegen den Probe-Host (Befehl und Ereignis)", { skip: python ? false : "python nicht im PATH" }, () => {
  const ergebnis = probe("python-wortzaehler", ["--command", "zaehlen", "--event", "documentSaved", "--setting", "mindestlaenge=1"]);
  assert.equal(ergebnis.ok, true, JSON.stringify(ergebnis.violations));
  assert.equal(ergebnis.exitCode, 0);
  assert.deepEqual(ergebnis.violations, []);
  assert.equal(ergebnis.commands[0].error, null);
  assert.ok(ergebnis.commands[0].result.words > 20);
  const dialog = ergebnis.dialogs.find((d) => d.kind === "message");
  assert.match(dialog.text, /Einleitung/);
  assert.match(dialog.text, /Summe/);
  assert.match(ergebnis.statusItems[0].text, /Wörter$/);
  // Ereignis kam an und führte zu document.get + ui.statusItem
  assert.ok(ergebnis.calls.filter((c) => c.method === "ui.statusItem").length >= 2);
});

test("Python-Beispiel: Einstellung ändert die Zählung", { skip: python ? false : "python nicht im PATH" }, () => {
  const alle = probe("python-wortzaehler", ["--command", "zaehlen"]);
  const lang = probe("python-wortzaehler", ["--command", "zaehlen", "--setting", "mindestlaenge=8"]);
  assert.ok(lang.commands[0].result.words < alle.commands[0].result.words);
});

test("Node-Beispiel läuft gegen den Probe-Host (Ersetzen, Ablehnen, Ereignis)", { skip: python && node ? false : "python oder node fehlt" }, () => {
  const ja = probe("node-abkuerzungen", ["--command", "vereinheitlichen", "--event", "compileFinished"]);
  assert.equal(ja.ok, true, JSON.stringify(ja.violations));
  assert.equal(ja.commands[0].result.changed, 2);
  assert.match(ja.document.latex, /z\.\\,B\./);
  assert.match(ja.document.latex, /d\.\\,h\./);
  assert.ok(ja.calls.some((c) => c.method === "document.editLatex" && !c.error));
  assert.ok(ja.dialogs.some((d) => d.kind === "notify" && /keine Warnungen/.test(d.text)));

  const nein = probe("node-abkuerzungen", ["--command", "vereinheitlichen", "--answer", "nein"]);
  assert.equal(nein.commands[0].result.changed, 0);
  assert.doesNotMatch(nein.document.latex, /\\,/);
});

test("Probe-Host: Ereignisse ohne Abo im Manifest werden nicht gesendet", { skip: python ? false : "python nicht im PATH" }, () => {
  const ohne = probe("python-wortzaehler", ["--event", "compileFinished"]);
  assert.deepEqual(ohne.events, [{ event: "compileFinished", sent: false }]);
  assert.ok(!ohne.calls.some((c) => c.method === "document.get"));
});
