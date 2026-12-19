// Nachprüfung R2.2 M3: Bildpfade aus dem Dokument – nur relative Pfade direkt über das Asset-Protokoll
import { test } from "node:test";
import assert from "node:assert/strict";
import { isProjectRelativePath } from "../src/projectPaths.ts";

test("relative Projektpfade werden direkt angezeigt", () => {
  for (const path of ["bilder/a.png", "a", "../abb/a.png", "./x.jpg", "Abbildungen\\b.png"]) {
    assert.equal(isProjectRelativePath(path), true, path);
  }
});

test("absolute, Netz- und file:-Pfade gehen nur über resolve_image (Rust)", () => {
  for (const path of [
    "C:\\Bilder\\a.png",
    "c:/bilder/a.png",
    "/home/nutzer/a.png",
    "\\\\rechner\\freigabe\\a.png",
    "//rechner/freigabe/a.png",
    "\\\\?\\C:\\a.png",
    "file:///C:/a.png",
    "  \\\\rechner\\a.png",
  ]) {
    assert.equal(isProjectRelativePath(path), false, path);
  }
});
