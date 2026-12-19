//! Einstellungen eines Code-Add-ons (Plan R1, A.4.7 `settings.get`/`settings.set`; Aufgabe AD-10).
//!
//! Das Schema steht im Manifest (`settings`, geprüft von `core::addon::validate_code_part`). Gespeichert
//! wird in `<dataDir>/settings.json` (atomar über `files::write_bytes_atomic`), und zwar nur Schlüssel
//! aus dem Schema mit passendem Typ; unbekannte Schlüssel oder falsche Typen ergeben `InvalidParams`
//! (-32602) ohne Teiländerung. Gelesen wird wie beim Start des Add-ons ([`super::supervisor::read_settings`]:
//! Vorgaben aus dem Manifest, überschrieben durch gültige gespeicherte Werte). Panikfrei.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use super::supervisor::{read_settings, AddonDefinition};
use crate::core::addon::check_setting_value;
use crate::core::addon_protocol::{ErrorCode, RpcError};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// Sperre je Add-on: Lesen-Zusammenführen-Schreiben von `settings.json` läuft nie gleichzeitig
/// (Add-on und Verwaltung schreiben sonst gegenseitig Änderungen weg; Review 2, N3).
fn lock_for(id: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut map = LOCKS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    Arc::clone(map.entry(id.to_string()).or_default())
}

/// Schreibt atomar (Zwischendatei + Umbenennen) und unter Unix nur für den Nutzer lesbar (`0600`), da
/// Einstellungen Geheimnisse (`secret`) enthalten können – schon beim Anlegen, nicht erst danach
/// (Review 2, N4).
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "Ungültiger Pfad der Einstellungen.".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("Datenordner nicht anlegbar: {error}"))?;
    let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if let Err(error) = result {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("Einstellungen nicht speicherbar: {error}"));
    }
    Ok(())
}

/// Dateiname im Datenordner des Add-ons.
pub const FILE: &str = "settings.json";

/// Aktuelle Einstellungen (Vorgaben + gültige gespeicherte Werte).
pub fn current(def: &AddonDefinition) -> Map<String, Value> {
    let mut values = read_settings(def);
    // Gespeicherte Werte mit falschem Typ (z. B. nach einem Update des Manifests) → Vorgabe
    for setting in &def.manifest.settings {
        let valid = values
            .get(&setting.key)
            .is_some_and(|value| check_setting_value(setting, value).is_ok());
        if !valid {
            values.insert(setting.key.clone(), setting.default.clone());
        }
    }
    values
}

/// Neue Werte von `secret`-Einstellungen sofort im Protokoll des laufenden Add-ons schwärzen.
fn note_secrets(def: &AddonDefinition, values: &[(String, Value)]) {
    let Some(runtime) = super::app::get() else {
        return;
    };
    for (key, value) in values {
        let is_secret = def
            .manifest
            .settings
            .iter()
            .any(|setting| &setting.key == key && setting.kind == "secret");
        if let (true, Some(text)) = (is_secret, value.as_str()) {
            runtime.add_secret(&def.id, text);
        }
    }
}

/// Einen Wert lesen (`settings.get {key}`); unbekannter Schlüssel → `NotFound`.
pub fn get(def: &AddonDefinition, key: &str) -> Result<Value, RpcError> {
    current(def).get(key).cloned().ok_or_else(|| {
        RpcError::new(
            ErrorCode::NotFound,
            format!(
                "Die Einstellung „{}“ steht nicht im Manifest.",
                key.chars().take(64).collect::<String>()
            ),
        )
    })
}

