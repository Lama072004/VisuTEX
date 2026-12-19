// Folien-Editor: Modell und Geometrie (Raster, Hilfslinien, Größe, Ausrichten, Ebenen).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  alignElements,
  applyMaster,
  changeLayout,
  masterDeck,
  textContent,
  cloneElements,
  createDeck,
  createElement,
  createSlide,
  distributeElements,
  groupElements,
  matchSize,
  normalizeDeck,
  ungroupElements,
  withGroups,
  reorderElements,
  resizeBox,
  slideSize,
  snapMove,
} from "../src/slides/model.ts";

const context = (patch = {}) => ({ grid: 5, guides: true, targets: [], slide: { w: 160, h: 90 }, threshold: 1.5, ...patch });

test("Layouts erzeugen Platzhalter innerhalb der Folie", () => {
  for (const aspect of ["16:9", "4:3"]) {
    const { w, h } = slideSize(aspect);
    for (const layout of ["title", "titleContent", "twoContent", "titleOnly", "section", "blank"]) {
      const slide = createSlide(layout, aspect);
      for (const element of slide.elements) {
        assert.ok(element.x >= 0 && element.y >= 0, `${layout}: ${element.x}/${element.y}`);
        assert.ok(element.x + element.w <= w + 0.01 && element.y + element.h <= h + 0.01, `${layout} ${aspect}`);
        assert.ok(element.role, `${layout}: Platzhalter ohne Rolle`);
      }
    }
  }
  assert.equal(createSlide("twoContent", "16:9").elements.filter((item) => item.role === "body").length, 2);
});

test("Verschieben rastet im Raster ein, Hilfslinien haben Vorrang", () => {
  const box = { x: 10, y: 10, w: 20, h: 10 };
  // Raster: 10 + 7.3 → 15 bzw. 20
  assert.deepEqual(snapMove(box, 7.3, 0.4, context({ guides: false })), { dx: 5, dy: 0, guides: [] });
  // Folienmitte (80): Elementmitte 10+10+59.4 = 79.4 → fängt auf 80
  const centered = snapMove(box, 59.4, 0, context());
  assert.equal(centered.dx, 60);
  assert.deepEqual(centered.guides[0], { orientation: "vertical", position: 80 });
  // Kante eines anderen Elements (x = 47) hat Vorrang vor dem Raster
  const edge = snapMove(box, 36.6, 0, context({ targets: [{ x: 47, y: 50, w: 10, h: 10 }] }));
  assert.equal(edge.dx, 37);
  // Ohne Fang: frei
  assert.deepEqual(snapMove(box, 1.234, 2.345, context({ grid: null, guides: false })), { dx: 1.23, dy: 2.35, guides: [] });
});

test("Größe ändern: Mindestgröße, Raster, Seitenverhältnis", () => {
  const start = { x: 10, y: 10, w: 40, h: 20 };
  assert.deepEqual(resizeBox(start, "e", 12, 0, { keepAspect: false, grid: 5, min: 2 }), { x: 10, y: 10, w: 50, h: 20 });
  assert.deepEqual(resizeBox(start, "w", 100, 0, { keepAspect: false, grid: null, min: 2 }), { x: 48, y: 10, w: 2, h: 20 });
  const corner = resizeBox(start, "se", 40, 0, { keepAspect: true, grid: null, min: 2 });
  assert.equal(corner.w / corner.h, 2);
  const nw = resizeBox(start, "nw", -10, -10, { keepAspect: true, grid: null, min: 2 });
  assert.equal(nw.x + nw.w, 50);
  assert.equal(nw.y + nw.h, 30);
});

test("Ausrichten, Verteilen, Ebenen, Duplizieren", () => {
  const a = createElement("shape", { x: 0, y: 0, w: 10, h: 10 });
  const b = createElement("shape", { x: 30, y: 20, w: 20, h: 10 });
  const c = createElement("shape", { x: 100, y: 40, w: 10, h: 10 });
  const ids = [a.id, b.id, c.id];
  // eine Auswahl: an der Folie
  assert.equal(alignElements([a], [a.id], "center", { w: 160, h: 90 })[0].x, 75);
  // mehrere: an der Auswahl
  const right = alignElements([a, b, c], ids, "right", { w: 160, h: 90 });
  assert.deepEqual(right.map((item) => item.x + item.w), [110, 110, 110]);
  const distributed = distributeElements([a, b, c], ids, "horizontal");
  assert.equal(distributed[1].x, 45);
  assert.deepEqual(reorderElements([a, b, c], [a.id], "front").map((item) => item.id), [b.id, c.id, a.id]);
  assert.deepEqual(reorderElements([a, b, c], [c.id], "backward").map((item) => item.id), [a.id, c.id, b.id]);
  const copies = cloneElements([a], 5);
  assert.notEqual(copies[0].id, a.id);
  assert.equal(copies[0].x, 5);
});

