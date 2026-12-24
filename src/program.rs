//! Whole programs. A program unit is the function `fn NAME(input: &str, args: &[String]) ->
//! (String, u8)`: everything on stdin and the arguments after the program's name in, what it
//! prints on stdout and its exit status out. It may take and give bytes instead of text, and
//! what it prints on stderr as well ([`Shape`]). The original runs as a process for each case,
//! through `rattle-anything program-harness`, which speaks the wire format like any harness, so
//! recording, comparing and the gate work as they do for functions. The port is that function,
//! with a generated shell (`crate::shell`) that does the reading and writing.

use crate::sig::{Signature, Ty};
use crate::wire;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::ffi::OsString;
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// What a program takes and prints.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    /// Its input, arguments and output are bytes, which needn't be UTF-8.
    pub bytes: bool,
    /// What it prints on stderr is part of its answer.
    pub errors: bool,
}

impl Shape {
    /// The signature of such a program unit named `name`.
    pub fn signature(self, name: &str) -> String {
        let (borrowed, owned) = if self.bytes {
            ("&[u8]", "Vec<u8>")
        } else {
            ("&str", "String")
        };
        let errors = if self.errors {
            format!("{owned}, ")
        } else {
            String::new()
        };
        format!("fn {name}(input: {borrowed}, args: &[{owned}]) -> ({owned}, {errors}u8)")
    }

    pub fn of(sig: &Signature) -> Shape {
        let text = matches!(sig.params.first().map(|p| &p.ty), Some(Ty::Str { .. }));
        let errors = matches!(&sig.ret, Ty::Tuple(parts) if parts.len() == 3);
        Shape {
            bytes: !text,
            errors,
        }
    }
}

/// The command that runs `path`, chosen by its extension. `{original}` stands for the file and
/// `{binary}` for a Rust original compiled by [`build_rust`].
pub fn command_for(path: &Path) -> Result<Vec<String>> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let words: Vec<&str> = match ext {
        "py" => vec![python(), "{original}"],
        "js" | "mjs" | "cjs" => vec!["node", "--no-warnings", "{original}"],
        "ts" | "mts" | "cts" => vec![
            "node",
            "--no-warnings",
            "--experimental-transform-types",
            "{original}",
        ],
        "rs" => vec!["{binary}"],
        _ => {
            if is_executable(path) {
                vec!["{original}"]
            } else {
                bail!(
                    "don't know how to run {}: give the command with --program-cmd, such as \"ruby {}\"",
                    path.display(),
                    path.display()
                )
            }
        }
    };
    Ok(words.into_iter().map(String::from).collect())
}

fn python() -> &'static str {
    if crate::runners::which("python3").is_some() {
        "python3"
    } else {
        "python"
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Compiles a Rust program into `dir`, unless the binary there is from the same source.
pub fn build_rust(path: &Path, dir: &Path) -> Result<std::path::PathBuf> {
    std::fs::create_dir_all(dir)?;
    let src =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let stamp = crate::gate::hash(&src);
    let bin = dir.join("original");
    let stamp_file = dir.join("stamp");
    if bin.exists() && std::fs::read_to_string(&stamp_file).ok().as_deref() == Some(&stamp) {
        return Ok(bin);
    }
    let out = Command::new("rustc")
        .args(["--edition", "2021", "-O", "-o"])
        .arg(&bin)
        .arg(path)
        .output()
        .context("running rustc (needed to run a Rust original)")?;
    if !out.status.success() {
        bail!(
            "rustc couldn't compile the original {}:\n{}",
            path.display(),
            crate::runner::tail(&String::from_utf8_lossy(&out.stderr), 30)
        );
    }
    std::fs::write(&stamp_file, stamp)?;
    Ok(bin)
}

/// `rattle-anything program-harness -- CMD...`: reads cases on stdin, runs CMD once for each
/// with the case's input on stdin and its arguments after CMD's own, and answers with what it
/// printed and its exit status. A run killed by a signal, or past `timeout`, is an error; output
/// that isn't UTF-8 is outside the type.
pub fn serve(cmd: &[String], shape: Shape, timeout: Duration, jobs: usize) -> Result<()> {
    let (program, fixed) = cmd.split_first().context("program-harness: no command")?;
    let out = Arc::new(Mutex::new(std::io::stdout()));
    {
        let mut o = out.lock().unwrap();
        writeln!(o, "ready")?;
        o.flush()?;
    }
    let (tx, rx) = mpsc::channel::<String>();
    let rx = Arc::new(Mutex::new(rx));
    let mut workers = Vec::new();
    for _ in 0..jobs.max(1) {
        let rx = rx.clone();
        let out = out.clone();
        let program = program.clone();
        let fixed = fixed.to_vec();
        workers.push(std::thread::spawn(move || {
            loop {
                let line = match rx.lock().unwrap().recv() {
                    Ok(l) => l,
                    Err(_) => break,
                };
                let answer = answer(&line, &program, &fixed, shape, timeout);
                let mut o = out.lock().unwrap();
                let _ = writeln!(o, "{answer}");
                let _ = o.flush();
            }
        }));
    }
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let _ = tx.send(line);
    }
    drop(tx);
    for w in workers {
        let _ = w.join();
    }
    Ok(())
}

