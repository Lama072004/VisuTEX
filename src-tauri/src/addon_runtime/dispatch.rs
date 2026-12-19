//! Weiterleitung eingehender Add-on-Anfragen an die Host-API (Plan R1, A.4; Aufgabe AD-4).
//!
//! Der Supervisor ([`super::supervisor`]) liest Anfragen des Add-ons, prüft sie mit
//! `core::addon_protocol::validate_incoming` und beantwortet die eingebauten Methoden selbst
//! (`ping`, `$/log`, `app.info`, `window.list` über [`WindowList`]). Alles andere geht an ein
//! [`HostDispatch`]:
//!
//! - AD-7 liefert die Dokument-/Auswahl-Methoden (`bridge::handle_document_method`),
//! - AD-10 Projekt, Oberfläche und Einstellungen.
//!
//! Bis dahin antwortet [`Unavailable`] mit `Unsupported` (bekannte Methode, hier noch nicht verfügbar).
//! Jede Anfrage bekommt einen **eigenen** Thread (höchstens [`MAX_OPEN_REQUESTS`] je Add-on, darüber
//! `Busy`) – eine Fenster-Anfrage, die bis zu 15 s wartet, hält so weder den Leser des Add-ons noch
//! andere Anfragen auf. Geantwortet wird über [`ReplySender`] (genau einmal; Verwerfen ohne Antwort
//! liefert `InternalError`). Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::supervisor::AddonDefinition;
use crate::core::addon_protocol::{ErrorCode, Id, RpcError, WindowInfo};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// Höchstzahl gleichzeitig offener Add-on → Host-Anfragen je Add-on (A.4.1: darüber `Busy`).
pub const MAX_OPEN_REQUESTS: usize = 64;

/// Wer fragt.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestContext {
    /// ID des Add-ons.
    pub addon_id: String,
    /// Anzeigename (für Hinweise/Dialoge im Fenster).
    pub addon_name: String,
    /// ID der Anfrage, wie das Add-on sie vergeben hat (für `$/cancelRequest`).
    pub request_id: Id,
    /// Lauf des Add-ons (zählt bei jedem Start hoch): Anfrage-IDs beginnen bei jedem Start neu, ein
    /// Abbruch darf nie eine Anfrage eines früheren Laufs treffen (Review 2, N1).
    pub generation: u64,
    /// Beschreibung des laufenden Add-ons (Manifest mit Einstellungs-Schema, Ordner, Symbol).
    pub addon: Arc<AddonDefinition>,
}

impl RequestContext {
    /// Schlüssel der Anfrage für Abbruch und Herkunft: Lauf + ID des Add-ons ([`origin_key`]).
    pub fn origin_key(&self) -> Id {
        origin_key(self.generation, &self.request_id)
    }
}

/// Anfrage-ID eines Add-ons samt Lauf als eindeutiger Schlüssel (`g<Lauf>:<ID>`).
pub fn origin_key(generation: u64, request_id: &Id) -> Id {
    match request_id {
        Id::Num(number) => Id::Str(format!("g{generation}:{number}")),
        Id::Str(text) => Id::Str(format!("g{generation}:s{text}")),
    }
}

/// Eine eingehende Anfrage (geprüft: Methode bekannt, Richtung, Parameter, `initialized`).
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub method: String,
    pub params: Value,
}

/// Rückruf, der die Antwort zustellt.
type ReplyFn = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;

/// Rückkanal für genau eine Antwort. Wird er ohne Antwort verworfen, erhält das Add-on
/// `InternalError` („keine Antwort“) – keine Anfrage bleibt für immer offen.
pub struct ReplySender {
    inner: Mutex<Option<ReplyFn>>,
}

impl std::fmt::Debug for ReplySender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReplySender")
    }
}

impl ReplySender {
    /// Rückkanal aus einer Funktion (der Supervisor reiht damit die Antwort in die Warteschlange zum
    /// Add-on ein; Tests sammeln sie).
    pub fn new(send: impl FnOnce(Result<Value, RpcError>) + Send + 'static) -> Self {
        Self {
            inner: Mutex::new(Some(Box::new(send))),
        }
    }

    fn take(&self) -> Option<ReplyFn> {
        match self.inner.lock() {
            Ok(mut guard) => guard.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        }
    }

    /// Antwort senden (Ergebnis oder Fehler). Weitere Aufrufe sind wirkungslos.
    pub fn send(&self, result: Result<Value, RpcError>) {
        if let Some(send) = self.take() {
            send(result);
        }
    }

    pub fn ok(&self, value: Value) {
        self.send(Ok(value));
    }

    pub fn error(&self, error: RpcError) {
        self.send(Err(error));
    }
}

