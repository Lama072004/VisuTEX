//! Review M6 N7: der **echte** Kindprozess für fremde PDFs (`visutex --pdf-notizen`) – Erfolg,
//! Absturz, Zeitlimit, Überlauf, fremde Ausgabe, falsche Version, Speichergrenze. Das Fehlverhalten
//! steuert ein Testfeld im Auftrag, das es nur in Debug-Builds gibt (`pdf_worker::run_probe`).
#![cfg(debug_assertions)]

use std::path::PathBuf;
use std::time::{Duration, Instant};
use visutex_lib::pdf_worker::{read_in_worker_for_tests, TIMEOUT};

fn program() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_visutex"))
}

/// Minimales PDF mit korrekter Querverweistabelle; `objects` ab Objekt 1.
fn pdf_with(objects: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// Kommentiertes Test-PDF im Arbeitsordner des Tests.
fn sample_pdf(name: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("visutex-pdf-worker-test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.pdf"));
    std::fs::write(
        &path,
        pdf_with(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Annots [4 0 R 4 0 R] >>",
            "<< /Type /Annot /Subtype /Text /Rect [100 700 120 720] /Contents (Bitte belegen) /T (Betreuerin) >>",
        ]),
    )
    .unwrap();
    path.to_string_lossy().into_owned()
}

fn run(name: &str, probe: Option<&str>, timeout: Duration) -> Result<usize, String> {
    read_in_worker_for_tests(program(), &sample_pdf(name), probe, timeout)
        .map(|file| file.notes.notes.len())
}

#[test]
fn reads_notes_in_the_real_child_process() {
    let file = read_in_worker_for_tests(program(), &sample_pdf("ok"), None, TIMEOUT)
        .expect("Kindprozess liest das PDF");
    assert_eq!(file.notes.notes.len(), 1, "doppelter Verweis zählt einmal");
    assert_eq!(file.notes.notes[0].contents, "Bitte belegen");
    assert_eq!(file.notes.notes[0].author, "Betreuerin");
    assert_eq!(file.fingerprints.len(), 1);
    assert!(!file.fingerprints[0].is_empty());
}

#[test]
fn crash_is_reported_not_retried() {
    let error = run("abbruch", Some("abbruch"), TIMEOUT).unwrap_err();
    assert!(error.contains("nicht ausgewertet"), "{error}");
}

#[test]
fn hanging_child_is_killed_after_the_timeout() {
    let started = Instant::now();
    let error = run("haengen", Some("haengen"), Duration::from_secs(2)).unwrap_err();
    assert!(error.contains("innerhalb von 2 s"), "{error}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn oversized_reply_is_an_overflow() {
    let error = run("flut", Some("flut"), TIMEOUT).unwrap_err();
    assert!(error.contains("zu viele oder zu lange"), "{error}");
}

#[test]
fn foreign_output_is_a_failure_not_a_fallback() {
    for probe in ["fremd", "text"] {
        let error = run(probe, Some(probe), TIMEOUT).unwrap_err();
        assert!(error.contains("nicht ausgewertet"), "{probe}: {error}");
    }
}

#[test]
fn reply_of_another_version_is_rejected() {
    let error = run("version", Some("version"), TIMEOUT).unwrap_err();
    assert!(error.contains("anderen VisuTeX-Version"), "{error}");
}

/// Review M6 M-1: Der Kindprozess darf höchstens `MAX_WORKER_MEMORY` belegen; die Testanforderung
/// (das Dreifache) scheitert und beendet nur den Kindprozess.
#[test]
fn memory_limit_stops_the_child() {
    let error = run("speicher", Some("speicher"), TIMEOUT).unwrap_err();
    // stderr des Kindprozesses („memory allocation of … failed“) → eigene Meldung
    assert!(error.contains("zu viel Speicher"), "{error}");
}
