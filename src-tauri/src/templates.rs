//! Mitgelieferte Dokumentvorlagen für den Startbildschirm.

use crate::core::project::Project;
use crate::core::settings::DocumentSettings;
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    /// builtin | addon:<id>
    pub source: String,
}

pub fn list() -> Vec<TemplateInfo> {
    [
        ("leer-bericht", "Leerer Bericht", "KOMA-Bericht (scrreprt) mit Kapiteln, A4"),
        ("leer-artikel", "Leerer Artikel", "Artikel (article) ohne Kapitel, A4"),
        (
            "abschlussarbeit",
            "Abschlussarbeit",
            "Bachelor-/Masterarbeit: Titelseite, Sperrvermerk, Kurzreferat/Abstract, Verzeichnisse, Erklärung",
        ),
        (
            "seminararbeit",
            "Seminararbeit",
            "Haus-/Seminararbeit: Titelseite, Inhaltsverzeichnis, Gliederung, Literatur, Erklärung",
        ),
        (
            "laborprotokoll",
            "Laborprotokoll",
            "Versuchsbericht: Aufgabe, Grundlagen, Geräte- und Messwerttabelle, Auswertung",
        ),
        (
            "sitzungsprotokoll",
            "Sitzungsprotokoll",
            "Protokoll einer Besprechung: Teilnehmende, Tagesordnung, Beschlüsse mit Verantwortlichen und Fristen",
        ),
        (
            "praktikumsbericht",
            "Praktikumsbericht",
            "Titelseite, Inhaltsverzeichnis, Unternehmen, Aufgaben, Ergebnisse, Reflexion, Erklärung",
        ),
        ("projektbericht-englisch", "Project Report", "Englischsprachiger Projektbericht mit Abstract und Gliederung"),
    ]
    .into_iter()
    .map(|(id, name, description)| TemplateInfo {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        source: "builtin".into(),
    })
    .collect()
}

fn text(content: &str) -> Value {
    json!({ "type": "text", "text": content })
}

fn paragraph(content: &str) -> Value {
    if content.is_empty() {
        json!({ "type": "paragraph" })
    } else {
        json!({ "type": "paragraph", "content": [text(content)] })
    }
}

fn heading(level: u8, content: &str) -> Value {
    json!({ "type": "heading", "attrs": { "level": level }, "content": [text(content)] })
}

fn frontmatter(kind: &str, title: &str, in_toc: bool, paragraphs: &[&str]) -> Value {
    json!({
        "type": "frontmatterBlock",
        "attrs": { "kind": kind, "title": title, "inToc": in_toc },
        "content": paragraphs.iter().map(|content| paragraph(content)).collect::<Vec<_>>(),
    })
}

fn directory(kind: &str) -> Value {
    json!({ "type": "directoryBlock", "attrs": { "kind": kind } })
}

/// Tabelle mit Beschriftung; die erste Zeile ist die Kopfzeile.
fn table(caption: &str, label: &str, rows: &[&[&str]]) -> Value {
    let rows: Vec<Value> = rows
        .iter()
        .enumerate()
        .map(|(index, cells)| {
            let kind = if index == 0 {
                "tableHeader"
            } else {
                "tableCell"
            };
            let cells: Vec<Value> = cells
                .iter()
                .map(|content| json!({ "type": kind, "content": [paragraph(content)] }))
                .collect();
            json!({ "type": "tableRow", "content": cells })
        })
        .collect();
    json!({ "type": "table", "attrs": { "caption": caption, "label": label }, "content": rows })
}

