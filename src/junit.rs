//! JUnit view of a single gate run. Read the same steps that --json prints.
//! A failure before there are steps is a test error, never an empty green suite.
use crate::check::Report;
use anyhow::{Context, Result, ensure};
use std::fmt::Write;
use std::path::Path;

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\r' | '\t' => out.push(c),
            '\u{fffe}' | '\u{ffff}' => out.push('�'),
            c if c < ' ' => out.push('�'),
            _ => out.push(c),
        }
    }
    out
}

pub fn write(path: &Path, result: &Result<Report>, strict: bool) -> Result<()> {
    let xml = render(result)?;
    // Strict mode must never overwrite a bundle, key, or earlier audit artifact.
    let write = if strict {
        std::fs::File::create_new(path)
            .and_then(|mut file| std::io::Write::write_all(&mut file, xml.as_bytes()))
    } else {
        std::fs::write(path, xml)
    };
    write.with_context(|| format!("writing JUnit report to {}", path.display()))
}

fn render(result: &Result<Report>) -> Result<String> {
    let mut body = String::new();
    let mut failures = 0;
    let mut errors = 0;
    let mut count = 0;
    match result {
        Err(e) => {
            errors = 1;
            count = 1;
            writeln!(
                body,
                r#"  <testcase classname="rattle-anything" name="gate"><error message="Gate could not finish">{}</error></testcase>"#,
                escape(&format!("{e:#}"))
            )?;
        }
        Ok(report) => {
            let gate = &report.json;
            let field = |key: &str| escape(gate[key].as_str().unwrap_or_default());
            writeln!(body, "  <properties>")?;
            for key in ["unit", "level", "runner", "fingerprint", "lock_status"] {
                writeln!(
                    body,
                    r#"    <property name="{key}" value="{}"/>"#,
                    field(key)
                )?;
            }
            writeln!(body, "  </properties>")?;
            let class = field("unit");
            for step in gate["steps"].as_array().context("missing gate steps")? {
                count += 1;
                let name = escape(step["name"].as_str().context("missing step name")?);
                let detail = escape(step["detail"].as_str().context("missing step detail")?);
                writeln!(body, r#"  <testcase classname="{class}" name="{name}">"#)?;
                match step["status"].as_str() {
                    Some("fail") => {
                        failures += 1;
                        writeln!(
                            body,
                            r#"    <failure message="{name} failed">{detail}</failure>"#
                        )?;
                    }
                    Some("note") => writeln!(body, "    <system-out>NOTE: {detail}</system-out>")?,
                    Some("pass") => writeln!(body, "    <system-out>{detail}</system-out>")?,
                    _ => anyhow::bail!("unknown gate step status"),
                }
                writeln!(body, "  </testcase>")?;
            }
            ensure!(
                count > 0 && report.ok == (failures == 0),
                "gate result and steps disagree"
            );
        }
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="rattle-anything" tests="{count}" failures="{failures}" errors="{errors}" skipped="0">
{body}</testsuite>
"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn notes_are_visible_and_diagnostics_are_xml_safe() {
        let report = Report {
            ok: true,
            text: String::new(),
            json: json!({
                "unit":"a & b","runner":"rattle","steps":[
                    {"name":"proofs","status":"pass","detail":"checked"},
                    {"name":"strength","status":"note","detail":"x < y > \"a\"\u{1b}"}
                ]
            }),
        };
        let xml = render(&Ok(report)).unwrap();
        assert!(xml.contains(r#"tests="2" failures="0" errors="0""#));
        assert!(xml.contains("a &amp; b"));
        assert!(xml.contains("NOTE: x &lt; y &gt; &quot;a&quot;�"));
    }
}
