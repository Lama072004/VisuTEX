# VisuTeX – Wegweiser zur Dokumentation

VisuTeX ist ein WYSIWYG-LaTeX-Editor (Tauri 2 + Rust/Tectonic + React/TypeScript/Tiptap) mit Folien-Editor und
Skizzen-Werkzeug. LaTeX-Code und visuelle Ansicht bleiben gegeneinander austauschbar.

| Frage | Datei |
|---|---|
| Was ist das Projekt, was gilt immer? | [html/brain.html](html/brain.html) |
| Wo liegt was im Code? | [html/architecture.html](html/architecture.html), [ARCHITEKTUR.md](ARCHITEKTUR.md) |
| Warum wurde etwas so entschieden? | [html/decisions.html](html/decisions.html) (`D-007`) |
| Was ist kaputt oder offen? | [html/problems.html](html/problems.html) (`P-001`), `../.claude/VISUTEX_ROADMAP.md` |
| Was wurde getestet, mit welchen Lücken? | [html/tests.html](html/tests.html) (`T-0001`) |
| Bedienung / Entwicklung / Add-ons | [BEDIENUNG.md](BEDIENUNG.md), [ENTWICKLUNG.md](ENTWICKLUNG.md), [ADDONS.md](ADDONS.md) |

**Lesen (auch für Sprachmodelle):** zuerst `brain.html`, dann gezielt per ID nachschlagen, dann die letzten Einträge in
`journal.html`. `journal.html` und `prompts.html` bleiben lokal (nicht versioniert).

**IDs:** `F-` Fakt · `D-` Entscheidung · `P-` Problem · `T-` Testlauf · `R-` Review · `J-` Journal · `PR-` Prompt.

**Neuer Eintrag:**

```bash
node scripts/doc/add-entry.mjs decisions "Titel" --status aktiv --refs P-001 --body "<p>…</p>"
```

**Alles prüfen:** `node scripts/test/run-all.mjs` (mit `--voll` auch die echten TeX-Läufe).
