# VisuTeX – Aufbau des Codes im Detail

Diese Dokumente vertiefen den Überblick aus [`../ARCHITEKTUR.md`](../ARCHITEKTUR.md). Sie beschreiben den Stand des
Codes vom 2026-11-11 (ergänzt 2026-11-15 um K1, K2, K4, F41 Stufe 1 und R3-1; ältere Zeilenangaben können abweichen) mit Fundstellen (`datei:zeile`) und dienen als Grundlage für die Planung neuer Funktionen.
Zeilenangaben veralten mit jeder Änderung; im Zweifel nach dem Funktionsnamen suchen. Die **Laufzeit der Add-ons mit Code**
(2026-11-22: `src-tauri/src/addon_runtime/`, `core/addon_protocol.rs`, `core/addon_api.rs`, `src/addons/`) ist **ohne Zeilenangaben** in den
Abschnitten „Add-on-Laufzeit“ der drei Dokumente beschrieben; die Schnittstelle selbst steht in [`../ADDONS-PROTOKOLL.md`](../ADDONS-PROTOKOLL.md).

| Dokument | Inhalt |
|---|---|
| [`RUST_KERN.md`](RUST_KERN.md) | `src-tauri/src/core/`: Datenmodell, Export- und Import-Ablauf, Quelltreue, alle Kernmodule, Tests |
| [`TAURI_SCHICHT.md`](TAURI_SCHICHT.md) | `src-tauri/src/*.rs`: Start der App, alle Tauri-Befehle, Kompilier-Pipeline, Dateien, Add-ons, Updates, Bau und Release |
| [`FRONTEND.md`](FRONTEND.md) | `src/`: `App.tsx`, Editor (Schema, NodeViews, Paginierung), Komponenten, Folien-Editor, Skizzen, Kürzel, i18n |

Jedes Dokument endet mit einem Abschnitt „Bekannte Schwächen“. Diese Punkte sind aus dem Code gelesen, nicht durch
Testläufe bestätigt.
