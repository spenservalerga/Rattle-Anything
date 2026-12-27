//! An outer boundary for whole CLI invocations, including their build tools and harnesses.
use anyhow::{Context, Result, ensure};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(clap::Args)]
pub struct Options {
    /// A minimal staging directory. Everything under it is readable by the child.
    root: PathBuf,
    /// Run a local writer instead of the CLI. Existing proofs/*.antt files are writable.
    #[arg(long)]
    writer: bool,
    /// Expose a trusted standalone toolchain read-only, with its bin/ on PATH.
    #[arg(long)]
    tools: Option<PathBuf>,
    /// Wall time and per-process CPU budget in seconds.
    #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u32).range(1..=86400))]
    seconds: u32,
    /// Address space per process, in MiB.
    #[arg(long, default_value_t = 4096, value_parser = clap::value_parser!(u32).range(64..=65536))]
    memory: u32,
    /// Process/thread limit for this user.
    #[arg(long, default_value_t = 512, value_parser = clap::value_parser!(u32).range(1..=4096))]
    processes: u32,
    /// CLI arguments or writer argv, after --.
    #[arg(last = true, required = true, num_args = 1..)]
    args: Vec<std::ffi::OsString>,
}

fn inspect(root: &Path, dir: &Path, writable: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        ensure!(
            kind.is_dir() || kind.is_file(),
            "links and special files are forbidden: {}",
            path.display()
        );
        ensure!(
            entry.file_name() != ".git",
            "stage a clean tree without .git"
        );
        if kind.is_dir() {
            inspect(root, &path, writable)?;
        } else if dir == root.join("proofs") && path.extension().is_some_and(|s| s == "antt") {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                ensure!(entry.metadata()?.nlink() == 1, "hard-linked proof file");
            }
            writable.push(path);
        }
    }
    Ok(())
}

pub fn run(opts: Options) -> Result<i32> {
    ensure!(cfg!(target_os = "linux"), "sandbox requires Linux");
    let root = opts.root.canonicalize()?;
    ensure!(
        root.parent().is_some(),
        "refusing to expose the filesystem root"
    );
    let mut proofs = Vec::new();
    inspect(&root, &root, &mut proofs)?;
    let seconds = opts.seconds.to_string();
    let mut cmd = Command::new("/usr/bin/timeout");
    cmd.env_clear()
        .args(["--kill-after=2", &seconds, "/usr/bin/prlimit"])
        .arg(format!("--cpu={seconds}"))
        .arg(format!("--as={}", u64::from(opts.memory) << 20))
        .arg(format!("--nproc={}", opts.processes))
        .args([
            "--core=0",
            "--fsize=134217728",
            "--nofile=1024",
            "--",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--setenv",
            "PATH",
            "/tools/bin:/usr/local/bin:/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp/home",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--size",
            "536870912",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/tmp/home",
        ]);
    for path in [
        "/usr",
        "/bin",
        "/lib",
        "/lib64",
        "/etc/ld.so.cache",
        "/etc/alternatives",
    ] {
        if Path::new(path).exists() {
            cmd.args(["--ro-bind", path, path]);
        }
    }
    if let Some(tools) = opts.tools {
        let tools = tools.canonicalize()?;
        ensure!(
            tools.parent().is_some() && tools.join("bin").is_dir(),
            "expected a toolchain with bin/"
        );
        cmd.arg("--ro-bind").arg(tools).arg("/tools");
    }
    if opts.writer {
        ensure!(!proofs.is_empty(), "writer requires existing proofs/*.antt");
        cmd.arg("--ro-bind").arg(&root).arg("/work");
        for file in proofs {
            cmd.arg("--bind")
                .arg(&file)
                .arg(Path::new("/work").join(file.strip_prefix(&root)?));
        }
        cmd.args(["--chdir", "/work", "--"]);
    } else {
        cmd.arg("--ro-bind")
            .arg(&root)
            .arg("/input")
            .arg("--ro-bind")
            .arg(std::env::current_exe()?)
            .arg("/rattle-anything")
            .args([
                "--size",
                "1073741824",
                "--tmpfs",
                "/work",
                "--chdir",
                "/work",
                "--",
                "/bin/sh",
                "-ec",
                r#"cp -R /input/. . && exec /rattle-anything "$@""#,
                "sandbox",
            ]);
    }
    let status = cmd
        .args(opts.args)
        .status()
        .context("sandbox requires timeout, prlimit and bubblewrap")?;
    Ok(status.code().unwrap_or(1))
}