pub fn build(id: &str) -> Result<Project, String> {
    let mut settings = DocumentSettings::default();
    let content: Vec<Value> = match id {
        "leer-bericht" => vec![heading(1, "Einleitung"), paragraph("")],
        "leer-artikel" => {
            settings.document_class = "article".into();
            vec![heading(1, "Einleitung"), paragraph("")]
        }
        // Ältere Kennung weiterhin akzeptieren
        "abschlussarbeit" | "fhv-abschlussarbeit" => {
            settings.twoside = true;
            settings.binding_offset = 8.0;
            settings.margins.left = 25.0;
            settings.margins.right = 25.0;
            settings.bibliography.file = "literatur.bib".into();
            settings.header_footer.enabled = false;
            vec![
                json!({ "type": "titlePage", "attrs": {
                    "title": "[Titel der Arbeit]",
                    "subtitle": "[evtl. Untertitel]",
                    "thesisType": "Bachelorarbeit",
                    "degreeIntro": "zur Erlangung des akademischen Grades",
                    "degree": "Bachelor of Science in Engineering (BSc)",
                    "institution": "[Hochschule]",
                    "program": "[Studiengang]",
                    "authorLabel": "Vorgelegt von",
                    "author": "[Vor- und Nachname]",
                    "placeDate": "[Ort], [Monat Jahr]",
                    "supervisorLabel": "Betreut von",
                    "supervisor": "[Titel Vor- und Nachname]",
                    "logoPath": ""
                }}),
                frontmatter(
                    "confidentiality",
                    "Sperrvermerk",
                    false,
                    &["[Nur falls nötig – Text gemäß den Vorgaben Ihrer Hochschule, z. B.: Diese Arbeit enthält vertrauliche Informationen und darf bis [Datum] nur mit Zustimmung der Verfasserin bzw. des Verfassers eingesehen oder weitergegeben werden.]"],
                ),
                frontmatter("dedication", "Widmung", false, &["[evtl. Widmung]"]),
                frontmatter("summary", "Kurzreferat", false, &["[Kurzreferat auf Deutsch, ca. eine halbe Seite]"]),
                frontmatter("abstract", "Abstract", false, &["[Abstract in English, about half a page]"]),
                frontmatter("preface", "Vorwort", false, &["[evtl. Vorwort]"]),
                directory("contents"),
                directory("figures"),
                directory("tables"),
                directory("acronyms"),
                heading(1, "Einleitung"),
                paragraph("[Ausgangslage, Problemstellung, Zielsetzung und Aufbau der Arbeit]"),
                heading(1, "Grundlagen"),
                heading(2, "[Unterkapitel zweite Ebene]"),
                paragraph(""),
                heading(1, "Zusammenfassung und Ausblick"),
                paragraph(""),
                directory("bibliography"),
                frontmatter("appendix", "Anhang", true, &["[evtl. Anhang]"]),
                frontmatter(
                    "declaration",
                    "Eidesstattliche Erklärung",
                    true,
                    &[
                        "[Wortlaut gemäß den Vorgaben Ihrer Hochschule einfügen, z. B.: Ich versichere, diese Arbeit selbst verfasst und keine anderen als die angegebenen Quellen und Hilfsmittel verwendet zu haben.]",
                        "[Ort], am [Datum]                [Vor- und Nachname]",
                    ],
                ),
            ]
        }
        "seminararbeit" => {
            settings.document_class = "article".into();
            settings.bibliography.file = "literatur.bib".into();
            vec![
                json!({ "type": "titlePage", "attrs": {
                    "title": "[Titel der Arbeit]",
                    "thesisType": "Seminararbeit",
                    "institution": "[Hochschule]",
                    "program": "[Lehrveranstaltung]",
                    "authorLabel": "Vorgelegt von",
                    "author": "[Vor- und Nachname, Matrikelnummer]",
                    "placeDate": "[Ort], [Monat Jahr]",
                    "supervisorLabel": "Betreut von",
                    "supervisor": "[Titel Vor- und Nachname]",
                    "logoPath": ""
                }}),
                directory("contents"),
                heading(1, "Einleitung"),
                paragraph("[Fragestellung, Ziel und Vorgehen]"),
                heading(1, "Hauptteil"),
                heading(2, "[Erster Gesichtspunkt]"),
                paragraph(""),
                heading(2, "[Zweiter Gesichtspunkt]"),
                paragraph(""),
                heading(1, "Fazit"),
                paragraph("[Antwort auf die Fragestellung und Ausblick]"),
                directory("bibliography"),
                frontmatter(
                    "declaration",
                    "Eigenständigkeitserklärung",
                    true,
                    &[
                        "[Wortlaut gemäß den Vorgaben Ihrer Hochschule einfügen.]",
                        "[Ort], am [Datum]                [Vor- und Nachname]",
                    ],
                ),
            ]
        }
        "sitzungsprotokoll" => {
            settings.document_class = "article".into();
            settings.metadata.title = "Sitzungsprotokoll".into();
            vec![
                heading(1, "Protokoll der Sitzung"),
                paragraph("[Titel der Sitzung] · [Datum, Uhrzeit] · [Ort]"),
                heading(2, "Teilnehmende"),
                table(
                    "Anwesenheit",
                    "tab:teilnehmende",
                    &[
                        &["Name", "Funktion", "Anwesend"],
                        &["[Name]", "[Leitung]", "ja"],
                        &["[Name]", "[Protokoll]", "ja"],
                    ],
                ),
                heading(2, "Tagesordnung"),
                paragraph("1. [Begrüßung und Feststellung der Beschlussfähigkeit]"),
                paragraph("2. [Berichte]"),
                paragraph("3. [Beschlüsse]"),
                paragraph("4. [Verschiedenes und nächster Termin]"),
                heading(2, "Beschlüsse und Aufgaben"),
                table(
                    "Beschlüsse und Aufgaben",
                    "tab:beschluesse",
                    &[
                        &["Nr.", "Beschluss bzw. Aufgabe", "Verantwortlich", "Frist"],
                        &["1", "[Was wurde beschlossen?]", "[Name]", "[Datum]"],
                        &["2", "", "", ""],
                    ],
                ),
                paragraph("Protokoll: [Name] · Genehmigt am: [Datum]"),
            ]
        }
        "praktikumsbericht" => {
            settings.document_class = "article".into();
            settings.metadata.title = "Praktikumsbericht".into();
            vec![
                json!({ "type": "titlePage", "attrs": {
                    "title": "Praktikumsbericht",
                    "thesisType": "Praktikum bei [Unternehmen]",
                    "institution": "[Hochschule]",
                    "program": "[Studiengang]",
                    "authorLabel": "Vorgelegt von",
                    "author": "[Vor- und Nachname]",
                    "placeDate": "[Ort, Datum]",
                    "supervisorLabel": "Betreut von",
                    "supervisor": "[Betreuung im Unternehmen und an der Hochschule]",
                    "logoPath": ""
                }}),
                directory("contents"),
                heading(1, "Das Unternehmen"),
                paragraph("[Branche, Größe, Produkte und die Abteilung, in der das Praktikum stattfand]"),
                heading(1, "Aufgaben und Tätigkeiten"),
                paragraph("[Welche Aufgaben haben Sie übernommen? Wochen- oder Projektweise gliedern.]"),
                heading(1, "Ergebnisse"),
                paragraph("[Was wurde erreicht? Kennzahlen, Abbildungen und Tabellen einfügen.]"),
                heading(1, "Reflexion"),
                paragraph("[Was haben Sie gelernt? Was würden Sie anders machen?]"),
                heading(1, "Erklärung"),
                paragraph("Ich versichere, den Bericht selbstständig verfasst und keine anderen als die angegebenen Hilfsmittel verwendet zu haben."),
            ]
        }
        "laborprotokoll" => {
            settings.document_class = "article".into();
            settings.metadata.title = "Laborprotokoll".into();
            vec![
                json!({ "type": "titlePage", "attrs": {
                    "title": "[Versuchstitel]",
                    "thesisType": "Laborprotokoll",
                    "institution": "[Hochschule]",
                    "program": "[Lehrveranstaltung, Gruppe]",
                    "authorLabel": "Ausgeführt von",
                    "author": "[Namen der Gruppe]",
                    "placeDate": "[Versuchsdatum]",
                    "supervisorLabel": "Betreut von",
                    "supervisor": "[Titel Vor- und Nachname]",
                    "logoPath": ""
                }}),
                heading(1, "Aufgabenstellung"),
                paragraph("[Was soll gemessen oder gezeigt werden?]"),
                heading(1, "Theoretische Grundlagen"),
                paragraph("[Die wichtigsten Zusammenhänge, z. B. das ohmsche Gesetz:]"),
                json!({ "type": "mathBlock", "attrs": { "latex": "U = R \\cdot I", "numbered": true, "label": "eq:grundlage", "environment": "equation" } }),
                heading(1, "Messaufbau und Geräte"),
                paragraph(
                    "[Aufbau beschreiben; eine Skizze lässt sich über Einfügen → Skizze zeichnen.]",
                ),
                table(
                    "Verwendete Geräte",
                    "tab:geraete",
                    &[
                        &["Gerät", "Typ", "Inventarnummer"],
                        &["[Multimeter]", "", ""],
                        &["[Netzgerät]", "", ""],
                    ],
                ),
                heading(1, "Messergebnisse"),
                table(
                    "Messwerte",
                    "tab:messwerte",
                    &[
                        &["Nr.", "U in V", "I in mA"],
                        &["1", "", ""],
                        &["2", "", ""],
                        &["3", "", ""],
                    ],
                ),
                heading(1, "Auswertung"),
                paragraph("[Berechnungen, Diagramme und Messunsicherheit]"),
                heading(1, "Diskussion"),
                paragraph("[Vergleich mit der Theorie, Fehlerquellen, Schlussfolgerung]"),
            ]
        }
        "projektbericht-englisch" | "jamk-bericht" => {
            settings.language = "english".into();
            settings.header_footer.enabled = true;
            settings.metadata.title = "Project Report".into();
            vec![
                json!({ "type": "titlePage", "attrs": {
                    "title": "Project Report",
                    "subtitle": "[Subtitle]",
                    "thesisType": "Project report",
                    "institution": "[University]",
                    "program": "[School / Programme]",
                    "authorLabel": "Author",
                    "author": "[Student Name]",
                    "placeDate": "[City], [Month Year]",
                    "supervisorLabel": "Course",
                    "supervisor": "[Course name]"
                }}),
                frontmatter(
                    "abstract",
                    "Abstract",
                    false,
                    &["[Background, objectives, methods and main results in brief.]"],
                ),
                directory("contents"),
                heading(1, "Introduction"),
                paragraph("[Context of the project, research problem, scope and key terminology.]"),
                heading(1, "Objectives"),
                json!({ "type": "bulletList", "content": [
                    { "type": "listItem", "content": [paragraph("Define a clear research question and its practical relevance.")] },
                    { "type": "listItem", "content": [paragraph("Describe the methods used to collect and analyse evidence.")] },
                    { "type": "listItem", "content": [paragraph("Present findings in a reproducible and accessible format.")] }
                ]}),
                heading(1, "Methodology"),
                paragraph(""),
                heading(1, "Results and Discussion"),
                paragraph(""),
                heading(1, "Conclusion"),
                paragraph(""),
            ]
        }
        other => return Err(format!("Unbekannte Vorlage „{other}“.")),
    };
    // IEEE in der Sprache des Dokuments (deutsche Vorlagen: „IEEE (deutsch)“)
    if settings.bibliography.style == "ieee" {
        settings.bibliography.style =
            crate::core::preamble::ieee_style_for_language(&settings.language).into();
    }
    Ok(Project::new(
        settings,
        json!({ "type": "doc", "content": content }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::export::{export_document, ExportOptions};

    #[test]
    fn all_templates_export_without_warnings() {
        for template in list() {
            let project = build(&template.id).unwrap();
            let exported = export_document(
                &project.document,
                &ExportOptions {
                    settings: &project.settings,
                    custom_preamble: None,
                    addon_preamble: &[],
                },
            );
            assert!(
                exported.latex.contains("\\begin{document}"),
                "{}",
                template.id
            );
            assert!(
                exported.warnings.is_empty(),
                "{}: {:?}",
                template.id,
                exported.warnings
            );
        }
    }
}
