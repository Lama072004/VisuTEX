//! Mini-SDK für VisuTeX-Add-ons mit Code (Rust).
//!
//! Ein Add-on mit Code ist ein eigenes Programm, das VisuTeX startet und über stdin/stdout mit
//! JSON-RPC 2.0 anspricht – **eine Nachricht je Zeile** (NDJSON). Dieses Crate enthält nur das
//! Nötigste dafür:
//!
//! - [`frame`]: Zeilen lesen mit Höchstlänge (BOM, `\r\n`, zu lange Zeilen),
//! - [`rpc`]: Nachrichten bauen und erkennen, Fehlercodes der Host-API,
//! - [`host`]: Verbindung zum Host ([`host::Host`]: Anfragen mit Zuordnung der Antworten,
//!   Benachrichtigungen, Abbrechen) und die Hauptschleife [`host::run`] mit dem Trait
//!   [`host::Addon`] für Initialisierung, Befehle, Ereignisse und Beenden.
//!
//! Beispiel:
//! ```no_run
//! use std::sync::Arc;
//! use serde_json::{json, Value};
//! use visutex_addon::host::{self, Addon, Host};
//! use visutex_addon::rpc::RpcError;
//!
//! struct Hallo;
//! impl Addon for Hallo {
//!     fn command(&self, host: &Arc<Host>, params: &Value) -> Result<Value, RpcError> {
//!         host.call("ui.notify", json!({ "text": "Hallo aus Rust!" }))?;
//!         Ok(json!({}))
//!     }
//! }
//!
//! fn main() {
//!     let _ = host::run(Arc::new(Hallo));
//! }
//! ```
//!
//! Abhängigkeit nur `serde_json`; keine Netz- oder Laufzeitabhängigkeiten.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)
)]

pub mod frame;
pub mod host;
pub mod rpc;

/// Version der Host-API, die dieses SDK spricht (`apiVersion` im Ergebnis von `initialize`).
pub const API_VERSION: &str = "1.0";

/// Feld in ein JSON-Objekt setzen; ist `ziel` kein Objekt, bleibt es unverändert (panikfrei statt
/// `wert["feld"] = …`).
pub fn setzen(ziel: &mut serde_json::Value, key: &str, wert: serde_json::Value) {
    if let Some(objekt) = ziel.as_object_mut() {
        objekt.insert(key.to_string(), wert);
    }
}
