#!/usr/bin/env node
// Lokaler Update-Feed für Probeläufe (kein Internet, keine Veröffentlichung).
//
//   node scripts/update-testfeed.mjs --dir <Ordner mit Installationsdateien> --version 9.9.9 [--port 8765]
//   node scripts/update-testfeed.mjs --selbsttest
//
// Der Ordner enthält die Dateien eines zweiten, lokal gebauten Builds mit höherer VISUTEX_VERSION
// (MSI, Setup.exe, einzelne EXE, AppImage, deb/rpm). Der Feed liegt im GitHub-Format unter
// http://127.0.0.1:<Port>/releases.json, die Dateien unter /dateien/<Name>; `digest` ist sha256:<hex>.
// Die zu testende App muss mit dem Feature `update-testfeed` gebaut sein (cargo build --release
// --features update-testfeed) und mit VISUTEX_UPDATE_FEED=http://127.0.0.1:<Port>/releases.json starten.
import { createServer } from "node:http";
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, basename } from "node:path";

function argument(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index >= 0 ? process.argv[index + 1] : fallback;
}

/** Releases-Liste im GitHub-Format für alle Dateien in `dir`. */
export function buildFeed(dir, version, base) {
  const assets = readdirSync(dir)
    .filter((name) => statSync(join(dir, name)).isFile())
    .map((name) => ({
      name,
      size: statSync(join(dir, name)).size,
      digest: "sha256:" + createHash("sha256").update(readFileSync(join(dir, name))).digest("hex"),
      browser_download_url: `${base}/dateien/${encodeURIComponent(name)}`,
    }));
  return [
    {
      tag_name: `v${version}`,
      draft: false,
      prerelease: /-/.test(version),
      html_url: `${base}/`,
      body: "Lokaler Testfeed (nicht veröffentlicht).",
      assets,
    },
  ];
}

export function startServer(dir, version, port) {
  const server = createServer((request, response) => {
    const address = server.address();
    const base = `http://127.0.0.1:${address.port}`;
    const url = new URL(request.url ?? "/", base);
    if (url.pathname === "/releases.json") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify(buildFeed(dir, version, base)));
    } else if (url.pathname.startsWith("/dateien/")) {
      let name = "";
      try {
        name = basename(decodeURIComponent(url.pathname.slice("/dateien/".length)));
      } catch {
        response.writeHead(400).end();
        return;
      }
      try {
        const data = readFileSync(join(dir, name));
        response.writeHead(200, { "Content-Type": "application/octet-stream", "Content-Length": data.length });
        response.end(data);
      } catch {
        response.writeHead(404).end();
      }
    } else {
      response.writeHead(200, { "Content-Type": "text/plain; charset=utf-8" }).end("VisuTeX-Testfeed\n");
    }
  });
  return new Promise((resolve) => server.listen(port, "127.0.0.1", () => resolve(server)));
}

async function selfTest() {
  const { mkdtempSync, writeFileSync, rmSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const dir = mkdtempSync(join(tmpdir(), "visutex-feed-"));
  writeFileSync(join(dir, "VisuTeX_9.9.9_x64.msi"), "msi-inhalt");
  const server = await startServer(dir, "9.9.9", 0);
  const base = `http://127.0.0.1:${server.address().port}`;
  try {
    const feed = await (await fetch(`${base}/releases.json`)).json();
    const asset = feed[0].assets[0];
    const body = Buffer.from(await (await fetch(asset.browser_download_url)).arrayBuffer());
    const digest = "sha256:" + createHash("sha256").update(body).digest("hex");
    if (feed[0].tag_name !== "v9.9.9" || asset.size !== body.length || asset.digest !== digest) {
      throw new Error("Feed stimmt nicht mit der Datei überein");
    }
    // Pfad-Ausbruch darf nichts liefern
    const escape = await fetch(`${base}/dateien/..%2F..%2Fetc%2Fpasswd`);
    if (escape.status !== 404) throw new Error("Pfad-Ausbruch nicht abgewiesen");
    console.log("Selbsttest bestanden.");
  } finally {
    server.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

if (process.argv.includes("--selbsttest")) {
  await selfTest();
} else if (import.meta.url === new URL(process.argv[1], "file:///").href || process.argv[1]?.endsWith("update-testfeed.mjs")) {
  const dir = argument("dir");
  const version = argument("version");
  if (!dir || !version) {
    console.error("Aufruf: node scripts/update-testfeed.mjs --dir <Ordner> --version <x.y.z> [--port 8765]");
    process.exit(1);
  }
  const server = await startServer(dir, version, Number(argument("port", "8765")));
  console.log(`Feed: http://127.0.0.1:${server.address().port}/releases.json  (Strg+C beendet)`);
}
