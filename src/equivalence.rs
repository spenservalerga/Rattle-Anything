use crate::{
    check::{self, Report},
    evidence, inputs, lint,
    project::Project,
    relation,
    runner::{self, Case, Outcome},
    runners::{self, PortRunner},
    sig::Signature,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs::OpenOptions, io::Write, path::PathBuf};

#[derive(clap::Args)]
pub struct Equivalence {
    #[command(flatten)]
    relation: relation::Options,
    /// Compare both originals and both built ports on common inputs. Runs trusted code.
    #[arg(long, conflicts_with = "show")]
    originals: bool,
}

fn compare(opts: &relation::Options) -> Result<Value> {
    let project = Project::load(&opts.dir)?;
    let before = evidence::fingerprint(&project)?;
    for finding in lint::lint_project(&project)? {
        ensure!(
            finding.severity != lint::Severity::Error,
            "{}: {}",
            finding.rule,
            finding.message
        );
    }
    let (input, output) = if opts.domain == "bytes" {
        ("&[u8]", "Vec<u8>")
    } else {
        (opts.domain.as_str(), opts.domain.as_str())
    };
    let expected = Signature::parse_with(&format!("fn test(x: {input}) -> {output}"), &[])?;
    let mut values = match opts.domain.as_str() {
        "u8" => (0..=255).map(|i| vec![json!(i)]).collect(),
        "i8" => (-128..=127).map(|i| vec![json!(i)]).collect(),
        "bool" => vec![vec![json!(false)], vec![json!(true)]],
        _ => inputs::generate(&expected, 256, 1, &check::gen_options(&project)),
    };
    values.sort_by_cached_key(|args| inputs::key(&expected, args));
    values.dedup();
    ensure!(!values.is_empty(), "no common inputs");
    let cases: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(i, args)| Case { id: i as u64, args })
        .collect();
    let mut sources = Vec::new();
    let mut reference = None;
    for name in [&opts.first, &opts.second] {
        let view = project.views(Some(name))?.remove(0);
        let sig = view.sig()?;
        ensure!(
            sig.name == *name
                && sig.params.len() == 1
                && !sig.params[0].mutable
                && sig.params[0].ty == expected.params[0].ty
                && sig.ret == expected.ret
                && !sig.reads_files
                && sig.generic.is_none(),
            "unit {name} does not match the relation domain"
        );
        let original = runner::run(&runners::original(&view)?, &sig, &cases)?;
        let port = runner::run(&runners::port(&view, &PortRunner::Rattle)?, &sig, &cases)?;
        for case in &cases {
            let actual = original.get(&case.id).context("missing original output")?;
            ensure!(
                matches!(actual, Outcome::Ok(_)) && Some(actual) == port.get(&case.id),
                "{name} failed or did not match its Rattle port on shared input {}",
                case.id
            );
        }
        if let Some(previous) = &reference {
            ensure!(*previous == original, "originals disagree")
        } else {
            reference = Some(original)
        }
        sources.push(json!({"unit":name,"language":view.manifest.original.lang}));
    }
    ensure!(
        evidence::fingerprint(&Project::load(&opts.dir)?)? == before,
        "project changed during comparison"
    );
    Ok(json!({"sources":sources,"matched":cases.len(),"fingerprint":before}))
}

pub fn run(args: Equivalence) -> Result<Report> {
    let opts = args.relation;
    let baseline = if args.originals {
        ensure!(
            opts.first != opts.second,
            "select two distinct original units"
        );
        Some(evidence::fingerprint(&Project::load(&opts.dir)?)?)
    } else {
        None
    };
    let mut report = relation::prove(&opts, true)?;
    if report.ok && args.originals {
        match compare(&opts) {
            Ok(result) => {
                ensure!(
                    result["fingerprint"].as_str() == baseline.as_deref(),
                    "project changed between the proof and comparison"
                );
                report.text.push_str(&format!("Both originals and both ports matched on {} common inputs. The originals were tested only.\n",result["matched"]));
                report.json["comparison"] = result;
            }
            Err(e) => {
                report.ok = false;
                report
                    .text
                    .push_str(&format!("Original comparison failed: {e:#}\n"));
                report.json["comparison"] = json!({"error":format!("{e:#}")});
            }
        }
    }
    Ok(report)
}

pub fn library(install: Option<PathBuf>) -> Result<Report> {
    let src = include_str!("library.rt");
    let text = if let Some(dir) = &install {
        let srcdir = dir.join("src");
        ensure!(
            srcdir.symlink_metadata()?.is_dir(),
            "expected a real src directory"
        );
        let path = srcdir.join("ra_library.rt");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(src.as_bytes())?;
        format!(
            "Wrote {}. Add mod ra_library; to src/lib.rt and run your proof checks.\n",
            path.display()
        )
    } else {
        src.to_owned()
    };
    Ok(Report {
        ok: true,
        json: json!({"source":src,"installed":install}),
        text,
    })
}
