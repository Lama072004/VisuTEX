//! Die Beispiel-Add-ons mit Code unter `docs/addon-beispiel/` müssen mit dem echten Manifest-Prüfer
//! (`parse_manifest` → `validate_code_part`) geladen werden können, ihre Startdateien müssen
//! vorhanden sein und die Befehle/Ereignisse müssen dem entsprechen, was die README verspricht.

use std::path::{Path, PathBuf};
use visutex_lib::core::addon::parse_manifest;

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/addon-beispiel")
}

fn load(name: &str) -> (PathBuf, visutex_lib::core::addon::AddonManifest) {
    let dir = examples_dir().join(name);
    let text = std::fs::read_to_string(dir.join("addon.json"))
        .unwrap_or_else(|error| panic!("{name}/addon.json nicht lesbar: {error}"));
    let manifest =
        parse_manifest(&text).unwrap_or_else(|error| panic!("{name} wird abgelehnt: {error}"));
    (dir, manifest)
}

#[test]
fn python_example_is_a_valid_code_addon() {
    let (dir, manifest) = load("python-wortzaehler");
    assert!(manifest.has_code());
    assert_eq!(manifest.id, "wortzaehler");
    assert_eq!(manifest.api_version, "1.0");
    assert_eq!(manifest.commands.len(), 1);
    assert_eq!(manifest.commands[0].id, "zaehlen");
    assert_eq!(manifest.events, vec!["documentSaved".to_string()]);
    assert_eq!(manifest.settings[0].key, "mindestlaenge");
    for file in ["main.py", "visutex_addon.py", "README.md"] {
        assert!(dir.join(file).is_file(), "{file} fehlt");
    }
}

#[test]
fn node_example_is_a_valid_code_addon() {
    let (dir, manifest) = load("node-abkuerzungen");
    assert!(manifest.has_code());
    assert_eq!(manifest.commands[0].id, "vereinheitlichen");
    assert_eq!(manifest.commands[0].mode, "visual");
    assert_eq!(manifest.events, vec!["compileFinished".to_string()]);
    for file in ["main.mjs", "visutex-addon.mjs", "README.md"] {
        assert!(dir.join(file).is_file(), "{file} fehlt");
    }
}

#[test]
fn rust_example_is_a_valid_code_addon_with_per_platform_binaries() {
    let (dir, manifest) = load("rust-hallo");
    assert!(manifest.has_code());
    assert_eq!(manifest.commands[0].id, "datum");
    let run = manifest.run.as_ref().expect("run");
    assert_eq!(run.start, "onCommand");
    for key in ["windows-x64", "linux-x64", "linux-arm64"] {
        assert!(run.platforms.contains_key(key), "run.{key} fehlt");
    }
    for file in ["Cargo.toml", "src/main.rs", "README.md"] {
        assert!(dir.join(file).is_file(), "{file} fehlt");
    }
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("[workspace]"), "eigenes [workspace] fehlt");
    assert!(cargo.contains("sdk-rust/visutex-addon"));
}