fn answer(line: &str, program: &str, fixed: &[String], shape: Shape, timeout: Duration) -> String {
    let mut parts = line.split('\t');
    let id = parts.next().unwrap_or("0");
    let fail = |status: &str, msg: &str| format!("{id}\t{status}\t{}", wire::hex(msg.as_bytes()));
    let (Some(input), Some(args)) = (parts.next(), parts.next()) else {
        return fail(
            "err",
            "program-harness: a case needs an input and arguments",
        );
    };
    let sig = match Signature::parse_with(&shape.signature("program"), &[]) {
        Ok(s) => s,
        Err(e) => return fail("err", &format!("program-harness: {e}")),
    };
    let (Ok(input), Ok(args)) = (
        wire::decode(&sig.params[0].ty, input),
        wire::decode(&sig.params[1].ty, args),
    ) else {
        return fail("err", "program-harness: unreadable case");
    };
    let input = bytes_of(&input);
    let args: Vec<OsString> = args
        .as_array()
        .map(|a| a.iter().map(|x| os_string(bytes_of(x))).collect())
        .unwrap_or_default();
    let watch = std::env::var_os("RATTLE_ANYTHING_WATCH").is_some();
    match run(program, fixed, &args, &input, timeout) {
        Err(e) => fail("err", &e.to_string()),
        Ok(Ran::Killed(why)) => fail("err", &why),
        Ok(Ran::Exited {
            stdout,
            code,
            stderr,
        }) => {
            let said = String::from_utf8_lossy(&stderr).into_owned();
            let mut parts = vec![stdout];
            if shape.errors {
                parts.push(stderr);
            }
            let Some(parts) = parts
                .into_iter()
                .map(|p| encode(p, shape))
                .collect::<Option<Vec<String>>>()
            else {
                return fail("range", "its output isn't UTF-8");
            };
            let answer = format!("{id}\tok\t({},{code})", parts.join(","));
            if code != 0 && watch && crashed(&said) {
                let note = format!("stderr|{}", crate::runner::tail(&said, 60));
                format!("{}\n{answer}", fail("note", &note))
            } else {
                answer
            }
        }
    }
}

/// A text, or a list of bytes, as bytes.
pub fn bytes_of(v: &Value) -> Vec<u8> {
    match v {
        Value::String(s) => s.as_bytes().to_vec(),
        Value::Array(a) => a
            .iter()
            .filter_map(|b| b.as_u64().map(|b| b as u8))
            .collect(),
        _ => Vec::new(),
    }
}

/// Bytes as a program of this shape has them. None if they should be text, and aren't.
pub fn value_of(bytes: Vec<u8>, shape: Shape) -> Option<Value> {
    if shape.bytes {
        Some(Value::Array(bytes.into_iter().map(Value::from).collect()))
    } else {
        String::from_utf8(bytes).ok().map(Value::String)
    }
}

/// A case as the user wrote it, where text may stand for bytes.
pub fn as_given(shape: Shape, case: Vec<Value>) -> Vec<Value> {
    if !shape.bytes {
        return case;
    }
    let bytes = |v: Value| match &v {
        Value::String(_) => value_of(bytes_of(&v), shape).unwrap_or(v),
        _ => v,
    };
    let mut parts = case.into_iter();
    let mut out: Vec<Value> = parts.next().map(bytes).into_iter().collect();
    out.extend(parts.map(|args| match args {
        Value::Array(a) => Value::Array(a.into_iter().map(bytes).collect()),
        other => other,
    }));
    out
}

fn encode(bytes: Vec<u8>, shape: Shape) -> Option<String> {
    let ty = if shape.bytes {
        Ty::List {
            elem: Box::new(Ty::Int(crate::sig::IntKind::U8)),
            borrowed: false,
            vec_ref: false,
        }
    } else {
        Ty::Str { borrowed: false }
    };
    wire::encode(&ty, &value_of(bytes, shape)?).ok()
}

#[cfg(unix)]
fn os_string(bytes: Vec<u8>) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(bytes)
}

#[cfg(not(unix))]
fn os_string(bytes: Vec<u8>) -> OsString {
    String::from_utf8_lossy(&bytes).into_owned().into()
}

/// Whether a program's error output is that of a crash and not an error message of its own.
pub fn crashed(stderr: &str) -> bool {
    [
        "Traceback (most recent call last):",
        "panicked at ",
        "\ngoroutine 1 [",
        "\nNode.js v",
    ]
    .iter()
    .any(|s| stderr.contains(s))
}

enum Ran {
    Exited {
        stdout: Vec<u8>,
        code: u8,
        stderr: Vec<u8>,
    },
    Killed(String),
}

