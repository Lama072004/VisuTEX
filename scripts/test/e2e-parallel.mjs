#!/usr/bin/env node
// Fensterprüfung in mehreren Fenstern gleichzeitig (eigenes Profil und eigener Port je Teil, siehe E2E_TEIL):
//   node scripts/test/e2e-parallel.mjs [Teile]     Vorgabe 4
// Was dabei scheitert, läuft danach noch einmal allein: unter Linux gibt es nur eine gemeinsame Maus-Markierung
// („Primary“). Markiert ein anderes Fenster Text, hebt WebKitGTK die eigene Markierung auf – Strg+A, Entf löscht nichts.
// Nur was auch allein scheitert, gilt als Fehler.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../..");
const parts = Number(process.argv[2] ?? 4);
const start = (args, env) =>
  new Promise((resolve) => {
    let output = "";
    const child = spawn(process.execPath, [join(here, "e2e-linux.mjs"), ...args], { cwd: root, env: { ...process.env, ...env } });
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (chunk) => (output += chunk));
    child.on("exit", (code) => resolve({ code, output }));
  });

const results = await Promise.all(Array.from({ length: parts }, (_, index) => start([], { E2E_TEIL: `${index + 1}/${parts}` })));
const lines = results.flatMap((result) => result.output.split("\n"));
const passed = lines.filter((line) => line.startsWith("ok ")).length;
const failed = lines.filter((line) => line.startsWith("FEHLER "));
const report = [`Fensterprüfung in ${parts} Teilen: ${passed} bestanden, ${failed.length} auffällig`, ...lines.filter((line) => /^(ok|FEHLER) /.test(line))];
let bad = results.filter((result) => result.code !== 0 && !/^FEHLER (?!Start)/m.test(result.output)).length; // Start gescheitert
if (bad) report.push(...results.map((result) => result.output.slice(-600)));
for (const line of failed.filter((entry) => !entry.startsWith("FEHLER Start"))) {
  const name = line.slice("FEHLER ".length).split(" – ")[0].replace(/\|/g, " ").trim();
  const again = await start(["--nur", name]);
  report.push(`${again.code === 0 ? "allein ok" : "allein FEHLER"}  ${name}`, ...(again.code === 0 ? [] : [again.output.trim().slice(0, 1500)]));
  if (again.code !== 0) bad += 1;
}
report.push(bad ? `${bad} Schritt(e) fehlgeschlagen` : "Alle Schritte bestanden");
mkdirSync(join(root, "artifacts"), { recursive: true });
writeFileSync(join(root, "artifacts/e2e-report.txt"), `${report.join("\n")}\n`);
console.log([report[0], ...report.filter((line) => /^(FEHLER|allein)/.test(line)), report.at(-1)].join("\n"));
process.exit(bad ? 1 : 0);
