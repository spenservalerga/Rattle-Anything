//! Rattle Anything: port code to Rattle, check it against the original, and gate on proofs.

mod analyze;
mod check;
mod doctor;
mod explain;
mod gate;
mod harness;
mod inputs;
mod lint;
mod mcp;
mod mutate;
mod project;
mod runner;
mod runners;
mod scaffold;
mod selftest;
mod sig;
mod source;
mod strip;
mod wire;

use anyhow::{Result, bail};
use check::Report;
use clap::{Parser, Subcommand};
use project::{Level, Project};
use runners::PortRunner;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "rattle-anything",
    version,
    about = "Port code to Rattle and prove it: record the original, replay it against the port, and gate on matching behavior, checked proofs and a locked contract.",
    after_help = "Start with `rattle-anything analyze .` and `rattle-anything explain loop`."
)]
struct Cli {
    /// Print JSON in place of text.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Rank a repository's functions by readiness for Rattle, with a starting level for each.
    Analyze {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
    /// Create the Rattle crate for one function: port stub, harness, specs, proofs and TASK.md.
    Bridge {
        /// The original's source file (Python, TypeScript/JavaScript or Rust).
        original: Option<PathBuf>,
        /// The function to port.
        function: Option<String>,
        /// The Rattle signature, when it can't be inferred: "fn clamp(x: i64, lo: i64, hi: i64) -> i64".
        #[arg(long)]
        sig: Option<String>,
        /// safe, panic-free, total or correct (0-3). `explain ladder` describes each.
        #[arg(long, default_value = "safe")]
        level: String,
        /// The crate's folder (default: rattle/<function>-rt).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The folder of Rattle's repository (default: $RATTLE_HOME).
        #[arg(long)]
        rattle_home: Option<PathBuf>,
        /// Any command that speaks the wire format, for languages without a built-in harness.
        #[arg(long)]
        original_cmd: Option<String>,
        /// Override the language that the file extension implies.
        #[arg(long)]
        lang: Option<String>,
        /// A struct the signature names, when the source doesn't declare it readably:
        /// "struct Point { x: i32, y: i32 }". Repeat for several.
        #[arg(long = "types", value_name = "DECL")]
        types: Vec<String>,
        /// How many cases `record` draws by default.
        #[arg(long, default_value_t = 200)]
        cases: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Start over in a folder that holds a bridged unit.
        #[arg(long)]
        force: bool,
        /// Rewrite the harness, BUILD files and TASK.md of an existing unit (give its folder).
        #[arg(long, value_name = "DIR", conflicts_with_all = ["original", "function"])]
        refresh: Option<PathBuf>,
        /// Add the function to the project in DIR, as another unit of the same port.
        #[arg(long, value_name = "DIR", conflicts_with_all = ["out", "refresh"])]
        into: Option<PathBuf>,
    },
    /// Run the original on generated (and given) inputs, and save the results as ground truth.
    Record {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long)]
        cases: Option<usize>,
        #[arg(long)]
        seed: Option<u64>,
        /// Real inputs: a JSONL file with one JSON array of arguments per line.
        #[arg(long)]
        inputs: Option<PathBuf>,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Replay the recording against the port and show where they differ.
    Diff {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// auto, rattle, preview or cmd:<command>
        #[arg(long, default_value = "auto")]
        runner: String,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Find Rattle traps in the port, its specs and BUILD file.
    Lint {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Show, lock or check the port's contract.
    Contract {
        #[command(subcommand)]
        action: ContractCmd,
    },
    /// Plant small bugs in the port; each must fail the cases or, with --proofs, the proof.
    Mutate {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "auto")]
        runner: String,
        #[arg(long, default_value_t = 12)]
        max: usize,
        /// Also build each mutant with Rattle: at L3 it must fail to prove.
        #[arg(long)]
        proofs: bool,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Decide whether the port is done.
    Gate {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "auto")]
        runner: String,
        /// How many fresh and perturbed inputs to try.
        #[arg(long, default_value_t = 100)]
        held_out: usize,
    },
    /// Change the level that a unit aims for.
    Level { dir: PathBuf, level: String },
    /// Check the tools for recording, previews and Rattle builds.
    Doctor { dir: Option<PathBuf> },
    /// Docs on each concept: ladder, loop, wire, clauses, runners, gate, rules, python, typescript, rust.
    Explain { topic: Option<String> },
    /// Check that the checks catch planted wrong ports (needs Python and rustc).
    Selftest {
        /// Keep the temporary project.
        #[arg(long)]
        keep: bool,
    },
    /// Serve the same steps as MCP tools over stdio.
    Mcp,
}