impl Drop for ReplySender {
    fn drop(&mut self) {
        if let Some(send) = self.take() {
            send(Err(RpcError::new(
                ErrorCode::InternalError,
                "Der Host hat die Anfrage nicht beantwortet.",
            )));
        }
    }
}

/// Fensterliste für `window.list` und `initialize` (in der App aus `fenster::Registry`).
pub trait WindowList: Send + Sync {
    fn windows(&self) -> Vec<WindowInfo>;
}

/// Keine Fenster (Tests, App ohne Fenster).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoWindows;

impl WindowList for NoWindows {
    fn windows(&self) -> Vec<WindowInfo> {
        Vec::new()
    }
}

/// Host-API jenseits der eingebauten Methoden. Die Aufrufe kommen auf einem eigenen Thread je Anfrage
/// und dürfen blockieren (Fristen liegen beim Implementierer, z. B. 15 s für Fenster-Anfragen).
pub trait HostDispatch: Send + Sync {
    /// Anfrage ausführen und über `reply` beantworten. Vorgabe: `Unsupported`.
    fn dispatch(&self, ctx: &RequestContext, request: Request, reply: ReplySender) {
        let _ = ctx;
        reply.error(unsupported(&request.method));
    }

    /// Das Add-on bricht eine seiner Anfragen ab (`$/cancelRequest`). Vorgabe: nichts.
    fn cancel(&self, addon_id: &str, generation: u64, request_id: &Id) {
        let _ = (addon_id, generation, request_id);
    }

    /// Der Prozess des Add-ons ist beendet: offene Fenster-Anfragen/Dialoge abbrechen
    /// (AD-7: `Bridge::cancel_addon`). Vorgabe: nichts.
    fn addon_stopped(&self, addon_id: &str) {
        let _ = addon_id;
    }

    /// Die dynamischen Befehle des Add-ons haben sich geändert (`initialize`-Ergebnis,
    /// `commands.register/unregister`, Prozessende = leer). Vorgabe: nichts.
    fn commands_changed(&self, addon_id: &str, commands: &[Value]) {
        let _ = (addon_id, commands);
    }
}

/// Fehler `Unsupported` für eine bekannte, hier (noch) nicht verfügbare Methode.
pub fn unsupported(method: &str) -> RpcError {
    RpcError::new(
        ErrorCode::Unsupported,
        format!("„{method}“ ist in dieser VisuTeX-Version noch nicht verfügbar."),
    )
}

/// Standard: keine weiteren Methoden (bis AD-7/AD-10 verdrahtet sind).
#[derive(Clone, Copy, Debug, Default)]
pub struct Unavailable;

impl HostDispatch for Unavailable {}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn ctx() -> RequestContext {
        RequestContext {
            addon_id: "a".into(),
            addon_name: "A".into(),
            request_id: Id::Num(1),
            generation: 1,
            addon: Arc::new(AddonDefinition::from_manifest(
                crate::core::addon::AddonManifest::default(),
                "a".into(),
                "d".into(),
            )),
        }
    }

    #[test]
    fn origin_keys_differ_by_generation_and_id_kind() {
        let one = origin_key(1, &Id::Num(7));
        assert_ne!(one, origin_key(2, &Id::Num(7)));
        assert_ne!(one, origin_key(1, &Id::Str("7".into())));
        assert_eq!(one, origin_key(1, &Id::Num(7)));
        let mut context = ctx();
        context.generation = 3;
        assert_eq!(context.origin_key(), origin_key(3, &Id::Num(1)));
    }

    #[test]
    fn reply_is_sent_exactly_once() {
        let (tx, rx) = mpsc::channel();
        let reply = ReplySender::new(move |result| {
            let _ = tx.send(result);
        });
        reply.ok(serde_json::json!({"x": 1}));
        reply.ok(serde_json::json!({"x": 2}));
        drop(reply);
        assert_eq!(rx.recv().unwrap().unwrap()["x"], 1);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn dropping_without_reply_answers_internal_error() {
        let (tx, rx) = mpsc::channel();
        drop(ReplySender::new(move |result| {
            let _ = tx.send(result);
        }));
        let error = rx.recv().unwrap().unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::InternalError));
    }

    #[test]
    fn default_dispatch_is_unsupported() {
        let (tx, rx) = mpsc::channel();
        Unavailable.dispatch(
            &ctx(),
            Request {
                method: "document.get".into(),
                params: serde_json::json!({}),
            },
            ReplySender::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        let error = rx.recv().unwrap().unwrap_err();
        assert_eq!(error.known_code(), Some(ErrorCode::Unsupported));
        assert!(error.message.contains("document.get"));
    }
}
