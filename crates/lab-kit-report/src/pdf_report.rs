// SPDX-License-Identifier: Apache-2.0
//! Text PDF using the standard Helvetica fonts. No PDF parser is linked.

use std::io::Write;

use crate::json_report::ConformanceJsonReport;
use crate::ReportError;

pub fn write_pdf(
    report: &ConformanceJsonReport,
    path: &std::path::Path,
) -> Result<(), ReportError> {
    let mut lines = vec![
        (
            true,
            "Ferrum Lab Kit — GA4GH Conformance Summary".to_string(),
            14.0,
        ),
        (false, String::new(), 10.0),
        (false, format!("Lab: {}", report.lab_name), 10.0),
        (false, format!("Generated: {}", report.generated_at), 10.0),
        (true, "Services exercised".into(), 11.0),
    ];
    for service in &report.enabled_services {
        lines.push((false, format!("- {service}"), 10.0));
    }
    lines.push((true, "Per-service results".into(), 11.0));
    for result in &report.results {
        let status = if result.passed { "PASS" } else { "FAIL" };
        lines.push((false, format!("{} — {status}", result.service), 10.0));
    }
    lines.push((
        true,
        format!(
            "Overall: {}",
            if report.overall_pass {
                "PASS"
            } else {
                "FAIL (see next steps)"
            }
        ),
        11.0,
    ));
    lines.push((true, "Next steps".into(), 11.0));
    for step in &report.next_steps {
        for line in wrap_line(step, 95) {
            lines.push((false, line, 9.0));
        }
    }

    let pages = paginate(&lines);
    let bytes = render_pdf(&pages);
    let mut file = std::fs::File::create(path).map_err(ReportError::Io)?;
    file.write_all(&bytes).map_err(ReportError::Io)?;
    Ok(())
}

fn wrap_line(s: &str, width: usize) -> Vec<String> {
    if s.chars().count() <= width {
        return vec![s.to_string()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in s.split_whitespace() {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut current));
        }
        if current.is_empty() {
            if word.chars().count() > width {
                let mut chunk = String::new();
                for ch in word.chars() {
                    if chunk.chars().count() >= width {
                        lines.push(std::mem::take(&mut chunk));
                    }
                    chunk.push(ch);
                }
                current = chunk;
            } else {
                current = word.to_string();
            }
        } else {
            current.push(' ');
            current.push_str(word);
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn paginate(lines: &[(bool, String, f32)]) -> Vec<Vec<(bool, String, f32)>> {
    let mut pages = Vec::new();
    let mut page = Vec::new();
    let mut y = 800.0_f32;
    for line in lines {
        if y < 56.0 {
            pages.push(std::mem::take(&mut page));
            y = 800.0;
        }
        page.push(line.clone());
        y -= 14.0;
    }
    if !page.is_empty() {
        pages.push(page);
    }
    if pages.is_empty() {
        pages.push(Vec::new());
    }
    pages
}

fn pdf_text(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '\\' | '(' | ')' => {
                out.push('\\');
                out.push(ch);
            }
            ' '..='~' => out.push(ch),
            _ => out.push('?'),
        }
    }
    out
}

fn render_pdf(pages: &[Vec<(bool, String, f32)>]) -> Vec<u8> {
    let page_count = pages.len();
    let font_regular = 3 + page_count * 2;
    let font_bold = font_regular + 1;
    let mut objects: Vec<Vec<u8>> = Vec::new();

    let mut kids = String::new();
    for index in 0..page_count {
        let page_id = 3 + index * 2;
        if index > 0 {
            kids.push(' ');
        }
        kids.push_str(&format!("{page_id} 0 R"));
    }
    objects.push("<< /Type /Catalog /Pages 2 0 R >>".to_string().into_bytes());
    objects.push(format!("<< /Type /Pages /Kids [{kids}] /Count {page_count} >>").into_bytes());

    for page in pages {
        let mut stream = String::from("BT\n");
        let mut y = 800.0_f32;
        for (bold, text, size) in page {
            let font = if *bold { "/F2" } else { "/F1" };
            stream.push_str(&format!(
                "{font} {size:.1} Tf\n1 0 0 1 56 {y:.1} Tm\n({}) Tj\n",
                pdf_text(text)
            ));
            y -= 14.0;
        }
        stream.push_str("ET\n");
        let content = format!("<< /Length {} >>\nstream\n{stream}endstream", stream.len());
        let page_obj = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents {} 0 R /Resources << /Font << /F1 {font_regular} 0 R /F2 {font_bold} 0 R >> >> >>",
            objects.len() + 2
        );
        objects.push(page_obj.into_bytes());
        objects.push(content.into_bytes());
    }

    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    objects.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>".to_vec());

    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        let header = format!("{} 0 obj\n", index + 1);
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    let xref_header = format!("xref\n0 {}\n", objects.len() + 1);
    out.extend_from_slice(xref_header.as_bytes());
    out.extend_from_slice(b"0000000000 65535 f \n");
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json_report::{ConformanceJsonReport, ServiceResultRow};

    #[test]
    fn report_pdf_is_a_pdf_containing_the_lab_name() {
        let report = ConformanceJsonReport {
            lab_name: "Bench Lab".into(),
            generated_at: "2026-12-06T00:00:00Z".into(),
            enabled_services: vec!["drs".into()],
            results: vec![ServiceResultRow {
                service: "drs".into(),
                passed: true,
                executed_tests: 1,
                skipped_tests: 0,
                detail: None,
            }],
            overall_pass: true,
            had_executed_checks: true,
            next_steps: vec!["Keep the recorded run.".into()],
        };
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("report.pdf");
        write_pdf(&report, &path).expect("pdf");
        let bytes = std::fs::read(&path).expect("read");
        assert!(bytes.starts_with(b"%PDF-1.4"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Bench Lab"));
        assert!(text.contains("%%EOF"));
    }
}