test("Beispieldatei und neue Präsentation sind gültig", () => {
  const fixture = JSON.parse(readFileSync(new URL("./fixtures/slides.json", import.meta.url), "utf8"));
  const deck = normalizeDeck(fixture);
  assert.equal(deck.slides.length, 3);
  assert.equal(deck.slides[1].elements.find((item) => item.id === "e8").kind, "formula");
  // fehlende Felder werden ergänzt
  assert.equal(deck.slides[0].elements[0].padding, 2);
  const fresh = createDeck();
  assert.equal(fresh.slides[0].elements.length, 2);
  assert.equal(normalizeDeck({ slides: [] }).slides.length, 1);
});

test("Gruppen: gemeinsam auswählen, ausrichten und kopieren; Sperre hält die Lage", () => {
  const box = (id, x, patch = {}) => createElement("shape", { id, x, y: 10, w: 10, h: 10, ...patch });
  let elements = groupElements([box("a", 10), box("b", 30), box("c", 60)], ["a", "b"]);
  assert.ok(elements[0].group && elements[0].group === elements[1].group && !elements[2].group);
  assert.deepEqual(withGroups(elements, ["b"]), ["a", "b"]);
  // die Gruppe wird als Ganzes ausgerichtet: Abstand zwischen a und b bleibt
  const aligned = alignElements(elements, ["a", "b"], "left", { w: 160, h: 90 });
  assert.deepEqual(aligned.map((item) => item.x), [0, 20, 60]);
  const copies = cloneElements(elements.slice(0, 2), 5);
  assert.ok(copies[0].group === copies[1].group && copies[0].group !== elements[0].group);
  assert.deepEqual(ungroupElements(elements, ["a"]).map((item) => item.group), [undefined, undefined, undefined]);
  // gesperrt: weder Ausrichten noch Größe angleichen ändern das Element
  elements = [box("a", 10), box("b", 30, { locked: true, w: 4 })];
  assert.deepEqual(alignElements(elements, ["a", "b"], "right", { w: 160, h: 90 }).map((item) => item.x), [24, 30]);
  assert.equal(matchSize(elements, ["a", "b"], "w")[1].w, 4);
  assert.equal(matchSize(elements, ["b", "a"], "w")[0].w, 4);
  assert.equal(cloneElements(elements, 0)[1].locked, undefined);
});

test("Folienmaster: Änderungen wirken auf Folien, Überschriebenes bleibt", () => {
  let deck = createDeck();
  deck.slides = [createSlide("titleContent", "16:9", deck.layouts), createSlide("titleContent", "16:9", deck.layouts)];
  // zweite Folie: Titel von Hand verschoben
  deck.slides[1].elements[0].x = 30;
  const view = masterDeck(deck);
  const layout = view.slides.find((slide) => slide.id === "layout:titleContent");
  const edited = {
    ...view,
    slides: view.slides.map((slide) =>
      slide !== layout ? slide : { ...slide, elements: [{ ...slide.elements[0], x: 12, fontSize: 40 }, slide.elements[1], createElement("shape", { id: "logo" })] },
    ),
  };
  deck = applyMaster(deck, edited);
  const master = deck.layouts.find((item) => item.id === "titleContent");
  assert.deepEqual(master.placeholders.map((item) => item.id), ["title", "body"]);
  assert.deepEqual(master.fixed.map((item) => item.id), ["logo"]);
  assert.equal(deck.slides.length, 2);
  assert.equal(deck.slides[0].elements[0].x, 12);
  assert.equal(deck.slides[0].elements[0].fontSize, 40);
  assert.equal(deck.slides[1].elements[0].x, 30, "verschoben bleibt verschoben");
  assert.equal(deck.slides[1].elements[0].fontSize, 40, "Schriftgröße war unverändert");
});

