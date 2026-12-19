import test from "node:test";
import assert from "node:assert/strict";
import { buildFields, changesFromFields, isBalanced, skeletonFor, summaryOf, environmentArgs, ribbonSignatures } from "../src/latex/commandForm.ts";

const signature = {
  name: "hinweis",
  kind: "command",
  source: "preamble",
  supported: true,
  args: [
    { kind: "optional", optional: true, label: "Optionen", field: "text", default: "Achtung" },
    { kind: "mandatory", optional: false, label: "Argument 2", field: "text" },
  ],
};
const span = (index, kind, present, value, plain = true, plainText = plain ? value : null) => ({ index, kind, present, outer: [0, 0], inner: [0, 0], value, plain, plainText });
const parsedOf = (spans) => ({ signature, invocation: { name: "hinweis", kind: "command", spans, trailing: [0, 0] } });

test("Klartext kommt von Rust (plainText); Frontend maskiert nie selbst", () => {
  assert.equal(isBalanced("a{b}c"), true);
  assert.equal(isBalanced("a}{b"), false);
  assert.equal(isBalanced("a\\{b"), true);
  const fields = buildFields(parsedOf([span(0, "optional", true, "a\\%b", true, "a%b"), span(1, "mandatory", true, "\\textbf{x}", false, null)]));
  assert.equal(fields[0].mode, "text");
  assert.equal(fields[0].value, "a%b");
  assert.equal(fields[1].mode, "latex");
});

test("Felder und Änderungen: unveränderte Felder erzeugen nichts", () => {
  const fields = buildFields(parsedOf([span(0, "optional", true, "Tipp"), span(1, "mandatory", true, "kurz"), { ...span(null, "mandatory", true, "extra"), index: null }]));
  assert.equal(fields.length, 2);
  assert.deepEqual(changesFromFields(fields), []);
  fields[1].value = "50% mehr \"x\"";
  assert.deepEqual(changesFromFields(fields), [{ index: 1, value: "50% mehr \"x\"", plain: true }]);
});

test("optionales Argument: entfernen, hinzufügen mit Vorgabe", () => {
  const fields = buildFields(parsedOf([span(0, "optional", true, "Tipp"), span(1, "mandatory", true, "kurz")]));
  fields[0].present = false;
  assert.deepEqual(changesFromFields(fields), [{ index: 0, value: null }]);
  const absent = buildFields(parsedOf([span(0, "optional", false, ""), span(1, "mandatory", true, "kurz")]));
  assert.equal(absent[0].value, "Achtung");
  assert.deepEqual(changesFromFields(absent), []);
  absent[0].present = true;
  assert.deepEqual(changesFromFields(absent), [{ index: 0, value: "Achtung", plain: true }]);
});

test("Stern als Schalter", () => {
  const star = { name: "x", kind: "command", source: "preamble", supported: true, args: [{ kind: "star", optional: true, label: "Sternvariante", field: "text" }, { kind: "mandatory", optional: false, label: "Text", field: "text" }] };
  const parsed = { signature: star, invocation: { name: "x", kind: "command", spans: [span(0, "star", false, ""), span(1, "mandatory", true, "a")], trailing: [0, 0] } };
  const fields = buildFields(parsed);
  assert.equal(fields[0].mode, "toggle");
  fields[0].present = true;
  assert.deepEqual(changesFromFields(fields), [{ index: 0, value: "" }]);
});

test("Nicht-ASCII-Werte bleiben unangetastet (keine Byte-Offsets im Frontend)", () => {
  const fields = buildFields(parsedOf([span(0, "optional", true, "Übung"), span(1, "mandatory", true, "Größe")]));
  assert.equal(fields[0].value, "Übung");
  fields[1].value = "Größe ändern";
  assert.deepEqual(changesFromFields(fields), [{ index: 1, value: "Größe ändern", plain: true }]);
});

test("Einfügen: Gerüst, Umgebungsargumente, Kurzfassung, Menüband-Auswahl", () => {
  assert.equal(skeletonFor(signature), "\\hinweis{}");
  assert.equal(skeletonFor({ ...signature, name: "aufgabe", kind: "environment" }), "\\begin{aufgabe}{}");
  assert.equal(environmentArgs("\\begin{aufgabe}[Ü]{7}", "aufgabe"), "[Ü]{7}");
  assert.equal(summaryOf(parsedOf([span(0, "optional", true, "Tipp"), span(1, "mandatory", true, "kurz")])), "\\hinweis: Tipp · kurz");
  const list = ribbonSignatures([signature, { ...signature, name: "a", source: "catalog" }, { ...signature, name: "b", supported: false }]);
  assert.deepEqual(list.map((entry) => entry.name), ["hinweis"]);
  const filtered = ribbonSignatures([signature, { ...signature, name: "my@helper" }, { ...signature, name: "section" }]);
  assert.deepEqual(filtered.map((entry) => entry.name), ["hinweis"]);
});

test("Dateifelder: Windows-Pfade werden zu Schrägstrichen", () => {
  const file = { ...signature, args: [{ kind: "mandatory", optional: false, label: "Datei", field: "file" }] };
  const parsed = { signature: file, invocation: { name: "hinweis", kind: "command", spans: [span(0, "mandatory", true, "a.png", false, null)], trailing: [0, 0] } };
  const fields = buildFields(parsed);
  fields[0].value = String.raw`C:\bilder\a.png`;
  assert.deepEqual(changesFromFields(fields), [{ index: 0, value: "C:/bilder/a.png" }]);
});
