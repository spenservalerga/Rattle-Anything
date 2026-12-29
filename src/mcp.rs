//! `rattle-anything mcp`: the same steps as MCP tools over stdio (JSON-RPC, one message per line).
//!
//! Two decisions are the user's and have no tool: locking a contract (and accepting inputs left
//! out of the domain or axioms), and lowering a unit's level.

use crate::check::{self, Report};
use crate::project::{Level, Project};
use crate::runners::PortRunner;
use crate::{analyze, doctor, explain, gate, lint, mutate, scaffold};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

fn tools() -> Value {
    let dir = json!({"type": "string", "description": "The bridged unit's folder (holds rattle-anything.json)"});
    let runner = json!({"type": "string", "description": "auto (default), rattle, unproved, preview, or cmd:<command>"});
    let unit = json!({"type": "string", "description": "One unit of a project with several (default: every unit)"});
    json!([
        {"name": "analyze", "description": "Rank a repository's functions by readiness for Rattle and suggest a starting level. Reads only.",
         "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}, "limit": {"type": "integer"}}, "required": ["path"]}},
        {"name": "bridge", "description": "Create the Rattle crate for one function: port stub, harness, specs, proofs and TASK.md. With `into`, add the function to an existing crate as another unit. With `all`, port every top-level function of `original` whose signature can be inferred.",
         "inputSchema": {"type": "object", "properties": {
            "original": {"type": "string", "description": "The original's source file"},
            "function": {"type": "string"},
            "sig": {"type": "string", "description": "Rattle signature, e.g. fn clamp(x: i64, lo: i64, hi: i64) -> i64"},
            "types": {"type": "array", "items": {"type": "string"}, "description": "Struct and enum declarations the signature names, e.g. struct Point { x: i32, y: i32 } or enum Dir { Up, Down }"},
            "level": {"type": "string", "description": "safe, panic-free, total or correct"},
            "out": {"type": "string"},
            "program": {"type": "boolean", "description": "Port a whole program: stdin and arguments in, stdout and exit status out. `function` then names the unit"},
            "program_cmd": {"type": "string", "description": "The command that runs the original program, when its extension doesn't say"},
            "bytes": {"type": "boolean", "description": "For a program that takes or prints bytes that needn't be UTF-8"},
            "errors": {"type": "boolean", "description": "For a program: port and compare what it prints on stderr too"},
            "files": {"type": "boolean", "description": "For a program that reads files its arguments name. Implies `bytes` and `errors`"},
            "args": {"type": "array", "items": {"type": "string"}, "description": "For a program: argument lists to try each generated input with, each as one string, e.g. \"-l -w\""},
            "into": {"type": "string", "description": "An existing project's folder: add this function to it as another unit, in place of a new project"},
            "original_cmd": {"type": "string", "description": "A command that speaks the wire format, for other languages"},
            "all": {"type": "boolean", "description": "Port every top-level function in `original` as units of one project; `function` is then left out"},
            "sigs": {"type": "array", "items": {"type": "string"}, "description": "With `all`: signatures for functions whose types can't be inferred, each naming its function"}},
          "required": []}},
        {"name": "record", "description": "Run the original on generated (and given) inputs and save the results as ground truth.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "cases": {"type": "integer"}, "seed": {"type": "integer"}, "inputs": {"type": "string", "description": "JSONL file, one JSON array of arguments per line"}, "args": {"type": "array", "items": {"type": "string"}, "description": "For a whole program: argument lists (each one string) to add to the project and record with. Recording runs the original, so add only flags whose effect you checked"}}, "required": ["dir"]}},
        {"name": "bugs", "description": "Where the original itself goes wrong, which a port would copy: crashes, endless loops, numbers that wrap around, answers that change, and in C memory errors, each with the smallest input found and its line. What the port should do there is the user's decision, so show them the text.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "cases": {"type": "integer", "description": "How many new inputs to try, besides the recorded ones (default 300)"}, "seed": {"type": "integer"}, "inputs": {"type": "string", "description": "JSONL file of more inputs, one JSON array of arguments per line"}, "against": {"type": "string", "description": "Another implementation of the same function, which answers every input too: FILE or FILE:FUNCTION. With several units, name one."}}, "required": ["dir"]}},
        {"name": "diff", "description": "Replay the recording against the port and list the cases that differ.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "runner": runner}, "required": ["dir"]}},
        {"name": "lint", "description": "Find Rattle traps in the port, its specs and BUILD file.",
         "inputSchema": {"type": "object", "properties": {"dir": dir}, "required": ["dir"]}},
        {"name": "goals", "description": "List what Rattle can't prove yet in the port, in seconds. With `function`, that function's goals whole, with the facts they may use and how to answer them. Not a verdict: only the gate is.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "function": {"type": "string"}}, "required": ["dir"]}},
        {"name": "prove", "description": "What is left to prove, and all that it takes to write the proofs: the rules, the open goals with their facts, the contract and a guide. Change only proofs/, look with `goals`, and call this again: once nothing is open it runs the whole gate and says whether the port is proved.",
         "inputSchema": {"type": "object", "properties": {"dir": dir}, "required": ["dir"]}},
        {"name": "contract", "description": "Show the port's contract and whether it changed since the user locked it. Locking and signing are the user's decision and have no tool.",
         "inputSchema": {"type": "object", "properties": {"dir": dir}, "required": ["dir"]}},
        {"name": "review", "description": "The port's contract in plain words, for the user to read before they lock it: what each clause promises, the original's answers to a few inputs, and wrong answers that Rattle proves the contract would still accept. It says which clauses still need words, which you write as a comment above each. Show the user its text whole.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit}, "required": ["dir"]}},
        {"name": "mutate", "description": "Plant small bugs in the port; each must fail the recorded cases or, with proofs, the proof.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "runner": runner, "max": {"type": "integer"}, "proofs": {"type": "boolean"}}, "required": ["dir"]}},
        {"name": "improve", "description": "Judge a rewrite of a port that is already proved: take what is in the folder now as a new version if the whole gate passes, against the same locked contract, and it is faster than the last version. If not, set it aside and put the last version back. The first call takes the port as it is for version 1. Without `at` and `note` it shows every try so far.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "runner": runner, "at": {"type": "array", "description": "The arguments to time it on, e.g. [1000000]. Default: the last ones"}, "note": {"type": "string", "description": "A few words on what is new, for the log"}}, "required": ["dir"]}},
        {"name": "gate", "description": "Decide whether the port is done: level, lint, locked contract, recorded and held-out cases, Rattle's proofs, and whether the contract leaves room for other answers.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "runner": runner, "held_out": {"type": "integer"}}, "required": ["dir"]}},
        {"name": "stress", "description": "Look for what the proofs leave out: inputs where Rattle's build of the port and rustc's differ, and how much stack the port takes, with the size of argument at which it runs out and dies. Show the user what it finds.",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "unit": unit, "runner": {"type": "string", "description": "auto, rattle or unproved"}, "cases": {"type": "integer"}, "seed": {"type": "integer"}, "inputs": {"type": "string", "description": "A JSON file of inputs to add"}}, "required": ["dir"]}},
        {"name": "raise_level", "description": "Raise the unit's target level (lowering is the user's decision).",
         "inputSchema": {"type": "object", "properties": {"dir": dir, "level": {"type": "string"}}, "required": ["dir", "level"]}},
        {"name": "status", "description": "Where a port stands: each unit's recording and port, the last diff and gate, the contract lock, and the next step.",
         "inputSchema": {"type": "object", "properties": {"dir": dir}, "required": ["dir"]}},
        {"name": "trust", "description": "One page on what the port's proofs rest on: what Rattle proved, what only tests show, what a person agreed to and signed, and what is taken on trust. Show the user its text whole.",
         "inputSchema": {"type": "object", "properties": {"dir": dir}, "required": ["dir"]}},
        {"name": "doctor", "description": "Check the tools this machine has for recording, previews and Rattle builds.",
         "inputSchema": {"type": "object", "properties": {"dir": {"type": "string"}}}},
        {"name": "explain", "description": "Docs: ladder, loop, wire, clauses, runners, gate, rules, proofs, writing, python, typescript, rust, c, go.",
         "inputSchema": {"type": "object", "properties": {"topic": {"type": "string"}}}}
    ])
}

/// Whether an argument is given and true.
fn flag(args: &Value, key: &str) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

fn s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str())
}

fn n(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(|v| v.as_u64())
}

fn project(args: &Value) -> Result<Project> {
    Project::load(Path::new(s(args, "dir").context("`dir` is required")?))
}

fn runner(args: &Value, p: &Project) -> Result<PortRunner> {
    PortRunner::parse(s(args, "runner").unwrap_or("auto"), p)
}

pub fn call(name: &str, args: &Value) -> Result<Report> {
    match name {
        "analyze" => analyze::analyze(
            Path::new(s(args, "path").unwrap_or(".")),
            n(args, "limit").unwrap_or(25) as usize,
        ),
        "bridge" => {
            let all = args.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
            let a = scaffold::BridgeArgs {
                original: s(args, "original").map(PathBuf::from),
                function: match s(args, "function") {
                    Some(f) => f.to_string(),
                    None if all => String::new(),
                    None => bail!("`function` is required, unless `all` is set"),
                },
                lang: s(args, "lang").map(String::from),
                sig: s(args, "sig").map(String::from),
                level: Level::parse(s(args, "level").unwrap_or("safe"))?,
                out: s(args, "out").map(PathBuf::from),
                rattle_home: None,
                original_cmd: s(args, "original_cmd")
                    .map(|c| c.split_whitespace().map(String::from).collect()),
                types: args
                    .get("types")
                    .and_then(|t| t.as_array())
                    .map(|t| {
                        t.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                cases: 200,
                seed: 1,
                force: false,
                program: args
                    .get("program")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || s(args, "program_cmd").is_some()
                    || flag(args, "bytes")
                    || flag(args, "errors")
                    || flag(args, "files"),
                program_cmd: s(args, "program_cmd")
                    .map(|c| c.split_whitespace().map(String::from).collect()),
                program_args: args
                    .get("args")
                    .and_then(|t| t.as_array())
                    .map(|t| {
                        t.iter()
                            .filter_map(|x| x.as_str())
                            .map(|a| a.split_whitespace().map(String::from).collect())
                            .collect()
                    })
                    .unwrap_or_default(),
                shape: crate::program::Shape::new(
                    flag(args, "bytes"),
                    flag(args, "errors"),
                    flag(args, "files"),
                ),
            };
            if all {
                if s(args, "function").is_some() {
                    bail!("`all` ports every function: leave `function` out");
                }
                let mut sigs: Vec<String> = args
                    .get("sigs")
                    .and_then(|t| t.as_array())
                    .map(|t| {
                        t.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                let mut a = a;
                sigs.extend(a.sig.take());
                return scaffold::bridge_all(a, s(args, "into").map(PathBuf::from), &sigs);
            }
            match s(args, "into") {
                Some(dir) => scaffold::add_unit(Path::new(dir), a),
                None => scaffold::bridge(a),
            }
        }
        "record" => {
            let mut p = project(args)?;
            let lists: Vec<Vec<String>> = args
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .map(|x| x.split_whitespace().map(String::from).collect())
                        .collect()
                })
                .unwrap_or_default();
            if !lists.is_empty() {
                p.add_program_args(s(args, "unit"), &lists)?;
                p.save()?;
            }
            let cases = n(args, "cases")
                .map(|c| c as usize)
                .unwrap_or(p.manifest.cases);
            let seed = n(args, "seed").unwrap_or(p.manifest.seed);
            check::each_unit(&p, s(args, "unit"), |v| {
                check::record(v, cases, seed, s(args, "inputs").map(Path::new), true)
            })
        }
        "bugs" => {
            let p = project(args)?;
            let look = crate::bugs::Look {
                count: n(args, "cases").unwrap_or(300) as usize,
                seed: n(args, "seed").unwrap_or(p.manifest.seed),
                given: s(args, "inputs").map(Path::new),
                against: s(args, "against"),
            };
            if look.against.is_some() && s(args, "unit").is_none() && p.views(None)?.len() > 1 {
                anyhow::bail!("say which function `against` is for, with `unit`");
            }
            check::each_unit(&p, s(args, "unit"), |v| crate::bugs::bugs(v, look))
        }
        "diff" => {
            let p = project(args)?;
            let r = runner(args, &p)?;
            check::each_unit(&p, s(args, "unit"), |v| check::diff(v, &r))
        }
        "lint" => lint::report(&project(args)?),
        "goals" => crate::goals::goals(&project(args)?, s(args, "function")),
        "contract" => gate::show(&project(args)?, crate::sign::signers(None).as_deref()),
        "review" => crate::review::review(&project(args)?, s(args, "unit")),
        "mutate" => {
            let p = project(args)?;
            let r = runner(args, &p)?;
            let max = n(args, "max").unwrap_or(12) as usize;
            let proofs = args
                .get("proofs")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let looks = Default::default();
            check::each_unit(&p, s(args, "unit"), |v| {
                mutate::run(v, &r, max, proofs, &looks, None)
            })
        }
        "prove" => crate::prove::prove(
            &project(args)?,
            &crate::prove::Args {
                with: None,
                rounds: 1,
                minutes: 1,
                code: false,
            },
        ),
        "improve" => {
            let p = project(args)?;
            let at = args.get("at").map(|v| v.to_string());
            let note = s(args, "note").map(String::from);
            if at.is_none() && note.is_none() {
                return crate::improve::show(&p);
            }
            let runner = runner(args, &p)?;
            let unit = s(args, "unit").map(String::from);
            crate::improve::improve(
                &p,
                &crate::improve::Args {
                    unit,
                    at,
                    note,
                    with: None,
                    rounds: 1,
                    runner,
                },
            )
        }
        "gate" => {
            let p = project(args)?;
            let r = runner(args, &p)?;
            gate::gate(
                &p,
                &gate::GateArgs {
                    runner: r,
                    held_out: n(args, "held_out").unwrap_or(100) as usize,
                    accept_excluded: None,
                    signers: crate::sign::signers(None),
                },
            )
        }
        "stress" => {
            let p = project(args)?;
            let r = crate::stress::runner(s(args, "runner").unwrap_or("auto"), &p)?;
            let look = crate::stress::Look {
                count: n(args, "cases").unwrap_or(2000) as usize,
                seed: n(args, "seed").unwrap_or(p.manifest.seed),
                given: s(args, "inputs").map(Path::new),
                runner: &r,
            };
            crate::stress::stress(&p, s(args, "unit"), look)
        }
        "raise_level" => {
            let mut p = project(args)?;
            let to = Level::parse(s(args, "level").context("`level` is required")?)?;
            if to < p.manifest.level {
                return Err(anyhow!(
                    "lowering a unit's level is the user's decision; run `rattle-anything level` yourself"
                ));
            }
            gate::set_level(&mut p, to)
        }
        "trust" => crate::trust::trust(&project(args)?, crate::sign::signers(None).as_deref()),
        "status" => crate::status::status(&project(args)?),
        "doctor" => Ok(doctor::doctor(s(args, "dir").map(Path::new))),
        "explain" => {
            let text = match s(args, "topic") {
                Some(t) => explain::explain(t)
                    .ok_or_else(|| anyhow!("unknown topic `{t}`\n{}", explain::index()))?,
                None => explain::index(),
            };
            Ok(Report {
                text,
                ok: true,
                json: Value::Null,
            })
        }
        other => Err(anyhow!("unknown tool `{other}`")),
    }
}

const DOCS_ONLY: &str = " This server has only the documentation. Run the `rattle-anything` command in a shell for the rest. Only the user may turn on the MCP tools, with `rattle-anything setup --trusted` (or `mcp --trusted` in the settings).";

fn allowed(name: &str, trusted: bool) -> bool {
    trusted || name == "explain"
}

pub fn serve(trusted: bool) -> Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": e.to_string()}});
                writeln!(stdout, "{err}")?;
                stdout.flush()?;
                continue;
            }
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        }; // a notification
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "rattle-anything", "version": env!("CARGO_PKG_VERSION")},
                "instructions": format!(
                    "Port code to Rattle and prove it. Start with `explain` topic `loop`. A unit is done only when `gate` passes; never weaken a contract or skip proofs to get there.{}",
                    if trusted { "" } else { DOCS_ONLY }
                )
            })),
            "ping" => Ok(json!({})),
            "tools/list" => {
                let mut available = tools();
                available
                    .as_array_mut()
                    .unwrap()
                    .retain(|tool| allowed(tool["name"].as_str().unwrap(), trusted));
                Ok(json!({"tools": available}))
            }
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let response = if allowed(name, trusted) {
                    call(name, &args)
                } else {
                    Err(anyhow!("`{name}` isn't available.{DOCS_ONLY}"))
                };
                Ok(match response {
                    Ok(r) => {
                        json!({"content": [{"type": "text", "text": r.text}], "structuredContent": {"ok": r.ok, "result": r.json}, "isError": false})
                    }
                    Err(e) => {
                        json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true})
                    }
                })
            }
            other => Err(json!({"code": -32601, "message": format!("unknown method {other}")})),
        };
        let reply = match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": e}),
        };
        writeln!(stdout, "{reply}")?;
        stdout.flush()?;
    }
    Ok(())
}