test("Layoutwechsel nimmt Inhalte nach Rolle mit", () => {
  const deck = createDeck();
  const slide = createSlide("titleContent", "16:9", deck.layouts);
  slide.elements[0].content = textContent(["Überschrift"]);
  slide.elements[1].content = textContent(["Punkt"], { list: true });
  const image = createElement("image", { id: "bild" });
  slide.elements.push(image);
  const changed = changeLayout(slide, deck.layouts.find((item) => item.id === "twoContent"));
  assert.equal(changed.layout, "twoContent");
  assert.deepEqual(changed.elements.map((element) => element.role), ["", "title", "body", "body"]);
  assert.equal(changed.elements[1].id, slide.elements[0].id);
  assert.match(JSON.stringify(changed.elements[1].content), /Überschrift/);
  assert.match(JSON.stringify(changed.elements[2].content), /Punkt/);
  assert.equal(changed.elements[1].inherit, "title");
});

test("Alte Dateien bekommen Standardlayouts, ohne die Folien zu binden", () => {
  const old = { format: "visutex-slides", version: 1, slides: [{ id: "s1", elements: [{ id: "e1", kind: "text", x: 5 }] }] };
  const deck = normalizeDeck(old);
  assert.equal(deck.version, 2);
  assert.equal(deck.layouts.length, 6);
  assert.equal(deck.slides[0].layout, "");
  assert.equal(deck.slides[0].elements[0].x, 5);
  assert.deepEqual(normalizeDeck(deck), deck);
});

test("Beamer-Folien: Titel für die Vorschau und Erhalt beim Laden", async () => {
  const { frameTitle, createFrameSlide, normalizeDeck, createDeck } = await import("../src/slides/model.ts");
  assert.equal(frameTitle("\\begin{frame}{Erste Folie}\n x\n\\end{frame}"), "Erste Folie");
  assert.equal(frameTitle("\\begin{frame}<1>[fragile]{Mit Optionen}\\end{frame}"), "Mit Optionen");
  assert.equal(frameTitle("\\begin{frame}\n\\frametitle{Später}\n\\end{frame}"), "Später");
  assert.equal(frameTitle("\\begin{frame}\\titlepage\\end{frame}"), "");
  const fresh = createFrameSlide();
  assert.ok(fresh.frame.startsWith("\\begin{frame}") && fresh.frame.endsWith("\\end{frame}") && fresh.elements.length === 0);
  const deck = createDeck();
  deck.beamer = { preamble: "\\documentclass{beamer}\n\\begin{document}\n", tail: "\\end{document}\n", sourceDir: "/tmp" };
  deck.slides = [{ ...fresh, frame: "\\begin{frame}{A}\\end{frame}", before: "\n\\section{X}\n" }];
  const loaded = normalizeDeck(JSON.parse(JSON.stringify(deck)));
  assert.equal(loaded.slides[0].frame, "\\begin{frame}{A}\\end{frame}");
  assert.equal(loaded.slides[0].before, "\n\\section{X}\n");
  assert.deepEqual(loaded.beamer, deck.beamer);
});

test("Beamer: Zeile, in der der Rahmen einer Folie im erzeugten LaTeX beginnt", async () => {
  const { frameLine, createDeck } = await import("../src/slides/model.ts");
  const deck = createDeck();
  deck.beamer = { preamble: "a\nb\n\\begin{document}\n", tail: "\\end{document}\n", sourceDir: "" };
  deck.slides = [
    { id: "1", layout: "", background: "", notes: "", hidden: false, elements: [], frame: "\\begin{frame}\nx\n\\end{frame}", before: "\n" },
    { id: "2", layout: "", background: "", notes: "", hidden: false, elements: [], frame: "\\begin{frame}\\end{frame}", before: "\n\\section{S}\n" },
    { id: "3", layout: "", background: "", notes: "", hidden: true, elements: [], frame: "\\begin{frame}\\end{frame}", before: "" },
  ];
  // Präambel: Zeilen 1–3, Leerzeile = Zeile 4 → Rahmen 1 beginnt in Zeile 5
  assert.equal(frameLine(deck, 0), 5);
  // Rahmen 1 (3 Zeilen) endet ohne Zeilenumbruch; „\n\section{S}\n“ folgt: Rahmen 2 beginnt in der Zeile danach
  const expected = ("a\nb\n\\begin{document}\n" + "\n" + "\\begin{frame}\nx\n\\end{frame}" + "\n\\section{S}\n").split("\n").length;
  assert.equal(frameLine(deck, 1), expected);
  assert.equal(frameLine(deck, 2), null, "ausgeblendet: keine Seite");
  deck.beamer = undefined;
  assert.equal(frameLine(deck, 0), null);
});
