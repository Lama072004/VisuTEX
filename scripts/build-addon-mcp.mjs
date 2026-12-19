#!/usr/bin/env node
// Baut das Add-on „MCP-Dienst“ (addons/visutex-mcp) und packt eine .vtxaddon-Datei – lokal und
// offline (nur Node-Standardbibliothek, Cargo aus dem Cache). Plan R1/R10, B.8 / MCP-1.
//
//   node scripts/build-addon-mcp.mjs                 baut für die laufende Plattform
//   node scripts/build-addon-mcp.mjs --ohne-bauen    packt nur (Programm muss schon gebaut sein)
//   node scripts/build-addon-mcp.mjs --bin <Ordner>  packt zusätzlich fertige Programme aus <Ordner>
//                                                    (Dateinamen visutex-mcp-<os>-<arch>[.exe]; für CI)
//   node scripts/build-addon-mcp.mjs --aus <Datei>   Zielpfad der .vtxaddon-Datei
//
// Ergebnis (Vorgabe): dist/visutex-mcp-<version>.vtxaddon. Im Manifest stehen nur die Plattformen,
// deren Programm im Paket liegt (VisuTeX lehnt Pakete mit fehlenden Startdateien ab).

import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateRawSync } from "node:zlib";

const wurzel = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const addonOrdner = join(wurzel, "addons", "visutex-mcp");
const args = process.argv.slice(2);
const option = (name) => {
  const index = args.indexOf(name);
  return index >= 0 ? args[index + 1] : undefined;
};

function plattform() {
  const os = { win32: "windows", linux: "linux", darwin: "macos" }[process.platform];
  const arch = { x64: "x64", arm64: "arm64" }[process.arch];
  if (!os || !arch) throw new Error(`Plattform ${process.platform}/${process.arch} wird nicht unterstützt.`);
  return `${os}-${arch}`;
}

const programmName = (schluessel) => `visutex-mcp-${schluessel}${schluessel.startsWith("windows") ? ".exe" : ""}`;

// ---------------------------------------------------------------- bauen
const eigene = plattform();
const programme = new Map(); // Plattform → Pfad
if (!args.includes("--ohne-bauen")) {
  console.log(`Baue visutex-mcp (release) für ${eigene} …`);
  execFileSync("cargo", ["build", "--release", "--manifest-path", join(addonOrdner, "Cargo.toml")], {
    stdio: "inherit",
  });
}
const gebaut = join(addonOrdner, "target", "release", process.platform === "win32" ? "visutex-mcp.exe" : "visutex-mcp");
if (existsSync(gebaut)) programme.set(eigene, gebaut);
const binOrdner = option("--bin");
if (binOrdner) {
  for (const name of readdirSync(binOrdner)) {
    const treffer = /^visutex-mcp-((?:windows|linux|macos)-(?:x64|arm64))(?:\.exe)?$/.exec(name);
    if (treffer) programme.set(treffer[1], join(binOrdner, name));
  }
}
if (programme.size === 0) {
  console.error("Kein Programm gefunden – zuerst bauen (ohne --ohne-bauen) oder --bin angeben.");
  process.exit(1);
}

// ---------------------------------------------------------------- Manifest
const manifest = JSON.parse(readFileSync(join(addonOrdner, "addon.json"), "utf8"));
for (const schluessel of Object.keys(manifest.run)) {
  if (["cwd", "env", "start"].includes(schluessel)) continue;
  if (!programme.has(schluessel)) delete manifest.run[schluessel];
}
for (const schluessel of programme.keys()) {
  manifest.run[schluessel] ??= { command: `bin/${programmName(schluessel)}`, args: ["dienst"] };
}

// ---------------------------------------------------------------- Dateien
const dateien = []; // { name, daten, ausfuehrbar }
dateien.push({ name: "addon.json", daten: Buffer.from(JSON.stringify(manifest, null, 2) + "\n", "utf8") });
for (const [schluessel, pfad] of programme) {
  dateien.push({ name: `bin/${programmName(schluessel)}`, daten: readFileSync(pfad), ausfuehrbar: true });
}
function ordnerHinzu(ordner) {
  for (const name of readdirSync(ordner)) {
    const pfad = join(ordner, name);
    if (statSync(pfad).isDirectory()) ordnerHinzu(pfad);
    else dateien.push({ name: relative(addonOrdner, pfad).split("\\").join("/"), daten: readFileSync(pfad) });
  }
}
ordnerHinzu(join(addonOrdner, "icons"));
for (const name of ["THIRD_PARTY_NOTICES.md", "README.md"]) {
  const pfad = join(addonOrdner, name);
  if (existsSync(pfad)) dateien.push({ name, daten: readFileSync(pfad) });
}

