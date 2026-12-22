#!/usr/bin/env node
// Alle automatischen Prüfungen (Windows und Linux). Exit-Code 1, wenn eine fehlschlägt.
//   node scripts/test/run-all.mjs            schnell: Frontend + Rust ohne Kompiliertests
//   node scripts/test/run-all.mjs --voll     zusätzlich echte TeX-Läufe (dauert Minuten)
//   node scripts/test/run-all.mjs --lint     zusätzlich Clippy (Warnungen zählen nicht als Fehler)
//   node scripts/test/run-all.mjs --fenster  zusätzlich die App bauen und die Fensterprüfung (Linux) fahren:
//                                            Bedienung mit Maus und Tastatur, alle Nutzerszenarien (dauert Minuten)
// Bericht: artifacts/test-report.txt
import { spawnSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "../..");
const windows = process.platform === "win32";
const npm = windows ? "npm.cmd" : "npm";
const env = { ...process.env };
if (process.platform === "linux") {
  // Linux baut gegen die Systembibliotheken; eigener Zielordner, weil das Projekt synchronisiert wird
  env.TECTONIC_DEP_BACKEND ??= "pkg-config";
  env.CARGO_TARGET_DIR ??= join(homedir(), ".cache/visutex-target/app");
}

const rust = join(root, "src-tauri");
const steps = [
  { name: "Typprüfung", command: npm, args: ["run", "typecheck"], cwd: root },
  { name: "Frontend-Tests", command: npm, args: ["test"], cwd: root },
  { name: "Übersetzungen", command: process.execPath, args: ["scripts/i18n-check.mjs", "--strict"], cwd: root },
  { name: "Rust-Format", command: "cargo", args: ["fmt", "--check"], cwd: rust },
  { name: "Rust-Tests", command: "cargo", args: ["test"], cwd: rust },
];
if (process.argv.includes("--voll")) {
  steps.push({ name: "Kompiliertests", command: "cargo", args: ["test", "--test", "compile_pipeline", "--", "--ignored", "--test-threads=1"], cwd: rust });
}
if (process.argv.includes("--fenster")) {
  if (process.platform !== "linux") {
    console.log("--fenster: die Fensterprüfung läuft nur unter Linux (WebKitWebDriver) – übersprungen");
  } else {
    // Nach `cargo test` ist die App ohne eingebettete Oberfläche gebaut (sucht dann den Entwicklungsserver):
    // darum immer neu bauen.
    steps.push({ name: "Oberfläche bauen", command: npm, args: ["run", "build"], cwd: root });
    steps.push({ name: "App bauen (Fenster)", command: "cargo", args: ["build", "--features", "tauri/custom-protocol"], cwd: rust });
    steps.push({ name: "Fensterprüfung", command: process.execPath, args: ["scripts/test/e2e-parallel.mjs"], cwd: root });
  }
}
if (process.argv.includes("--lint")) steps.push({ name: "Clippy", command: "cargo", args: ["clippy", "--all-targets"], cwd: rust });

const report = [`Prüflauf ${new Date().toISOString()} · ${process.platform} · node ${process.version}`];
let failed = 0;
// Shell nur für npm.cmd: ein Programmpfad mit Leerzeichen („C:\Program Files\nodejs“) zerfiele darin
for (const step of steps) {
  const started = Date.now();
  process.stdout.write(`${step.name} … `);
  const result = spawnSync(step.command, step.args, { cwd: step.cwd, env, encoding: "utf8", maxBuffer: 256 * 1024 * 1024, shell: windows && step.command === npm });
  const output = `${result.stdout ?? ""}${result.stderr ?? ""}`;
  const ok = result.status === 0;
  if (!ok) failed += 1;
  // Testzahlen aus der Ausgabe (node --test und cargo test)
  const node = output.match(/^ℹ pass (\d+)/m);
  const cargo = [...output.matchAll(/test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored/g)];
  const counts = node
    ? `${node[1]} bestanden`
    : cargo.length
      ? `${cargo.reduce((sum, m) => sum + Number(m[1]), 0)} bestanden, ${cargo.reduce((sum, m) => sum + Number(m[2]), 0)} fehlgeschlagen, ${cargo.reduce((sum, m) => sum + Number(m[3]), 0)} übersprungen`
      : "";
  const line = `${ok ? "ok    " : "FEHLER"} ${step.name} (${((Date.now() - started) / 1000).toFixed(0)} s) ${counts}`;
  console.log(line.slice(0, 6).trim(), counts);
  report.push(line);
  if (!ok) report.push(output.split("\n").slice(-60).join("\n"));
}
report.push(failed ? `${failed} Schritt(e) fehlgeschlagen` : "Alle Schritte bestanden");
mkdirSync(join(root, "artifacts"), { recursive: true });
writeFileSync(join(root, "artifacts/test-report.txt"), `${report.join("\n")}\n`, "utf8");
console.log(report.at(-1), "· Bericht: artifacts/test-report.txt");
process.exit(failed ? 1 : 0);
