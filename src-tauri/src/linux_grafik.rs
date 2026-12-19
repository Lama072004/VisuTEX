//! Grafik-Einstellungen für WebKitGTK unter Linux (vor dem Start von GTK/Tauri setzen).
//!
//! Hintergrund: Im **AppImage** stammen WebKitGTK und Teile des Grafikstapels vom Bau-System
//! (Ubuntu 22.04), die Grafiktreiber aber vom Zielsystem (z. B. CachyOS/Arch mit sehr neuem
//! Mesa/NVIDIA). Passen beide nicht zusammen, fällt WebKit beim DMA-BUF-Renderer auf langsames
//! Zeichnen zurück oder ruckelt stark – die Oberfläche wirkt dann „unresponsive“. Mit dem
//! proprietären NVIDIA-Treiber tritt das auch bei nativen Paketen auf. Abhilfe ist, den
//! DMA-BUF-Renderer abzuschalten (`WEBKIT_DISABLE_DMABUF_RENDERER=1`), notfalls zusätzlich den
//! Compositing-Modus (`WEBKIT_DISABLE_COMPOSITING_MODE=1`, reines Software-Zeichnen).
//!
//! Wahl über `VISUTEX_GRAFIK` (Umgebungsvariable) oder die Datei
//! `$XDG_CONFIG_HOME/VisuTeX/grafik` (eine Zeile): `auto` (Standard), `gpu` (nichts ändern),
//! `kompatibel` (DMA-BUF aus), `software` (DMA-BUF und Compositing aus).
//! Vom Nutzer selbst gesetzte `WEBKIT_*`-Variablen werden nie überschrieben.
//!
//! Gemessen am 2026-12-14 (CachyOS, RTX 4060 Ti, AppImage-WebKit 2.50): Diese Schalter ändern die
//! Bildrate **nicht** (x11/Wayland, mit und ohne DMA-BUF gleich). Das Ruckeln beim Scrollen kam von
//! großen weichen Schatten hinter den Seiten, siehe `--shadow-page` in `src/App.css`. Der Modus
//! `auto` bleibt als Vorsichtsmaßnahme gegen leere Fenster.

/// Gewählter Modus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modus {
    Auto,
    Gpu,
    Kompatibel,
    Software,
}

impl Modus {
    pub fn lesen(text: &str) -> Option<Modus> {
        match text.trim().to_ascii_lowercase().as_str() {
            "" | "auto" | "automatisch" => Some(Modus::Auto),
            "gpu" | "hardware" | "standard" => Some(Modus::Gpu),
            "kompatibel" | "compatible" | "nodmabuf" => Some(Modus::Kompatibel),
            "software" | "sw" => Some(Modus::Software),
            _ => None,
        }
    }
}

/// Fakten über die Umgebung (für Tests ohne echte Umgebung).
#[derive(Debug, Default, Clone)]
pub struct Umgebung {
    pub appimage: bool,
    pub nvidia_proprietaer: bool,
    pub dmabuf_gesetzt: bool,
    pub compositing_gesetzt: bool,
}

/// Welche Variablen auf `1` gesetzt werden sollen (reine Entscheidung, testbar).
pub fn entscheiden(modus: Modus, umgebung: &Umgebung) -> Vec<&'static str> {
    let mut setzen = Vec::new();
    let dmabuf_aus = match modus {
        Modus::Gpu => false,
        Modus::Kompatibel | Modus::Software => true,
        Modus::Auto => umgebung.appimage || umgebung.nvidia_proprietaer,
    };
    if dmabuf_aus && !umgebung.dmabuf_gesetzt {
        setzen.push("WEBKIT_DISABLE_DMABUF_RENDERER");
    }
    if modus == Modus::Software && !umgebung.compositing_gesetzt {
        setzen.push("WEBKIT_DISABLE_COMPOSITING_MODE");
    }
    setzen
}

