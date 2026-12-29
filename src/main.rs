//! Rattle Anything: port code to Rattle, check it against the original, and gate on proofs.

mod analyze;
mod assurance;
mod bugs;
mod check;
mod checksum;
mod dependencies;
mod doctor;
mod domain;
mod equivalence;
mod evidence;
mod explain;
mod gate;
mod generics;
mod goals;
mod harness;
mod imports;
mod improve;
mod inputs;
mod junit;
mod lacks;
mod lint;
mod maintain;
mod mcp;
mod mutate;
mod native;
mod new;
mod objects;
mod package;
mod portfolio;
mod program;
mod project;
mod prove;
mod reach;
mod relation;
mod resources;
mod review;
mod runner;
mod runners;
mod sandbox;
mod scaffold;
mod selftest;
mod setup;
mod shell;
mod sig;
mod sign;
mod source;
mod status;
mod strength;
mod stress;
mod strip;
mod toolchain;
mod trust;
mod wire;
mod writer;

use anyhow::{Result, bail};
use check::Report;
use clap::{Parser, Subcommand};
use project::{Level, Project};
use runners::PortRunner;
use std::path::{Path, PathBuf};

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
    /// Use Bazel's local workspace only or share the disk cache between ports.
    #[arg(long, value_enum, global = true)]
    cache_mode: Option<resources::Mode>,
    /// Stream Bazel progress with elapsed seconds to stderr.
    #[arg(long, global = true)]
    progress: bool,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Cmd {
    /// Prove two Rattle functions agree and optionally test their originals on shared inputs.
    Equivalent(equivalence::Equivalence),
    /// Print the reusable Rattle primitives or install a new src/ra_library.rt file.
    ProofLibrary {
        #[arg(long)]
        install: Option<PathBuf>,
    },
    /// Prove that the second function reverses the first over an entire input domain.
    Roundtrip(relation::Options),
    /// Plan or execute an inventory of Rattle ports, host tests and verification gaps.
    VerifyProject(portfolio::Options),
    /// Rank a repository's functions by readiness for Rattle, with a starting level for each.
    Analyze {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, default_value_t = 25)]
        limit: usize,
    },
    /// Create the Rattle crate for a function, a method, a whole file or a program: port stub, harness, specs, proofs and TASK.md.
    Bridge {
        /// The original's source file (Python, TypeScript/JavaScript or Rust).
        original: Option<PathBuf>,
        /// The function to port.
        function: Option<String>,
        /// The Rattle signature, when it can't be inferred: "fn clamp(x: i64, lo: i64, hi: i64) -> i64".
        /// With --all, repeat it for each function that needs one.
        #[arg(long)]
        sig: Vec<String>,
        /// safe, panic-free, total or correct (0-3). `explain ladder` describes each.
        #[arg(long, default_value = "safe")]
        level: String,
        /// The crate's folder (default: rattle/<function>-rt).
        #[arg(long)]
        out: Option<PathBuf>,
        /// The folder of Rattle's repository (default: $RATTLE_HOME, or the installed toolchain).
        #[arg(long)]
        rattle_home: Option<PathBuf>,
        /// Any command that speaks the wire format, for languages without a built-in harness.
        #[arg(long)]
        original_cmd: Option<String>,
        /// Override the language that the file extension implies.
        #[arg(long)]
        lang: Option<String>,
        /// A struct or enum the signature names, when the source doesn't declare it readably:
        /// "struct Point { x: i32, y: i32 }" or "enum Dir { Up, Down }". Repeat for several.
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
        /// Port a whole program: stdin and arguments in, stdout and exit status out. The
        /// positional name after FILE, if any, names the unit (default: the file's stem).
        #[arg(long)]
        program: bool,
        /// The command that runs the original program, when its extension doesn't say:
        /// "ruby wc.rb". Implies --program.
        #[arg(long, value_name = "CMD")]
        program_cmd: Option<String>,
        /// An argument list to try every generated input with, as one string: "-l -w".
        /// Repeat for several (default: no arguments).
        #[arg(long = "args", value_name = "ARGS", allow_hyphen_values = true)]
        program_args: Vec<String>,
        /// The program takes and prints raw bytes, which needn't be UTF-8. Implies --program.
        #[arg(long)]
        bytes: bool,
        /// Port and compare what the program prints on stderr too. Implies --program.
        #[arg(long)]
        errors: bool,
        /// The program reads files that its arguments name, which are part of each case. Implies
        /// --bytes and --errors.
        #[arg(long)]
        files: bool,
        /// Port every top-level function in FILE whose signature can be inferred, as units of
        /// one project (default folder: rattle/<file stem>-rt; with --into, that project).
        #[arg(long, conflicts_with_all = ["function", "refresh", "program", "program_cmd", "bytes", "errors", "files", "original_cmd"])]
        all: bool,
    },
    /// Internal: run a program once for each case on stdin (wire format), for program units.
    #[command(hide = true)]
    ProgramHarness {
        /// Seconds that one run may take.
        #[arg(long, default_value_t = 10.0)]
        timeout: f64,
        #[arg(long, default_value_t = 4)]
        jobs: usize,
        /// Its input, arguments and output are bytes, not text.
        #[arg(long)]
        bytes: bool,
        /// Its error output is part of the answer.
        #[arg(long)]
        errors: bool,
        /// Each case has files, which it is run among.
        #[arg(long)]
        files: bool,
        #[arg(last = true, required = true)]
        cmd: Vec<String>,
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
        /// Don't look for inputs that reach more of the original's lines.
        #[arg(long)]
        no_search: bool,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
        /// For a whole program: an argument list to add to the project and record with, as one
        /// string (repeatable). The first keeps the run with no arguments as a list of its own.
        #[arg(long = "args", allow_hyphen_values = true)]
        program_args: Vec<String>,
    },
    /// Find where the original itself goes wrong, which a port would copy: crashes, endless loops, numbers that wrap around,
    /// and in C, memory errors. For you to decide what the port does there.
    Bugs {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// How many new inputs to try, besides the recorded ones.
        #[arg(long, default_value_t = 300)]
        cases: usize,
        #[arg(long)]
        seed: Option<u64>,
        /// Real inputs to try too: a JSONL file with one JSON array of arguments per line.
        #[arg(long)]
        inputs: Option<PathBuf>,
        /// Another implementation of the same function, which answers every input too: FILE, FILE:FUNCTION or
        /// "cmd:COMMAND" for a program that speaks the wire format.
        #[arg(long, value_name = "FILE[:FUNCTION]")]
        against: Option<String>,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Replay the recording against the port and show where they differ.
    Diff {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// auto, rattle, unproved, preview or cmd:<command>
        #[arg(long, default_value = "auto")]
        runner: String,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Try what the proofs leave out: whether rustc's build of the port answers as Rattle's does, and how much stack it takes.
    Stress {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// How many new inputs to try, besides the recorded ones and those that the search finds.
        #[arg(long, default_value_t = 2000)]
        cases: usize,
        #[arg(long)]
        seed: Option<u64>,
        /// Real inputs to try too: a JSONL file with one JSON array of arguments per line.
        #[arg(long)]
        inputs: Option<PathBuf>,
        /// Rattle's side: auto, rattle, unproved or cmd:<command>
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
    /// List what Rattle can't prove yet, in seconds. Not a verdict: the gate's build is.
    Goals {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Show one function's goals whole, with the facts they may use and how to answer them.
        #[arg(long, value_name = "NAME")]
        function: Option<String>,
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
        /// Restrict sites to a reachable source file, for example src/rules.rt.
        #[arg(long)]
        file: Option<String>,
        /// Also build each mutant with Rattle: at L3 it must fail to prove.
        #[arg(long)]
        proofs: bool,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Take the port as it is now for a new version if Rattle proves it and it is faster than the last one. If not, put
    /// the last one back. With --with, a command (an AI, say) rewrites the port first. Without --at, --note or --with,
    /// show every try so far.
    Improve {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// What to time it on: a JSON array of the arguments, such as '[1000000]' (default: the last one).
        #[arg(long, value_name = "ARGUMENTS")]
        at: Option<String>,
        /// A few words on what is new in this version, for the log.
        #[arg(long)]
        note: Option<String>,
        /// A command that rewrites the port, run in its folder. It reads what to do on stdin, and the last line that it
        /// prints is the note.
        #[arg(long, value_name = "COMMAND")]
        with: Option<String>,
        /// How often to run that command and judge what it wrote.
        #[arg(long, default_value_t = 1)]
        rounds: usize,
        /// The unit to time, of a project with several (default: the first).
        #[arg(long)]
        unit: Option<String>,
        /// Only `rattle` checks proofs, so only it can keep a version.
        #[arg(long, default_value = "auto")]
        runner: String,
    },
    /// Have a command (an AI, say) answer the goals that Rattle can't prove by itself, round after round, until the
    /// whole gate passes. It may change `proofs/` and nothing else, least of all the contract. Without --with, show
    /// what it would be told.
    Prove {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The command, run in the port's folder. It reads what is open on stdin, writes in `proofs/`, and the last line
        /// that it prints is its note.
        #[arg(long, value_name = "COMMAND")]
        with: Option<String>,
        /// How often to run it, until the port is proved.
        #[arg(long, default_value_t = 5)]
        rounds: usize,
        /// How many minutes one round may take.
        #[arg(long, default_value_t = 30)]
        minutes: u64,
        /// Let it change `src/` too, but not the contract there.
        #[arg(long)]
        code: bool,
    },
    /// Replay the recorded inputs against upstream and the preview port without replacing them.
    Maintain {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Stage proposed recordings and a report in a new directory for review.
        #[arg(long, value_name = "DIR")]
        output: Option<PathBuf>,
    },
    /// Decide whether the port is done.
    Gate {
        #[arg(default_value = ".")]
        dir: PathBuf,
        #[arg(long, default_value = "auto")]
        runner: String,
        /// Maximum number of distinct inputs outside the recording to try per unit.
        #[arg(long, default_value_t = 100)]
        held_out: usize,
        /// Public keys, one of which has to have signed the lock (default: the file that
        /// RATTLE_ANYTHING_SIGNERS names, if any). Keep it outside the port's repository.
        #[arg(long, value_name = "FILE")]
        signers: Option<PathBuf>,
        #[command(flatten)]
        policy: assurance::Strict,
        /// Write a JUnit XML report for CI, including failures and setup errors.
        #[arg(long, value_name = "FILE")]
        junit: Option<PathBuf>,
    },
    /// Verify signed evidence against this snapshot and an independently recorded head.
    Evidence(assurance::Verify),
    /// Change the level that a unit aims for.
    Level { dir: PathBuf, level: String },
    /// One page on what the port's proofs rest on: what Rattle proved, what only tests show, what a
    /// person agreed to, and what is taken on trust.
    Trust {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Public keys, one of which has to have signed the lock (default: the file that
        /// RATTLE_ANYTHING_SIGNERS names, if any). Keep it outside the port's repository.
        #[arg(long, value_name = "FILE")]
        signers: Option<PathBuf>,
    },
    /// Where a port stands: each unit's recording and port, the last diff and gate, the lock,
    /// and the next step.
    Status {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Build a program written in Rattle from scratch, with no proof checked.
    Build {
        /// The file with `fn main`: .rs in Rattle's Rust dialect, or .rt.
        file: PathBuf,
        /// The program to write (default: the file's name without its extension, in this folder).
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// Optimize.
        #[arg(long)]
        release: bool,
    },
    /// Build such a program and run it, with no proof checked.
    #[command(override_usage = "rattle-anything run [--release] FILE [ARGS]...")]
    Run {
        /// Optimize.
        #[arg(long)]
        release: bool,
        /// The file with `fn main`, then the program's own arguments, which may start with `-`.
        // One list, so that no flag after the file is taken for one of ours.
        #[arg(
            value_name = "FILE [ARGS]",
            required = true,
            trailing_var_arg = true,
            allow_hyphen_values = true
        )]
        program: Vec<String>,
    },
    /// Check the tools for recording, previews and Rattle builds.
    Doctor {
        dir: Option<PathBuf>,
        /// Require a proof-ready toolchain and estimated cold build space.
        #[arg(long)]
        ci: bool,
    },
    /// Inspect the shared Bazel disk cache or remove its generated entries.
    Cache {
        #[command(subcommand)]
        command: CacheCmd,
    },
    /// Docs on each concept: ladder, loop, wire, clauses, runners, gate, rules, proofs, writing, python, typescript, rust, c, go.
    Explain { topic: Option<String> },
    /// Check that the checks catch planted wrong ports (needs Python and rustc).
    Selftest {
        /// Keep the temporary project.
        #[arg(long)]
        keep: bool,
    },
    /// Run this CLI on a disposable copy with no network (Linux, bubblewrap).
    Sandbox(sandbox::Options),
    /// Serve embedded documentation over stdio. Full tools require explicit trust.
    Mcp {
        /// Allow project access, file changes and command execution as this user.
        #[arg(long)]
        trusted: bool,
    },
    /// Add the MCP server and the skill to the coding agents on this machine (Claude Code, Codex,
    /// Cursor, Gemini CLI, OpenCode), or take them out with --remove.
    Setup {
        /// Only this agent; repeat for more (default: every agent found).
        #[arg(long = "agent", value_enum)]
        agents: Vec<setup::Agent>,
        /// Take the server and the skill out again.
        #[arg(long)]
        remove: bool,
        /// Say what would change, and write nothing.
        #[arg(long)]
        dry_run: bool,
        /// The program the agents run with `mcp` (default: this executable's path).
        #[arg(long)]
        command: Option<String>,
        /// Give the agents every MCP tool, not only the docs: they can change files and run code as you. A later
        /// setup keeps this, until --remove.
        #[arg(long, conflicts_with = "remove")]
        trusted: bool,
    },
    /// Install Rattle's source and its compiler, already built, to check proofs with.
    Toolchain {
        #[command(subcommand)]
        command: ToolchainCmd,
    },
}

#[derive(Subcommand)]
enum ToolchainCmd {
    /// Download the version of Rattle that this release supports, check it, and install it.
    Install {
        /// The compiler, or the archive with it: an https URL or a file (default: this project's build).
        #[arg(long)]
        from: Option<String>,
        /// Say what would be installed, and write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Say where the toolchain is, and check that it is as it was installed.
    Status,
    /// Print the folder that the other commands use, RATTLE_HOME's if it is set: it holds
    /// rattle/build/rattle (the compiler), rattle/library, rattle/docs and skills/.
    Path,
}

#[derive(Subcommand)]
enum ContractCmd {
    /// Replace the local dependency selection for every unit. Leaves approval to the user.
    #[command(group(clap::ArgGroup::new("selection").required(true).multiple(true)))]
    Track {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Discover sources and manifests in each local package.
        #[arg(long, group = "selection")]
        auto: bool,
        /// Also track a file relative to the current directory. Repeat for several.
        #[arg(long, group = "selection", value_name = "FILE")]
        include: Vec<PathBuf>,
        /// Return to tracking just the named originals and commands.
        #[arg(long, group = "selection", conflicts_with_all = ["auto", "include"])]
        clear: bool,
    },
    /// Print the contract and its lock state.
    Show {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// The contract in plain words, with examples and what else it would accept, to read before
    /// locking it.
    Review {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// One unit of a project with several (default: every unit).
        #[arg(long)]
        unit: Option<String>,
    },
    /// Lock the contract as reviewed. The user's decision: the gate refuses changes after this.
    Lock {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Recorded inputs that the port may leave out of its domain (the original fails, times
        /// out or overflows there).
        #[arg(long)]
        accept_excluded: Option<usize>,
        /// Recorded inputs that the original answers but the port's `requires` may refuse.
        #[arg(long)]
        accept_refused: Option<usize>,
        /// The unit that --accept-excluded and --accept-refused are for, in a project with
        /// several (default: the first).
        #[arg(long)]
        unit: Option<String>,
        /// An axiom that //:port may list in BUILD.bazel. Repeat for several.
        #[arg(long)]
        allow_axiom: Vec<String>,
    },
    /// Sign the lock with your SSH key, to show that you agreed and not just anyone who can edit
    /// the port. The user's to run, with a key that no agent can use.
    #[command(group(clap::ArgGroup::new("how").required(true)))]
    Sign {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// The key, as for `ssh -i`. ssh-keygen asks for its passphrase or touch.
        #[arg(long, group = "how")]
        key: Option<PathBuf>,
        /// Print the text to sign, for a key on another device.
        #[arg(long, group = "how")]
        print: bool,
        /// The signature that `ssh-keygen -Y sign -n rattle-anything` made of that text.
        #[arg(long, value_name = "FILE", group = "how")]
        signature: Option<PathBuf>,
    },
    /// Fail if the contract changed since it was locked.
    Check {
        #[arg(default_value = ".")]
        dir: PathBuf,
        /// Public keys, one of which has to have signed the lock (default: the file that
        /// RATTLE_ANYTHING_SIGNERS names, if any). Keep it outside the port's repository.
        #[arg(long, value_name = "FILE")]
        signers: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum CacheCmd {
    /// Report stored bytes and free space.
    Status,
    /// Preview removals. Only use on an idle, trusted, private cache.
    Clean {
        /// Remove shared Bazel action and content entries.
        #[arg(long)]
        apply: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    let json = cli.json;
    resources::configure(cli.cache_mode, cli.progress);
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
        Cmd::Equivalent(opts) => equivalence::run(opts)?,
        Cmd::ProofLibrary { install } => equivalence::library(install)?,
        Cmd::Roundtrip(opts) => relation::prove(&opts, false)?,
        Cmd::VerifyProject(opts) => portfolio::verify(opts)?,
        Cmd::Analyze { path, limit } => analyze::analyze(&path, limit)?,
        Cmd::ProgramHarness {
            timeout,
            jobs,
            bytes,
            errors,
            files,
            cmd,
        } => {
            let shape = program::Shape::new(bytes, errors, files);
            program::serve(
                &cmd,
                shape,
                std::time::Duration::from_secs_f64(timeout),
                jobs,
            )?;
            return Ok(None);
        }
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
            program,
            program_cmd,
            program_args,
            bytes,
            errors,
            files,
            all,
        } => {
            let shape = program::Shape::new(bytes, errors, files);
            if all {
                let args = scaffold::BridgeArgs {
                    original,
                    function: String::new(),
                    lang,
                    sig: None,
                    level: Level::parse(&level)?,
                    out,
                    rattle_home,
                    original_cmd: None,
                    types,
                    cases,
                    seed,
                    force,
                    program: false,
                    program_cmd: None,
                    program_args: vec![],
                    shape,
                };
                return Ok(Some(scaffold::bridge_all(args, into, &sig)?));
            }
            if sig.len() > 1 {
                bail!(
                    "--sig takes one signature, except with --all, where each names its function"
                );
            }
            let sig = sig.into_iter().next();
            if let Some(dir) = refresh {
                let mut p = Project::load(&dir)?;
                if let Some(h) = rattle_home {
                    p.manifest.rattle_home =
                        Some(std::fs::canonicalize(&h).unwrap_or(h).display().to_string());
                    p.save()?;
                }
                return Ok(Some(scaffold::refresh(&p)?));
            }
            let program = program || program_cmd.is_some() || bytes || errors || files;
            let program_cmd: Option<Vec<String>> =
                program_cmd.map(|c| c.split_whitespace().map(String::from).collect());
            // A program's name is optional; with only --program-cmd, the positional is the name.
            let (original, function) = if program {
                match (original, function, &program_cmd) {
                    (Some(o), None, Some(_)) if !o.exists() => (None, o.display().to_string()),
                    (Some(o), Some(f), _) => (Some(o), f),
                    (Some(o), None, _) => {
                        let name = scaffold::program_name(&o);
                        (Some(o), name)
                    }
                    (None, _, _) => bail!(
                        "usage: rattle-anything bridge FILE --program [NAME], or bridge --program-cmd CMD NAME"
                    ),
                }
            } else {
                // With --original-cmd, the one positional argument is the function.
                match (original, function, &original_cmd) {
                    (Some(o), None, Some(_)) => (None, o.display().to_string()),
                    (o, Some(f), _) => (o, f),
                    (Some(_), None, None) => {
                        bail!("name the function to port: rattle-anything bridge FILE FUNCTION")
                    }
                    (None, None, _) => {
                        bail!("usage: rattle-anything bridge FILE FUNCTION [--level ..]")
                    }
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
                program,
                program_cmd,
                program_args: program_args
                    .iter()
                    .map(|a| a.split_whitespace().map(String::from).collect())
                    .collect(),
                shape,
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
            no_search,
            unit,
            program_args,
        } => {
            let mut p = Project::load(&dir)?;
            if !program_args.is_empty() {
                let lists: Vec<Vec<String>> = program_args
                    .iter()
                    .map(|a| a.split_whitespace().map(String::from).collect())
                    .collect();
                p.add_program_args(unit.as_deref(), &lists)?;
                p.save()?;
            }
            let cases = cases.unwrap_or(p.manifest.cases);
            let seed = seed.unwrap_or(p.manifest.seed);
            check::each_unit(&p, unit.as_deref(), |v| {
                check::record(v, cases, seed, inputs.as_deref(), !no_search)
            })?
        }
        Cmd::Bugs {
            dir,
            cases,
            seed,
            inputs,
            against,
            unit,
        } => {
            let p = Project::load(&dir)?;
            let look = bugs::Look {
                count: cases,
                seed: seed.unwrap_or(p.manifest.seed),
                given: inputs.as_deref(),
                against: against.as_deref(),
            };
            if against.is_some() && unit.is_none() && p.views(None)?.len() > 1 {
                anyhow::bail!("say which function `--against` is for, with `--unit NAME`");
            }
            check::each_unit(&p, unit.as_deref(), |v| bugs::bugs(v, look))?
        }
        Cmd::Diff { dir, runner, unit } => {
            let p = Project::load(&dir)?;
            let r = PortRunner::parse(&runner, &p)?;
            check::each_unit(&p, unit.as_deref(), |v| check::diff(v, &r))?
        }
        Cmd::Stress {
            dir,
            cases,
            seed,
            inputs,
            runner,
            unit,
        } => {
            let p = Project::load(&dir)?;
            let runner = stress::runner(&runner, &p)?;
            let look = stress::Look {
                count: cases,
                seed: seed.unwrap_or(p.manifest.seed),
                given: inputs.as_deref(),
                runner: &runner,
            };
            stress::stress(&p, unit.as_deref(), look)?
        }
        Cmd::Lint { dir } => lint::report(&Project::load(&dir)?)?,
        Cmd::Goals { dir, function } => goals::goals(&Project::load(&dir)?, function.as_deref())?,
        Cmd::Contract { action } => match action {
            ContractCmd::Track {
                dir, auto, include, ..
            } => dependencies::track(&mut Project::load(&dir)?, auto, include)?,
            ContractCmd::Show { dir } => {
                gate::show(&Project::load(&dir)?, sign::signers(None).as_deref())?
            }
            ContractCmd::Review { dir, unit } => {
                review::review(&Project::load(&dir)?, unit.as_deref())?
            }
            ContractCmd::Lock {
                dir,
                accept_excluded,
                accept_refused,
                unit,
                allow_axiom,
            } => {
                let mut p = Project::load(&dir)?;
                gate::lock(
                    &mut p,
                    gate::Accept {
                        excluded: accept_excluded,
                        refused: accept_refused,
                    },
                    unit.as_deref(),
                    allow_axiom,
                )?
            }
            ContractCmd::Sign {
                dir,
                key,
                print: _,
                signature,
            } => {
                let how = match (key, signature) {
                    (Some(k), _) => sign::How::Key(k),
                    (_, Some(s)) => sign::How::Made(s),
                    _ => sign::How::Print,
                };
                sign::sign(&mut Project::load(&dir)?, how)?
            }
            ContractCmd::Check { dir, signers } => {
                gate::show(&Project::load(&dir)?, sign::signers(signers).as_deref())?
            }
        },
        Cmd::Mutate {
            file,
            dir,
            runner,
            max,
            proofs,
            unit,
        } => {
            let p = Project::load(&dir)?;
            let r = PortRunner::parse(&runner, &p)?;
            let looks = Default::default();
            check::each_unit(&p, unit.as_deref(), |v| {
                mutate::run(v, &r, max, proofs, &looks, file.as_deref())
            })?
        }
        Cmd::Improve {
            dir,
            at,
            note,
            with,
            rounds,
            unit,
            runner,
        } => {
            let p = Project::load(&dir)?;
            if at.is_none() && note.is_none() && with.is_none() {
                return Ok(Some(improve::show(&p)?));
            }
            let runner = PortRunner::parse(&runner, &p)?;
            improve::improve(
                &p,
                &improve::Args {
                    unit,
                    at,
                    note,
                    with,
                    rounds,
                    runner,
                },
            )?
        }
        Cmd::Prove {
            dir,
            with,
            rounds,
            minutes,
            code,
        } => prove::prove(
            &Project::load(&dir)?,
            &prove::Args {
                with,
                rounds,
                minutes,
                code,
            },
        )?,
        Cmd::Maintain { dir, output } => maintain::check(&Project::load(&dir)?, output.as_deref())?,
        Cmd::Evidence(args) => assurance::verify(args)?,
        Cmd::Gate {
            dir,
            runner,
            held_out,
            signers,
            policy,
            junit,
        } => {
            let strict = policy.strict;
            if strict {
                evidence::check_outputs(&dir, policy.bundle.as_deref(), junit.as_deref())?;
            }
            let result = (|| {
                let p = Project::load(&dir)?;
                let r = PortRunner::parse(&runner, &p)?;
                let keys = sign::signers(signers);
                if policy.strict {
                    assurance::require_contract(&p, keys.as_deref())?;
                    if r != PortRunner::Rattle {
                        bail!("strict verification requires --runner rattle");
                    }
                }
                let mut report = gate::gate(
                    &p,
                    &gate::GateArgs {
                        runner: r,
                        held_out,
                        accept_excluded: None,
                        signers: keys.clone(),
                    },
                )?;
                if policy.strict && report.ok {
                    let current = Project::load(&dir)?;
                    assurance::require_contract(&current, keys.as_deref())?;
                    if report.json["fingerprint"] != evidence::fingerprint(&current)? {
                        bail!("project changed during strict verification");
                    }
                    assurance::publish(&current, &mut report, policy, held_out)?;
                }
                Ok(report)
            })();
            if let Some(path) = junit {
                junit::write(&path, &result, strict)?;
            }
            result?
        }
        Cmd::Level { dir, level } => {
            let mut p = Project::load(&dir)?;
            gate::set_level(&mut p, Level::parse(&level)?)?
        }
        Cmd::Trust { dir, signers } => {
            trust::trust(&Project::load(&dir)?, sign::signers(signers).as_deref())?
        }
        Cmd::Status { dir } => status::status(&Project::load(&dir)?)?,
        Cmd::Build {
            file,
            output,
            release,
        } => new::build(&file, output.as_deref(), release)?,
        Cmd::Run { release, program } => {
            new::run(Path::new(&program[0]), &program[1..], release)?;
            return Ok(None);
        }
        Cmd::Doctor { dir, ci } => {
            let mut report = doctor::doctor(dir.as_deref());
            resources::inspect(&mut report, ci);
            report
        }
        Cmd::Cache { command } => match command {
            CacheCmd::Status => resources::cache(false, false)?,
            CacheCmd::Clean { apply } => resources::cache(true, apply)?,
        },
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
        Cmd::Setup {
            agents,
            remove,
            dry_run,
            command,
            trusted,
        } => setup::setup(&setup::Options {
            places: setup::Places::from_env()?,
            agents,
            command: command.map_or_else(setup::this_command, Ok)?,
            trusted,
            remove,
            dry_run,
        })?,
        Cmd::Toolchain { command } => match command {
            ToolchainCmd::Install { from, dry_run } => {
                toolchain::install(from.as_deref(), dry_run)?
            }
            ToolchainCmd::Status => toolchain::status()?,
            ToolchainCmd::Path => toolchain::path()?,
        },
        Cmd::Sandbox(options) => {
            let code = sandbox::run(options)?;
            std::process::exit(code);
        }
        Cmd::Mcp { trusted } => {
            mcp::serve(trusted)?;
            return Ok(None);
        }
    }))
}
