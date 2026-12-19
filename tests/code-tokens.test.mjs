// Syntaxhervorhebung für Code-Listings (src/editor/codeTokens.ts)
import { test } from "node:test";
import assert from "node:assert/strict";
import { languageName, tokenize } from "../src/editor/codeTokens.ts";

const show = (text, language) => tokenize(text, language).map((t) => `${t.kind}:${text.slice(t.from, t.to)}`);

test("Python: Schlüsselwörter, Zeichenketten, Kommentare, Zahlen", () => {
  assert.deepEqual(show('def f(x): # Gruß\n    return "a#b" + 3.5', "python"), [
    "keyword:def", "comment:# Gruß", "keyword:return", 'string:"a#b"', "number:3.5",
  ]);
});

test("Python: dreifache Zeichenketten über mehrere Zeilen, Escape in Zeichenketten", () => {
  assert.deepEqual(show('"""a\nb""" "x\\"y"', "python"), ['string:"""a\nb"""', 'string:"x\\"y"']);
});

test("C: Präprozessor, Blockkommentar, Typen", () => {
  const out = show('#include <stdio.h>\nint main() { /* x */ return 0x1F; }', "c");
  assert.deepEqual(out, ["meta:#include <stdio.h>", "type:int", "comment:/* x */", "keyword:return", "number:0x1F"]);
});

test("Sprachnamen aus lstlisting werden erkannt", () => {
  assert.equal(languageName("C++"), "c++");
  assert.equal(languageName("Python"), "python");
  assert.equal(languageName("TeX"), "tex");
  assert.equal(languageName("cobol"), null);
  assert.equal(languageName(""), null);
  assert.deepEqual(tokenize("x = 1", "cobol"), []);
});

test("SQL ignoriert Groß-/Kleinschreibung, Zeilenkommentar --", () => {
  assert.deepEqual(show("SELECT name FROM t -- alle\nWHERE id = 7", "sql"), ["keyword:SELECT", "keyword:FROM", "comment:-- alle", "keyword:WHERE", "number:7"]);
});

test("Bash: Variablen und Kommentare", () => {
  assert.deepEqual(show('echo "$HOME" $x # fertig', "bash"), ["keyword:echo", 'string:"$HOME"', "variable:$x", "comment:# fertig"]);
});

test("MATLAB: Transponieren ist keine Zeichenkette", () => {
  assert.deepEqual(show("a = b' + 'text'; % c", "matlab"), ["string:'text'", "comment:% c"]);
});

test("TeX: Befehle und Kommentare", () => {
  assert.deepEqual(show("\\section{A} % x", "tex"), ["keyword:\\section", "comment:% x"]);
});

test("HTML: Tags, Attribute, Werte, Kommentare", () => {
  assert.deepEqual(show('<a href="x">t</a><!-- c -->', "html"), ["tag:<a", "attribute:href", 'string:"x"', "tag:>", "tag:</a", "tag:>", "comment:<!-- c -->"]);
});

test("Positionen liegen im Text, nichts überlappt, auch bei kaputter Eingabe", () => {
  for (const language of ["python", "c++", "html", "bash", "sql", "matlab", "tex", "vhdl", "javascript"]) {
    for (const text of ['"offen', "/* offen", "<a href=", "'", "\\", "$", "0x", "1e+", "`mehr\nzeilen"]) {
      let end = 0;
      for (const token of tokenize(text, language)) {
        assert.ok(token.from >= end && token.to > token.from && token.to <= text.length, `${language}: ${JSON.stringify(text)}`);
        end = token.to;
      }
    }
  }
});