#[cfg(target_os = "linux")]
fn modus_aus_umgebung() -> Modus {
    if let Some(wert) = std::env::var_os("VISUTEX_GRAFIK") {
        if let Some(modus) = Modus::lesen(&wert.to_string_lossy()) {
            return modus;
        }
        eprintln!("VisuTeX: unbekannter Wert für VISUTEX_GRAFIK, verwende „auto“");
        return Modus::Auto;
    }
    let basis = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".config"))
        });
    if let Some(basis) = basis {
        if let Ok(text) = std::fs::read_to_string(basis.join("VisuTeX").join("grafik")) {
            if let Some(modus) = Modus::lesen(text.lines().next().unwrap_or("")) {
                return modus;
            }
        }
    }
    Modus::Auto
}

/// Vor GTK/Tauri aufrufen (noch keine weiteren Threads). Ohne Wirkung außerhalb von Linux.
pub fn vorbereiten() {
    #[cfg(target_os = "linux")]
    {
        let umgebung = Umgebung {
            appimage: std::env::var_os("APPIMAGE").is_some(),
            nvidia_proprietaer: std::path::Path::new("/proc/driver/nvidia/version").exists(),
            dmabuf_gesetzt: std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some(),
            compositing_gesetzt: std::env::var_os("WEBKIT_DISABLE_COMPOSITING_MODE").is_some(),
        };
        let modus = modus_aus_umgebung();
        let setzen = entscheiden(modus, &umgebung);
        for name in &setzen {
            // Läuft vor dem Start von GTK und aller Threads (siehe main.rs).
            std::env::set_var(name, "1");
        }
        if std::env::var_os("VISUTEX_GRAFIK_LOG").is_some() || !setzen.is_empty() {
            eprintln!(
                "VisuTeX Grafik: Modus {modus:?}, AppImage={}, NVIDIA={}, gesetzt: {}",
                umgebung.appimage,
                umgebung.nvidia_proprietaer,
                if setzen.is_empty() {
                    "nichts".to_string()
                } else {
                    setzen.join(", ")
                }
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_schaltet_dmabuf_nur_bei_appimage_oder_nvidia_ab() {
        assert!(entscheiden(Modus::Auto, &Umgebung::default()).is_empty());
        let appimage = Umgebung {
            appimage: true,
            ..Default::default()
        };
        assert_eq!(
            entscheiden(Modus::Auto, &appimage),
            vec!["WEBKIT_DISABLE_DMABUF_RENDERER"]
        );
        let nvidia = Umgebung {
            nvidia_proprietaer: true,
            ..Default::default()
        };
        assert_eq!(
            entscheiden(Modus::Auto, &nvidia),
            vec!["WEBKIT_DISABLE_DMABUF_RENDERER"]
        );
    }

    #[test]
    fn nutzerwerte_werden_nicht_ueberschrieben() {
        let gesetzt = Umgebung {
            appimage: true,
            dmabuf_gesetzt: true,
            compositing_gesetzt: true,
            ..Default::default()
        };
        assert!(entscheiden(Modus::Software, &gesetzt).is_empty());
    }

    #[test]
    fn modi_wirken_wie_beschrieben() {
        let appimage = Umgebung {
            appimage: true,
            ..Default::default()
        };
        assert!(entscheiden(Modus::Gpu, &appimage).is_empty());
        assert_eq!(
            entscheiden(Modus::Kompatibel, &Umgebung::default()),
            vec!["WEBKIT_DISABLE_DMABUF_RENDERER"]
        );
        assert_eq!(
            entscheiden(Modus::Software, &Umgebung::default()),
            vec![
                "WEBKIT_DISABLE_DMABUF_RENDERER",
                "WEBKIT_DISABLE_COMPOSITING_MODE"
            ]
        );
    }

    #[test]
    fn werte_werden_gelesen() {
        assert_eq!(Modus::lesen(" Software\n"), Some(Modus::Software));
        assert_eq!(Modus::lesen("kompatibel"), Some(Modus::Kompatibel));
        assert_eq!(Modus::lesen(""), Some(Modus::Auto));
        assert_eq!(Modus::lesen("quatsch"), None);
    }
}
