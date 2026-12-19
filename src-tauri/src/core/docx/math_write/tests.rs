//! Rundweg LaTeX → OMML → LaTeX (Zufalls-/Grenzfälle in `docx/hardening_tests.rs`).

use super::*;
use crate::core::docx::omml::to_latex;
use crate::core::docx::{xml, Warnings};

fn back(latex: &str) -> String {
    let inner = latex_to_omml(latex).unwrap_or_else(|error| panic!("{latex}: {error}"));
    let document = format!(
        r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">{inner}</m:oMath>"#
    );
    let parsed = xml::parse(&document).expect("gültiges XML");
    let mut warnings = Warnings::default();
    let result = to_latex(parsed.root_element(), &mut warnings);
    assert!(warnings.is_empty(), "{latex}: {:?}", warnings.into_list());
    result
}

#[test]
fn subset_round_trips_identically() {
    for latex in [
        "\\frac{a}{b+1}=x^2",
        "\\sqrt{x}+\\sqrt[3]{y}",
        "\\sum_{k=1}^n \\alpha k",
        "\\int_0^1 f(x)",
        "\\begin{pmatrix}1 & 0 \\\\ 0 & 1\\end{pmatrix}",
        "\\left[ a,b \\right]",
        "\\vec{v}+\\hat{x}",
        "\\lim_{n\\rightarrow\\infty}",
        "\\mathbb{R}",
        "\\text{für alle}x",
        "\\overline{AB}",
        "a-b\\cdot c",
        "x_i^{n+1}",
        "\\sin x",
        "\\begin{cases}x & y \\\\ z & w\\end{cases}",
        "\\underbrace{abc}",
        "E=mc^2",
        "\\mathbf{v}",
    ] {
        assert_eq!(back(latex), latex, "Rundweg");
    }
}

#[test]
fn unknown_commands_and_broken_input_fail() {
    assert_eq!(latex_to_omml("\\foo{x}"), Err("\\foo".to_string()));
    assert!(latex_to_omml("\\frac{a}{b").is_err());
    assert!(latex_to_omml("a}").is_err());
    assert!(latex_to_omml("\\begin{tikzcd}a\\end{tikzcd}").is_err());
    assert!(latex_to_omml(&"{".repeat(500)).is_err());
}

#[test]
fn output_is_escaped() {
    let xml_text = latex_to_omml("a<b\\&\\text{x<y}").expect("ok");
    assert!(xml_text.contains("a&lt;b&amp;"), "{xml_text}");
    assert!(xml_text.contains("x&lt;y"));
}
