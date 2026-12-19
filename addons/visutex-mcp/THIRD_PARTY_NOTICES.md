# Hinweise zu Drittkomponenten – Add-on „MCP-Dienst“ (visutex-mcp)

Das Programm `visutex-mcp` enthält folgende Rust-Bibliotheken (statisch gelinkt). Alle stehen unter
freien Lizenzen (MIT, Apache-2.0, Unlicense; siehe Tabelle); die Lizenztexte liegen den Quellpaketen auf crates.io bei.

| Bibliothek | Lizenz |
|---|---|
| serde_json, serde_core, itoa | MIT oder Apache-2.0 |
| zmij | MIT |
| memchr | Unlicense oder MIT |
| sha2, digest, block-buffer, crypto-common, cpufeatures | MIT oder Apache-2.0 |
| generic-array | MIT |
| typenum | MIT oder Apache-2.0 |
| cfg-if | MIT oder Apache-2.0 |
| windows-sys, windows-link (nur Windows) | MIT oder Apache-2.0 |
| libc (nur Linux) | MIT oder Apache-2.0 |

Dazu die Rust-Standardbibliothek (MIT oder Apache-2.0).