#[derive(Subcommand)]
enum ContractCmd {
    /// Print the contract and its lock state.
    Show {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Lock the contract as reviewed. The user's decision: the gate refuses changes after this.
    Lock {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Recorded inputs that the port may leave out of its domain (the original fails there).
        #[arg(long)]
        accept_excluded: Option<usize>,
        /// The unit that --accept-excluded is for, in a project with several (default: the first).
        #[arg(long)]
        unit: Option<String>,
        /// An axiom that //:port may list in BUILD.bazel. Repeat for several.
        #[arg(long)]
        allow_axiom: Vec<String>,
    },
    /// Fail if the contract changed since it was locked.
    Check {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
}

fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
        Ok(Some(report)) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({"ok": report.ok, "result": report.json, "text": report.text})).unwrap());
            } else {
                print!("{}", report.text);
            }
            if !report.ok {
                std::process::exit(1);
            }
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(2);
        }
    }
}

fn run(cli: Cli) -> Result<Option<Report>> {
    Ok(Some(match cli.command {
        Cmd::Analyze { path, limit } => analyze::analyze(&path, limit)?,
        Cmd::Bridge {
            original,
            function,
            sig,
            level,
            out,
            rattle_home,
            original_cmd,
            lang,
            types,
            cases,
            seed,
            force,
            refresh,
            into,
        } => {
            if let Some(dir) = refresh {
                let mut p = Project::load(&dir)?;
                if let Some(h) = rattle_home {
                    p.manifest.rattle_home =
                        Some(std::fs::canonicalize(&h).unwrap_or(h).display().to_string());
                    p.save()?;
                }
                return Ok(Some(scaffold::refresh(&p)?));
            }
            // With --original-cmd, the one positional argument is the function.
            let (original, function) = match (original, function, &original_cmd) {
                (Some(o), None, Some(_)) => (None, o.display().to_string()),
                (o, Some(f), _) => (o, f),
                (Some(_), None, None) => {
                    bail!("name the function to port: rattle-anything bridge FILE FUNCTION")
                }
                (None, None, _) => {
                    bail!("usage: rattle-anything bridge FILE FUNCTION [--level ..]")
                }
            };
            let args = scaffold::BridgeArgs {
                original,
                function,
                lang,
                sig,
                level: Level::parse(&level)?,
                out,
                rattle_home,
                original_cmd: original_cmd
                    .map(|c| c.split_whitespace().map(String::from).collect()),
                types,
                cases,
                seed,
                force,
            };
            match into {
                Some(dir) => scaffold::add_unit(&dir, args)?,
                None => scaffold::bridge(args)?,
            }
        }
        Cmd::Record {
            dir,
            cases,
            seed,
            inputs,
            unit,
        } => {
            let p = Project::load(&dir)?;
            let cases = cases.unwrap_or(p.manifest.cases);
            let seed = seed.unwrap_or(p.manifest.seed);
            check::each_unit(&p, unit.as_deref(), |v| {
                check::record(v, cases, seed, inputs.as_deref())
            })?
        }
        Cmd::Diff { dir, runner, unit } => {
            let p = Project::load(&dir)?;
            let r = PortRunner::parse(&runner, &p)?;
            check::each_unit(&p, unit.as_deref(), |v| check::diff(v, &r))?
        }
        Cmd::Lint { dir } => lint::report(&Project::load(&dir)?)?,
        Cmd::Contract { action } => match action {
            ContractCmd::Show { dir } => gate::show(&Project::load(&dir)?)?,
            ContractCmd::Lock {
                dir,
                accept_excluded,
                unit,
                allow_axiom,
            } => {
                let mut p = Project::load(&dir)?;
                gate::lock(&mut p, accept_excluded, unit.as_deref(), allow_axiom)?
            }
            ContractCmd::Check { dir } => gate::show(&Project::load(&dir)?)?,
        },
        Cmd::Mutate {
            dir,
            runner,
            max,
            proofs,
            unit,
        } => {
            let p = Project::load(&dir)?;
            let r = PortRunner::parse(&runner, &p)?;
            check::each_unit(&p, unit.as_deref(), |v| mutate::run(v, &r, max, proofs))?
        }
        Cmd::Gate {
            dir,
            runner,
            held_out,
        } => {
            let p = Project::load(&dir)?;
            let r = PortRunner::parse(&runner, &p)?;
            gate::gate(
                &p,
                &gate::GateArgs {
                    runner: r,
                    held_out,
                    accept_excluded: None,
                },
            )?
        }
        Cmd::Level { dir, level } => {
            let mut p = Project::load(&dir)?;
            gate::set_level(&mut p, Level::parse(&level)?)?
        }
        Cmd::Doctor { dir } => doctor::doctor(dir.as_deref()),
        Cmd::Explain { topic } => {
            let text = match topic {
                Some(t) => match explain::explain(&t) {
                    Some(x) => x,
                    None => bail!("unknown topic `{t}`\n{}", explain::index()),
                },
                None => explain::index(),
            };
            Report {
                text,
                ok: true,
                json: serde_json::Value::Null,
            }
        }
        Cmd::Selftest { keep } => selftest::run(keep)?,
        Cmd::Mcp => {
            mcp::serve()?;
            return Ok(None);
        }
    }))
}
