//! Laufzeit für Add-ons mit Code (Plan R1, Abschnitt A.6): Prozessführung und Protokolldatei.
//!
//! - [`process`]: Aufsichts-Thread, Prozess starten (ohne Shell), Leser/Schreiber, Beenden des ganzen
//!   Prozessbaums (AD-3).
//! - [`log`]: Protokolldatei je Add-on mit Rotation (AD-3).
//!
//! - [`supervisor`]: Zustandsautomat je Add-on, `initialize`/`shutdown`, Neustart-, Hänge- und
//!   Rate-Regel, Ereignisverteilung (AD-4); [`dispatch`]: Trait `HostDispatch` für die Host-API;
//!   [`app`]: Anbindung an Tauri (ein Supervisor je App, Autostart, App-Ende, Befehle, `addon-status`).
//! - [`bridge`]: Fenster-Brücke für die Dokument-Methoden (AD-7).
//! - [`host`]: Host-API (`HostDispatch` der App: Dokument, Kompilieren, Projekt, Oberfläche,
//!   Einstellungen; Ereignisse aus dem Fenster), mit [`project`] und [`settings`] (AD-9/AD-10).
//!
//! Das Modul ist **panikfrei** aufgebaut (Release: `panic = "abort"` → eine Panik wäre ein App-Absturz):
//! `unwrap`, `expect` und Indizierung sind per Clippy verboten (Tests dürfen sie mit `allow` nutzen).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

pub mod app;
pub mod bridge;
pub mod dispatch;
pub mod host;
pub mod log;
pub mod process;
pub mod project;
pub mod settings;
pub mod supervisor;
