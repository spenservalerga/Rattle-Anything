//! Ask Rattle to prove a relation in a private copy of a port, with a fixed build rule.
use crate::{check::Report, lint, project::Level, runners, source};
use anyhow::{Context, Result, ensure};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(clap::Args)]
pub struct Options {
    /// Trusted Rattle package containing src/lib.rt.
    pub dir: PathBuf,
    /// First unary function in src/lib.rt.
    pub first: String,
    /// Second unary function in src/lib.rt.
    pub second: String,
    /// Input domain. Use bytes for &[u8] to Vec<u8> functions.
    #[arg(long,default_value="u8",value_parser=["u8","u16","u32","u64","i8","i16","i32","i64","bool","bytes"])]
    pub domain: String,
    /// Print the proposed theorem without running a build.
    #[arg(long)]
    pub show: bool,
}

fn identifier(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The theorem goes in a module of its own, which sees none of the port's names. So the `u8` or `Vec` that it
/// states is Rust's, even in a port with a type of that name, whose functions then don't fit it.
fn theorem(opts: &Options, equivalent: bool) -> Result<String> {
    ensure!(
        identifier(&opts.first) && identifier(&opts.second),
        "use simple function names"
    );
    let (first, second) = (&opts.first, &opts.second);
    let domain = opts.domain.as_str();
    let (arg, out, expect, borrow) = if domain == "bytes" {
        ("&[u8]", "Vec<u8>", "input.now", "&")
    } else {
        (domain, domain, "input", "")
    };
    let function = if equivalent {
        format!(
            "    pub fn ra_equivalent(input: {arg}) -> ({out}, {out})
        ensures {{ result.0 ≡ result.1 }}
    {{
        (super::{first}(input), super::{second}(input))
    }}
"
        )
    } else {
        format!(
            "    pub fn ra_roundtrip(input: {arg}) -> {out}
        ensures {{ result ≡ {expect} }}
    {{
        let encoded = super::{first}(input);
        super::{second}({borrow}encoded)
    }}
"
        )
    };
    Ok(format!("mod ra_relation {{\n    #[total]\n{function}}}\n"))
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn copy_sources(from: &Path, to: &Path, digest: &mut Sha256) -> Result<()> {
    ensure!(
        from.symlink_metadata()?.is_dir(),
        "expected directory {}",
        from.display()
    );
    fs::create_dir(to)?;
    let mut files = fs::read_dir(from)?.collect::<std::io::Result<Vec<_>>>()?;
    files.sort_by_key(|f| f.file_name());
    for file in files {
        let name = file.file_name();
        let name = name.to_str().context("non-UTF8 name")?;
        let kind = file.file_type()?;
        ensure!(!kind.is_symlink(), "linked proof input {name}");
        digest.update(name.as_bytes());
        digest.update([0]);
        if kind.is_dir() {
            digest.update([1]);
            copy_sources(&file.path(), &to.join(name), digest)?;
            digest.update([2]);
            continue;
        }
        ensure!(kind.is_file(), "special file {name}");
        let path = file.path();
        let Some(ext @ ("rt" | "rs" | "antt")) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        let text = fs::read_to_string(&path)?;
        let findings = if ext == "antt" {
            lint::lint_antt(name, &text, false)
        } else {
            lint::lint_source(name, &text, ext == "rt", Level::Safe)
        };
        for f in findings {
            ensure!(
                f.severity != lint::Severity::Error,
                "{} {} line {}: {}",
                f.rule,
                name,
                f.line,
                f.message
            );
        }
        digest.update([3]);
        digest.update((text.len() as u64).to_le_bytes());
        digest.update(text.as_bytes());
        fs::write(to.join(name), text)?;
    }
    Ok(())
}

pub fn prove(opts: &Options, equivalent: bool) -> Result<Report> {
    let proof = theorem(opts, equivalent)?;
    let property = if equivalent {
        "equivalence"
    } else {
        "the round trip"
    };
    if opts.show {
        return Ok(Report {
            ok: true,
            text: proof.clone(),
            json: json!({"proved":false,"executed":false,"theorem":proof}),
        });
    }
    runners::needs_bazel()?;
    let dir = opts.dir.canonicalize()?;
    ensure!(
        dir.ancestors().any(|p| p.join("MODULE.bazel").is_file()),
        "refresh the Rattle workspace before checking a relation"
    );
    let tmp = dir.join(format!("ra_relation_{}", std::process::id()));
    fs::create_dir(&tmp)?;
    let work = Scratch(tmp);
    let mut digest = Sha256::new();
    for sub in ["src", "specs", "lemmas", "proofs"] {
        let source = dir.join(sub);
        if source.try_exists()? {
            digest.update(sub.as_bytes());
            digest.update([0]);
            copy_sources(&source, &work.0.join(sub), &mut digest)?;
        }
    }
    let root = work.0.join("src/lib.rt");
    let src = fs::read_to_string(&root).context("expected src/lib.rt")?;
    for name in [&opts.first, &opts.second] {
        source::find_unit(&src, name)
            .with_context(|| format!("missing function {name} in src/lib.rt"))?;
    }
    fs::write(root, format!("{src}\n{proof}"))?;
    const BUILD: &str = "load(\"@rattle//bazel:rules.bzl\", \"rattle_library\")\nrattle_library(name=\"port\", deps=[\"@rattle//library/std\"])\n";
    fs::write(work.0.join("BUILD.bazel"), BUILD)?;
    digest.update(proof.as_bytes());
    digest.update(BUILD.as_bytes());
    let snapshot = crate::checksum::finish(digest);
    let (built, log) = runners::bazel_build(&work.0, &runners::port_label(&work.0))?;
    let ok = built && !log.to_lowercase().contains("axiom");
    let message = if ok {
        format!(
            "Rattle proved {property} on {}. This result covers the Rattle functions only.\n",
            opts.domain
        )
    } else {
        format!("Relation unproved.\n{log}\n")
    };
    Ok(Report {
        ok,
        text: format!("{proof}\n{message}"),
        json: json!({"proved":ok,"executed":true,"domain":opts.domain,"first":opts.first,"second":opts.second,"theorem":proof,"snapshot":snapshot,"runner":"rattle"}),
    })
}