// ---------------------------------------------------------------- ZIP (Deflate, Unix-Rechte)
const crcTabelle = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
function crc32(daten) {
  let c = 0xffffffff;
  for (const byte of daten) c = crcTabelle[(c ^ byte) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function dosZeit(datum) {
  const zeit = (datum.getHours() << 11) | (datum.getMinutes() << 5) | Math.floor(datum.getSeconds() / 2);
  const tag = ((datum.getFullYear() - 1980) << 9) | ((datum.getMonth() + 1) << 5) | datum.getDate();
  return { zeit, tag };
}
function zip(eintraege) {
  const teile = [];
  const verzeichnis = [];
  let versatz = 0;
  const { zeit, tag } = dosZeit(new Date());
  for (const eintrag of eintraege) {
    const name = Buffer.from(eintrag.name, "utf8");
    const gepackt = deflateRawSync(eintrag.daten, { level: 9 });
    const crc = crc32(eintrag.daten);
    const kopf = Buffer.alloc(30);
    kopf.writeUInt32LE(0x04034b50, 0);
    kopf.writeUInt16LE(20, 4);
    kopf.writeUInt16LE(0x0800, 6); // UTF-8-Namen
    kopf.writeUInt16LE(8, 8); // Deflate
    kopf.writeUInt16LE(zeit, 10);
    kopf.writeUInt16LE(tag, 12);
    kopf.writeUInt32LE(crc, 14);
    kopf.writeUInt32LE(gepackt.length, 18);
    kopf.writeUInt32LE(eintrag.daten.length, 22);
    kopf.writeUInt16LE(name.length, 26);
    kopf.writeUInt16LE(0, 28);
    teile.push(kopf, name, gepackt);
    const modus = (eintrag.ausfuehrbar ? 0o100755 : 0o100644) >>> 0;
    const zentral = Buffer.alloc(46);
    zentral.writeUInt32LE(0x02014b50, 0);
    zentral.writeUInt16LE((3 << 8) | 20, 4); // erstellt unter Unix → Rechte gelten
    zentral.writeUInt16LE(20, 6);
    zentral.writeUInt16LE(0x0800, 8);
    zentral.writeUInt16LE(8, 10);
    zentral.writeUInt16LE(zeit, 12);
    zentral.writeUInt16LE(tag, 14);
    zentral.writeUInt32LE(crc, 16);
    zentral.writeUInt32LE(gepackt.length, 20);
    zentral.writeUInt32LE(eintrag.daten.length, 24);
    zentral.writeUInt16LE(name.length, 28);
    zentral.writeUInt32LE((modus << 16) >>> 0, 38);
    zentral.writeUInt32LE(versatz, 42);
    verzeichnis.push(zentral, name);
    versatz += kopf.length + name.length + gepackt.length;
  }
  const zentralGroesse = verzeichnis.reduce((summe, teil) => summe + teil.length, 0);
  const ende = Buffer.alloc(22);
  ende.writeUInt32LE(0x06054b50, 0);
  ende.writeUInt16LE(eintraege.length, 8);
  ende.writeUInt16LE(eintraege.length, 10);
  ende.writeUInt32LE(zentralGroesse, 12);
  ende.writeUInt32LE(versatz, 16);
  return Buffer.concat([...teile, ...verzeichnis, ende]);
}

const ziel = resolve(option("--aus") ?? join(wurzel, "dist", `visutex-mcp-${manifest.version}.vtxaddon`));
mkdirSync(dirname(ziel), { recursive: true });
writeFileSync(ziel, zip(dateien));
console.log(`Fertig: ${ziel}`);
console.log(`Plattformen: ${[...programme.keys()].join(", ")} · ${dateien.length} Dateien`);
