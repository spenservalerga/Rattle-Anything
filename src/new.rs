//! `build` and `run`: a program written in Rattle from scratch, with no original to compare with.
//!
//! They use Rattle's compiler alone, as `rattle build --unproved` does: no Bazel, and no proof is
//! checked. Nothing here takes part in the gate, which has Rattle check a port's proofs.

use crate::check::Report;
use crate::runners::{LIBRARY, cache_dir, library_names};
use anyhow::{Context, Result, bail};
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Builds the program at `root` into `output`, or into its own name in the current folder.
pub fn build(root: &Path, output: Option<&Path>, release: bool) -> Result<Report> {
    let name = program_name(root)?;
    let output = output.map_or_else(|| PathBuf::from(name), Path::to_path_buf);
    if output.is_dir() {
        bail!(
            "{} is a folder: name the program with --output",
            output.display()
        );
    }
    if output.exists() && !is_program(&output) {
        bail!(
            "{} exists and isn't a program, so it stays: name another file with --output",
            output.display()
        );
    }
    compile(root, &output, release)?;
    Ok(Report {
        text: format!(
            "Built {}, for x86-64 Linux. No proof was checked.\n",
            output.display()
        ),
        ok: true,
        json: json!({"program": output, "target": "x86_64-linux", "proofs": "unchecked"}),
    })
}

/// Builds the program at `root` and runs it in this process's place, so that its input, output,
/// signals and exit status are its own.
pub fn run(root: &Path, args: &[String], release: bool) -> Result<()> {
    let name = program_name(root)?;
    let source = root
        .canonicalize()
        .with_context(|| format!("can't read {}", root.display()))?;
    let dir = cache_dir()
        .context("no folder to build in: set RATTLE_ANYTHING_CACHE or HOME")?
        .join("run")
        .join(&crate::gate::hash(&format!("{release}\n{}", source.display()))[..16]);
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    let program = dir.join(name);
    compile(root, &program, release)?;
    let mut command = Command::new(&program);
    command.args(args);
    replace(command).with_context(|| format!("can't run {}", program.display()))
}

#[cfg(unix)]
fn replace(mut command: Command) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    // It returns only if it failed.
    Err(command.exec())
}

#[cfg(not(unix))]
fn replace(mut command: Command) -> std::io::Result<()> {
    std::process::exit(command.status()?.code().unwrap_or(1))
}

/// The file's name without its extension.
fn program_name(root: &Path) -> Result<&str> {
    if root.is_dir() {
        bail!(
            "{} is a folder: name the file that has `fn main`, such as {}",
            root.display(),
            root.join("src/main.rs").display()
        );
    }
    if !root.is_file() {
        bail!("there is no file {}", root.display());
    }
    if !matches!(root.extension().and_then(|e| e.to_str()), Some("rs" | "rt")) {
        bail!(
            "{}: a Rattle program is a .rs file, in its Rust dialect, or a .rt file",
            root.display()
        );
    }
    root.file_stem()
        .and_then(|s| s.to_str())
        .with_context(|| format!("{}: the name isn't UTF-8", root.display()))
}

fn is_program(file: &Path) -> bool {
    let mut magic = [0; 4];
    std::fs::File::open(file).is_ok_and(|mut f| f.read_exact(&mut magic).is_ok())
        && magic == *b"\x7fELF"
}

/// Compiles beside `output` and moves the program into place, so that a failed build leaves the
/// last one, and one that is running can be replaced.
fn compile(root: &Path, output: &Path, release: bool) -> Result<()> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        bail!("Rattle's compiler runs only on x86-64 Linux, and so do the programs it makes");
    }
    let home = crate::toolchain::rattle_home();
    let compiler = std::env::var_os("RATTLE_COMPILER")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join("rattle/build/rattle")))
        .filter(|c| c.is_file())
        .context("no Rattle compiler: run `rattle-anything toolchain install`")?;
    let library = home
        .map(|h| h.join("rattle/library"))
        .filter(|l| l.join("core/src/lib.rt").is_file())
        .context(
            "Rattle's standard library is compiled from its source: run `rattle-anything toolchain install`, or set RATTLE_HOME to the folder that holds rattle/",
        )?;
    let name = output
        .file_name()
        .with_context(|| format!("{} doesn't name a file", output.display()))?;
    let staged = output.with_file_name(format!(
        ".{}.{}",
        name.to_string_lossy(),
        std::process::id()
    ));

    let mut command = Command::new(&compiler);
    command
        .args(["build", "--unproved", "--library-crates", &library_names()])
        .args(["--crate-name", "main", "--output"])
        .arg(&staged);
    if release {
        command.args(["-O3", "--whole-program"]);
    }
    for (name, dependencies) in LIBRARY {
        let root = library.join(name).join("src/lib.rt");
        command.arg(crate_argument(name, &root, dependencies)?);
    }
    command.arg(crate_argument("main", root, &["core", "std"])?);
    // Its messages, but not on the output of a program that `run` is about to start.
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::io::stderr()))
        .status()
        .with_context(|| format!("can't run {}", compiler.display()))?;
    let built = if status.success() {
        std::fs::rename(&staged, output)
            .with_context(|| format!("can't write {}", output.display()))
    } else {
        Err(anyhow::anyhow!(
            "Rattle's compiler didn't build {} ({status})",
            root.display()
        ))
    };
    if built.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    built
}

/// `NAME=ROOT,DEPENDENCY,...`, as `rattle build` takes a crate.
fn crate_argument(name: &str, root: &Path, dependencies: &[&str]) -> Result<String> {
    let path = root
        .to_str()
        .filter(|p| !p.contains(','))
        .with_context(|| {
            format!(
                "{}: Rattle's compiler can't take a path with a comma or that isn't UTF-8",
                root.display()
            )
        })?;
    let mut argument = format!("{name}={path}");
    for dependency in dependencies {
        argument.push(',');
        argument.push_str(dependency);
    }
    Ok(argument)
}