fn run(
    program: &str,
    fixed: &[String],
    args: &[OsString],
    stdin: &[u8],
    timeout: Duration,
) -> Result<Ran> {
    let mut child = Command::new(program)
        .args(fixed)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONIOENCODING", "utf-8")
        .env("RUST_BACKTRACE", "0")
        .spawn()
        .with_context(|| format!("starting `{program}`"))?;
    let mut pipe = child.stdin.take().unwrap();
    let input = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(&input);
    });
    let mut out_pipe = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let mut err_pipe = child.stderr.take().unwrap();
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let _ = writer.join();
    let stdout = reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    let Some(status) = status else {
        return Ok(Ran::Killed(format!(
            "no exit within {}s",
            timeout.as_secs_f32()
        )));
    };
    if let Some(code) = status.code() {
        return Ok(Ran::Exited {
            stdout,
            code: code as u8,
            stderr,
        });
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        let last = String::from_utf8_lossy(&stderr)
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(|l| format!(": {}", l.trim()))
            .unwrap_or_default();
        return Ok(Ran::Killed(match status.signal() {
            Some(4) => format!("SIGILL, how a Rattle panic ends{last}"),
            Some(s) => format!("killed by signal {s}{last}"),
            None => format!("{status}{last}"),
        }));
    }
    #[allow(unreachable_code)]
    Ok(Ran::Killed(status.to_string()))
}

/// Flags the source names in string literals, like `"-l"` or `'--verbose'`, sorted and once
/// each. A program that compares its arguments with them reads them as options.
pub fn flags_in(source: &str) -> Vec<String> {
    let b = source.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let q = b[i];
        if q != b'"' && q != b'\'' && q != b'`' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < b.len() && b[j] != q && b[j] != b'\n' && b[j] != b'\\' {
            j += 1;
        }
        if j < b.len() && b[j] == q {
            let lit = &source[i + 1..j];
            if is_flag(lit) && !out.iter().any(|f| f == lit) {
                out.push(lit.to_string());
            }
            i = j + 1;
        } else {
            i = j.max(i + 1);
        }
    }
    out.sort();
    out
}

fn is_flag(s: &str) -> bool {
    let body = s.strip_prefix("--").or_else(|| s.strip_prefix('-'));
    match body {
        Some(b) => {
            b.len() <= 30
                && b.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && b.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        }
        None => false,
    }
}

/// For a program whose source names flags that no recorded argument list uses: which they
/// are, and the command that records with them. Recording runs the original, so the flags are
/// only suggested: one like `--delete` is the user's to try.
pub fn args_hint(project: &crate::project::Project) -> Option<String> {
    if !project.is_program() {
        return None;
    }
    let source = std::fs::read_to_string(project.original_path()?).ok()?;
    let used = &project.manifest.original.args;
    let missing: Vec<String> = flags_in(&source)
        .into_iter()
        .filter(|f| !used.iter().any(|a| a.iter().any(|x| x == f)))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut cmd = format!("rattle-anything record {}", project.dir.display());
    if project.is_multi() {
        cmd.push_str(&format!(" --unit {}", project.manifest.unit));
    }
    for f in &missing {
        cmd.push_str(&format!(" --args {f}"));
    }
    Some(format!(
        "The original's source names {} that no recorded argument list uses{}. Check what each does (recording runs the original), then record with the safe ones: `{cmd}`",
        missing
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", "),
        if used.is_empty() {
            ": every case runs it with no arguments"
        } else {
            ""
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_flags_in_string_literals() {
        let src = r#"match a.as_str() { "-l" => l = true, "--words" => w = true, "x" => {} }
if arg == '-c' or arg == "-" or arg == "--" or arg == "-1": pass
print("a - b", "--no-color", `-v`, "--weird flag", "-l")"#;
        assert_eq!(flags_in(src), ["--no-color", "--words", "-c", "-l", "-v"]);
    }

    #[test]
    fn answers_with_output_and_status() {
        let line = format!("7\tx{}\t[x{}]", wire::hex(b"a b\n"), wire::hex(b"-c"));
        let sh = vec![
            "-c".to_string(),
            "cat; echo \"$1\"; exit 3".to_string(),
            "sh".to_string(),
        ];
        let a = answer(&line, "sh", &sh, Shape::default(), Duration::from_secs(5));
        assert_eq!(a, format!("7\tok\t(x{},3)", wire::hex(b"a b\n-c\n")));
    }

    #[test]
    fn bytes_and_errors_come_back_as_they_are() {
        let sh = ["-c", "cat; printf '\\377' >&2; exit 1", "sh"].map(String::from);
        let line = "7\t[254,0]\t[]";
        let say = |bytes, errors| {
            let shape = Shape { bytes, errors };
            answer(line, "sh", &sh, shape, Duration::from_secs(5))
        };
        assert_eq!(say(true, true), "7\tok\t([254,0],[255],1)");
        assert_eq!(say(true, false), "7\tok\t([254,0],1)");
        let line = format!("7\tx{}\t[]", wire::hex(b"a"));
        let shape = Shape {
            bytes: false,
            errors: true,
        };
        let a = answer(&line, "sh", &sh, shape, Duration::from_secs(5));
        assert!(a.starts_with("7\trange\t"), "{a}");
    }
}