/// Werte prüfen, mit den aktuellen zusammenführen und atomar speichern. Liefert alle Einstellungen.
pub fn set(
    def: &AddonDefinition,
    values: &Map<String, Value>,
) -> Result<Map<String, Value>, RpcError> {
    let invalid = |text: String| RpcError::new(ErrorCode::InvalidParams, text);
    let mut checked: Vec<(String, Value)> = Vec::new();
    for (key, value) in values {
        let setting = def
            .manifest
            .settings
            .iter()
            .find(|setting| &setting.key == key)
            .ok_or_else(|| {
                invalid(format!(
                    "Die Einstellung „{}“ steht nicht im Manifest.",
                    key.chars().take(64).collect::<String>()
                ))
            })?;
        checked.push((
            key.clone(),
            check_setting_value(setting, value).map_err(invalid)?,
        ));
    }
    // Zuerst schwärzen, dann speichern: ab dem Speichern kann das Add-on den Wert in Antworten zurückgeben
    note_secrets(def, &checked);
    let lock = lock_for(&def.id);
    let _guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let mut merged = current(def);
    for (key, value) in checked {
        merged.insert(key, value);
    }
    let text = serde_json::to_string_pretty(&Value::Object(merged.clone()))
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error.to_string()))?;
    write_private(&def.data_dir.join(FILE), text.as_bytes())
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error))?;
    Ok(merged)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use crate::core::addon::AddonManifest;
    use serde_json::json;

    fn def(name: &str) -> AddonDefinition {
        let dir = std::env::temp_dir().join(format!(
            "visutex-addon-settings-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let manifest: AddonManifest = serde_json::from_value(json!({
            "id": "s", "name": "S", "version": "1.0.0",
            "settings": [
                {"key": "grenze", "type": "number", "label": "Grenze", "default": 3, "min": 1, "max": 9},
                {"key": "modus", "type": "choice", "label": "Modus", "default": "a", "choices": ["a", "b"]},
                {"key": "an", "type": "boolean", "label": "An", "default": false}
            ]
        }))
        .unwrap();
        AddonDefinition::from_manifest(manifest, dir.join("addon"), dir.join("data"))
    }

    #[test]
    fn set_checks_types_writes_atomically_and_merges() {
        let def = def("set");
        assert_eq!(current(&def)["grenze"], 3);
        let merged = set(&def, json!({"grenze": 5}).as_object().unwrap()).unwrap();
        assert_eq!(merged["grenze"], 5);
        assert_eq!(merged["modus"], "a");
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(def.data_dir.join(FILE)).unwrap())
                .unwrap();
        assert_eq!(stored["grenze"], 5);
        assert_eq!(get(&def, "grenze").unwrap(), 5);
        // Falscher Typ, außerhalb des Bereichs, unbekannter Schlüssel → -32602, nichts geändert
        for bad in [
            json!({"grenze": "5"}),
            json!({"grenze": 10}),
            json!({"modus": "c"}),
            json!({"an": true, "fremd": 1}),
        ] {
            let error = set(&def, bad.as_object().unwrap()).unwrap_err();
            assert_eq!(error.code, -32602, "{bad}");
        }
        assert_eq!(current(&def)["an"], false);
        assert_eq!(
            get(&def, "nix").unwrap_err().known_code(),
            Some(ErrorCode::NotFound)
        );
        let _ = std::fs::remove_dir_all(def.data_dir.parent().unwrap());
    }

    #[test]
    fn parallel_sets_of_different_keys_do_not_lose_each_other() {
        let def = Arc::new(def("parallel"));
        let handles: Vec<_> = (0..8)
            .map(|index| {
                let def = Arc::clone(&def);
                std::thread::spawn(move || {
                    let values = if index % 2 == 0 {
                        serde_json::json!({"grenze": 1 + index})
                    } else {
                        serde_json::json!({"an": index % 4 == 1})
                    };
                    set(&def, values.as_object().unwrap()).unwrap();
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        // letzte Schreiber je Schlüssel gewinnen, aber nie geht ein Schlüssel verloren
        let stored: Value =
            serde_json::from_str(&std::fs::read_to_string(def.data_dir.join(FILE)).unwrap())
                .unwrap();
        for key in ["grenze", "modus", "an"] {
            assert!(stored.get(key).is_some(), "{key}: {stored}");
        }
        let _ = std::fs::remove_dir_all(def.data_dir.parent().unwrap());
    }

    #[test]
    fn settings_file_is_private_and_leaves_no_temp_file() {
        let def = def("private");
        set(&def, serde_json::json!({"grenze": 4}).as_object().unwrap()).unwrap();
        let file = def.data_dir.join(FILE);
        assert!(file.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let names: Vec<String> = std::fs::read_dir(&def.data_dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [FILE]);
        let _ = std::fs::remove_dir_all(def.data_dir.parent().unwrap());
    }

    #[test]
    fn stored_values_with_wrong_type_fall_back_to_default() {
        let def = def("fallback");
        std::fs::create_dir_all(&def.data_dir).unwrap();
        std::fs::write(
            def.data_dir.join(FILE),
            r#"{"grenze": "viel", "modus": "b", "fremd": 1}"#,
        )
        .unwrap();
        let values = current(&def);
        assert_eq!(values["grenze"], 3);
        assert_eq!(values["modus"], "b");
        assert!(!values.contains_key("fremd"));
        let _ = std::fs::remove_dir_all(def.data_dir.parent().unwrap());
    }
}
