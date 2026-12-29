//! `setup`: add the MCP server and the skill to the coding agents found on this machine, or take
//! them out again with `--remove`.
//!
//! It changes one entry in each settings file and keeps the rest. The first change to a file
//! leaves a copy of it beside it. A file that can't be read as its format (JSON with comments,
//! say) isn't touched, and the user gets the entry to paste.

use crate::check::Report;
use anyhow::{Context, Result, bail};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, TableLike};

const NAME: &str = "rattle-anything";
const TRUSTED: &str = "--trusted";

macro_rules! skill_files {
    ($($name:literal),* $(,)?) => {
        /// The files of `skills/rattle-anything`: path and text.
        const SKILL_FILES: &[(&str, &str)] =
            &[$(($name, include_str!(concat!("../skills/rattle-anything/", $name)))),*];
    };
}

skill_files!(
    "SKILL.md",
    "proofs.md",
    "writing.md",
    "languages/c.md",
    "languages/go.md",
    "languages/python.md",
    "languages/rust.md",
    "languages/typescript.md",
);

#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
pub enum Agent {
    /// Claude Code
    Claude,
    /// OpenAI Codex CLI
    Codex,
    /// Cursor
    Cursor,
    /// Gemini CLI
    Gemini,
    /// OpenCode
    #[value(name = "opencode")]
    OpenCode,
}

impl Agent {
    const ALL: [Agent; 5] = [
        Agent::Claude,
        Agent::Codex,
        Agent::Cursor,
        Agent::Gemini,
        Agent::OpenCode,
    ];

    fn name(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Cursor => "cursor",
            Agent::Gemini => "gemini",
            Agent::OpenCode => "opencode",
        }
    }

    fn commands(self) -> &'static [&'static str] {
        match self {
            Agent::Claude => &["claude"],
            Agent::Codex => &["codex"],
            Agent::Cursor => &["cursor", "cursor-agent"],
            Agent::Gemini => &["gemini"],
            Agent::OpenCode => &["opencode"],
        }
    }

    /// The agent's own folder, which the user may have moved with an environment variable.
    fn dir(self, p: &Places) -> PathBuf {
        let or_home = |moved: &Option<PathBuf>, usual: &str| {
            moved.clone().unwrap_or_else(|| p.home.join(usual))
        };
        match self {
            Agent::Claude => or_home(&p.claude, ".claude"),
            Agent::Codex => or_home(&p.codex, ".codex"),
            Agent::Cursor => p.home.join(".cursor"),
            Agent::Gemini => or_home(&p.gemini_home, "").join(".gemini"),
            Agent::OpenCode => or_home(&p.xdg_config, ".config").join("opencode"),
        }
    }

    fn settings(self, p: &Places) -> PathBuf {
        match self {
            // Beside `~/.claude`, but inside a folder that CLAUDE_CONFIG_DIR names.
            Agent::Claude if p.claude.is_none() => p.home.join(".claude.json"),
            Agent::Claude => self.dir(p).join(".claude.json"),
            Agent::Codex => self.dir(p).join("config.toml"),
            Agent::Cursor => self.dir(p).join("mcp.json"),
            Agent::Gemini => self.dir(p).join("settings.json"),
            Agent::OpenCode => self.dir(p).join("opencode.json"),
        }
    }

    fn present(self, p: &Places) -> bool {
        self.dir(p).is_dir()
            || p.path.as_ref().is_some_and(|path| {
                std::env::split_paths(path).any(|d| {
                    self.commands().iter().any(|c| {
                        d.join(c).is_file()
                            || (cfg!(windows) && d.join(format!("{c}.exe")).is_file())
                    })
                })
            })
    }
}

/// Where the agents keep their files.
#[derive(Default)]
pub struct Places {
    home: PathBuf,
    claude: Option<PathBuf>,
    codex: Option<PathBuf>,
    gemini_home: Option<PathBuf>,
    xdg_config: Option<PathBuf>,
    path: Option<std::ffi::OsString>,
}

impl Places {
    pub fn from_env() -> Result<Places> {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Ok(Places {
            home: var("HOME")
                .or_else(|| var("USERPROFILE"))
                .context("no home folder: HOME is not set")?,
            claude: var("CLAUDE_CONFIG_DIR"),
            codex: var("CODEX_HOME"),
            gemini_home: var("GEMINI_CLI_HOME"),
            xdg_config: var("XDG_CONFIG_HOME"),
            path: std::env::var_os("PATH"),
        })
    }
}

pub struct Options {
    pub places: Places,
    /// Empty means every agent found.
    pub agents: Vec<Agent>,
    /// The program the agents run, with `mcp` as its argument.
    pub command: String,
    /// Give the agents every MCP tool, not only the docs. Otherwise each keeps what it has.
    pub trusted: bool,
    pub remove: bool,
    pub dry_run: bool,
}

/// This executable by its absolute path, since an agent started from a desktop may not have the
/// shell's PATH.
pub fn this_command() -> Result<String> {
    let exe = std::env::current_exe().context("finding this executable")?;
    exe.into_os_string()
        .into_string()
        .map_err(|p| anyhow::anyhow!("{p:?} isn't valid Unicode; name the program with --command"))
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Added,
    Updated,
    Unchanged,
    Removed,
    Absent,
    /// The skill folder is a link to somewhere else, such as a checkout.
    Linked,
}

#[derive(Debug, Serialize)]
struct Change {
    agent: &'static str,
    file: PathBuf,
    action: Action,
    backup: Option<PathBuf>,
    /// For an agent's server that stays: whether it has every tool, or only the docs.
    #[serde(skip_serializing_if = "Option::is_none")]
    trusted: Option<bool>,
}

#[derive(Serialize)]
struct Failure {
    agent: &'static str,
    file: PathBuf,
    error: String,
}

pub fn setup(opts: &Options) -> Result<Report> {
    let agents: Vec<Agent> = Agent::ALL
        .into_iter()
        .filter(|a| {
            if opts.agents.is_empty() {
                a.present(&opts.places)
            } else {
                opts.agents.contains(a)
            }
        })
        .collect();
    if agents.is_empty() {
        bail!(
            "no coding agent found (looked for the folders and commands of Claude Code, Codex, \
             Cursor, Gemini CLI and OpenCode); name one with --agent \
             claude|codex|cursor|gemini|opencode"
        );
    }
    let mut changes = Vec::new();
    let mut failed = Vec::new();
    for &agent in &agents {
        let settings = agent.settings(&opts.places);
        let skill_dir = agent.dir(&opts.places).join("skills").join(NAME);
        for (done, file) in [
            (server(agent, &settings, opts), &settings),
            (
                skill(&skill_dir, opts).map(|(action, backup)| (action, backup, None)),
                &skill_dir,
            ),
        ] {
            match done {
                Ok((action, backup, trusted)) => changes.push(Change {
                    agent: agent.name(),
                    file: file.clone(),
                    action,
                    backup,
                    trusted,
                }),
                Err(e) => failed.push(Failure {
                    agent: agent.name(),
                    file: file.clone(),
                    error: format!("{e:#}"),
                }),
            }
        }
    }
    report(opts, &changes, &failed)
}

fn report(opts: &Options, changes: &[Change], failed: &[Failure]) -> Result<Report> {
    let mut text = String::new();
    if opts.dry_run {
        text.push_str("Dry run: nothing is written.\n");
    }
    if !opts.remove {
        let _ = writeln!(text, "MCP server: {}", opts.command);
    }
    for c in changes {
        let action = format!("{:?}", c.action).to_lowercase();
        let _ = writeln!(text, "{:<9} {action:<9} {}", c.agent, c.file.display());
        if let Some(b) = &c.backup {
            let _ = writeln!(text, "{:20}earlier copy: {}", "", b.display());
        }
        match c.trusted {
            // What the user chose before is worth a word, since this run didn't ask for it.
            Some(true) if !opts.trusted => {
                let _ = writeln!(text, "{:20}every tool: it keeps your --trusted", "");
            }
            Some(true) => {
                let _ = writeln!(text, "{:20}every tool, as you asked", "");
            }
            _ => {}
        }
        if c.action == Action::Linked {
            let _ = writeln!(text, "{:20}a link, so its files are left as they are", "");
        }
    }
    for f in failed {
        let _ = writeln!(text, "{:<9} FAILED    {}", f.agent, f.file.display());
        for line in f.error.lines() {
            let _ = writeln!(text, "{:20}{line}", "");
        }
    }
    if failed.is_empty() && !opts.dry_run {
        text.push_str(if opts.remove {
            "Done. Restart the agents to drop the server.\n"
        } else {
            "Done. Restart the agents, then ask one to port a function to Rattle.\n\
             `rattle-anything doctor` says which tools this machine has.\n"
        });
    }
    let docs_only: Vec<&str> = changes
        .iter()
        .filter(|c| c.trusted == Some(false))
        .map(|c| c.agent)
        .collect();
    if !docs_only.is_empty() {
        let _ = writeln!(
            text,
            "\nThe MCP server gives {} only the docs. The skill has an agent run the `rattle-anything` command for \
             the rest,\nwhich works wherever it may run commands. To give it the MCP tools too, which change files \
             and run code as you:\n  rattle-anything setup --trusted",
            docs_only.join(", ")
        );
    }
    Ok(Report {
        ok: failed.is_empty(),
        json: json!({
            "command": opts.command,
            "remove": opts.remove,
            "dry_run": opts.dry_run,
            "changes": serde_json::to_value(changes)?,
            "failed": serde_json::to_value(failed)?,
        }),
        text,
    })
}

/// Changes the server's entry in a settings file, and gives the copy kept of the file.
/// Also gives whether the server has every tool, unless it is gone.
fn server(
    agent: Agent,
    path: &Path,
    opts: &Options,
) -> Result<(Action, Option<PathBuf>, Option<bool>)> {
    let old = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let text = old.as_deref().unwrap_or("");
    let edited = if agent == Agent::Codex {
        edit_toml(text, opts)
    } else {
        edit_json(agent, text, opts)
    };
    let (new, action) = edited.with_context(|| {
        if opts.remove {
            "left as it is; take the rattle-anything entry out by hand".to_string()
        } else {
            format!(
                "left as it is; add this by hand:\n{}\nThe reason",
                by_hand(agent, opts)
            )
        }
    })?;
    let trusted = (!opts.remove).then(|| is_trusted(agent, &new));
    if opts.dry_run || matches!(action, Action::Unchanged | Action::Absent) {
        return Ok((action, None, trusted));
    }
    let backup = match &old {
        Some(_) => Some(keep_copy(path)?),
        None => None,
    };
    write(path, &new)?;
    Ok((action, backup, trusted))
}

/// Whether the entry in these settings runs `mcp --trusted`.
fn is_trusted(agent: Agent, text: &str) -> bool {
    if agent == Agent::Codex {
        let Ok(doc) = text.parse::<DocumentMut>() else {
            return false;
        };
        return doc
            .get("mcp_servers")
            .and_then(|s| s.get(NAME)?.get("args")?.as_array())
            .is_some_and(|a| a.iter().any(|w| w.as_str() == Some(TRUSTED)));
    }
    let Ok(settings) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let (servers, words) = match agent {
        // As `edit_json` picks it.
        Agent::OpenCode if settings["mcp"]["servers"].is_object() => {
            (&settings["mcp"]["servers"], "command")
        }
        Agent::OpenCode => (&settings["mcp"], "command"),
        _ => (&settings["mcpServers"], "args"),
    };
    servers[NAME][words]
        .as_array()
        .is_some_and(|a| a.iter().any(|w| w == TRUSTED))
}

/// What the program is run with. A choice that the user made before stays until `--remove`.
fn arguments(agent: Agent, text: &str, opts: &Options) -> Vec<&'static str> {
    if opts.trusted || is_trusted(agent, text) {
        vec!["mcp", TRUSTED]
    } else {
        vec!["mcp"]
    }
}

fn by_hand(agent: Agent, opts: &Options) -> String {
    let edited = if agent == Agent::Codex {
        edit_toml("", opts)
    } else {
        edit_json(agent, "", opts)
    };
    edited.map(|(t, _)| t.trim_end().into()).unwrap_or_default()
}

/// `mcpServers.rattle-anything`, or in OpenCode `mcp.rattle-anything`.
fn edit_json(agent: Agent, text: &str, opts: &Options) -> Result<(String, Action)> {
    let mut doc: Value = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(text).context("it isn't plain JSON")?
    };
    let args = arguments(agent, text, opts);
    let set = match agent {
        Agent::Claude => json!({"type": "stdio", "command": opts.command, "args": args}),
        Agent::OpenCode => {
            let mut command = vec![opts.command.as_str()];
            command.extend(args);
            json!({"type": "local", "command": command})
        }
        _ => json!({"command": opts.command, "args": args}),
    };
    let key = if agent == Agent::OpenCode {
        "mcp"
    } else {
        "mcpServers"
    };
    let mut servers = object(&mut doc, key)?;
    // OpenCode also reads `mcp.servers`; a file that uses it keeps it.
    if agent == Agent::OpenCode && servers.get("servers").is_some_and(Value::is_object) {
        servers = servers["servers"].as_object_mut().expect("an object");
    }
    let old = servers.get(NAME).cloned();
    let action = if opts.remove {
        servers.shift_remove(NAME);
        removed(old.is_some())
    } else {
        // Keys that the user added, such as `env`, stay. Setting a server up means that it runs
        // here, so not at a `url`, and not turned off.
        let mut entry = old
            .as_ref()
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for k in ["url", "disabled", "enabled"] {
            entry.shift_remove(k);
        }
        for (k, v) in set.as_object().expect("an object") {
            entry.insert(k.clone(), v.clone());
        }
        let entry = Value::Object(entry);
        let action = added(old.is_some(), old.as_ref() == Some(&entry));
        servers.insert(NAME.into(), entry);
        action
    };
    // As the file was: its indentation, and whether it ends with a newline.
    let indent: String = text
        .lines()
        .find(|l| l.starts_with([' ', '\t']))
        .map(|l| {
            l.chars()
                .take_while(|c| matches!(c, ' ' | '\t'))
                .collect::<String>()
        })
        .unwrap_or_else(|| "  ".into());
    let mut out = Vec::new();
    let format = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    doc.serialize(&mut serde_json::Serializer::with_formatter(
        &mut out, format,
    ))?;
    if text.is_empty() || text.ends_with('\n') {
        out.push(b'\n');
    }
    Ok((String::from_utf8(out)?, action))
}

fn object<'a>(v: &'a mut Value, key: &str) -> Result<&'a mut Map<String, Value>> {
    v.as_object_mut()
        .context("it isn't a JSON object")?
        .entry(key)
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .with_context(|| format!("its `{key}` isn't an object"))
}

/// `[mcp_servers.rattle-anything]` in Codex's `config.toml`, however the file writes it.
fn edit_toml(text: &str, opts: &Options) -> Result<(String, Action)> {
    let mut doc: DocumentMut = text.parse().context("it isn't valid TOML")?;
    let servers = doc.entry("mcp_servers").or_insert_with(|| {
        let mut t = Table::new();
        t.set_implicit(true);
        Item::Table(t)
    });
    let inline = servers.is_inline_table();
    let servers: &mut dyn TableLike = servers
        .as_table_like_mut()
        .context("its `mcp_servers` isn't a table")?;
    let existed = servers.contains_key(NAME);
    let action = if opts.remove {
        let gone = servers.remove(NAME);
        // Comments above the table may be about something else, so they stay.
        let above = gone
            .as_ref()
            .and_then(Item::as_table)
            .and_then(|t| t.decor().prefix()?.as_str())
            .filter(|p| p.contains('#'))
            .map(str::to_string);
        if let Some(above) = above {
            let rest = doc.trailing().as_str().unwrap_or("").to_string();
            doc.set_trailing(format!("{above}{rest}"));
        }
        removed(existed)
    } else {
        if !existed {
            let new = if inline {
                toml_edit::value(toml_edit::InlineTable::new())
            } else {
                Item::Table(Table::new())
            };
            servers.insert(NAME, new);
        }
        let entry = servers
            .get_mut(NAME)
            .and_then(Item::as_table_like_mut)
            .context("its `mcp_servers.rattle-anything` isn't a table")?;
        let words = arguments(Agent::Codex, text, opts);
        let args = toml_edit::Array::from_iter(words.iter().copied());
        let is_mcp = |i: &Item| {
            i.as_array().is_some_and(|a| {
                a.iter()
                    .map(|v| v.as_str())
                    .eq(words.iter().map(|w| Some(*w)))
            })
        };
        let same = entry.get("command").and_then(Item::as_str) == Some(&opts.command)
            && entry.get("args").is_some_and(is_mcp)
            && !entry.contains_key("url")
            && !entry.contains_key("enabled");
        if !same {
            entry.remove("url");
            entry.remove("enabled");
            entry.insert("command", toml_edit::value(opts.command.as_str()));
            entry.insert("args", toml_edit::value(args));
        }
        added(existed, same)
    };
    let new = doc.to_string();
    // What Codex will read must be what was meant.
    let back: DocumentMut = new.parse().context("the edited file isn't valid TOML")?;
    let entry = back.get("mcp_servers").and_then(|s| s.get(NAME));
    let command = entry.and_then(|e| e.get("command")).and_then(Item::as_str);
    if (opts.remove && entry.is_some()) || (!opts.remove && command != Some(&opts.command)) {
        bail!("the edited file doesn't read back as meant");
    }
    Ok((new, action))
}

fn added(existed: bool, same: bool) -> Action {
    match (existed, same) {
        (_, true) => Action::Unchanged,
        (true, false) => Action::Updated,
        (false, false) => Action::Added,
    }
}

fn removed(existed: bool) -> Action {
    if existed {
        Action::Removed
    } else {
        Action::Absent
    }
}

/// Keeps the file as it was before the first change, at `<file>.rattle-anything.bak`. A copy
/// from an earlier change stays.
fn keep_copy(path: &Path) -> Result<PathBuf> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".rattle-anything.bak");
    let copy = path.with_file_name(name);
    if !copy.exists() {
        std::fs::copy(path, &copy).with_context(|| format!("copying {}", path.display()))?;
    }
    Ok(copy)
}

/// Writes through a temporary file, so a failure never leaves half a file. A linked file (from a
/// dotfiles repository, say) is written where it is. Settings can hold tokens, so the temporary
/// file is private from the start, and then gets the old file's permissions.
fn write(path: &Path, text: &str) -> Result<()> {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = path.parent().context("the file has no folder")?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let old = std::fs::metadata(&path).ok().map(|m| m.permissions());
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if old.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let result = (|| -> Result<()> {
        let mut f = options.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        if let Some(p) = old {
            std::fs::set_permissions(&tmp, p)?;
        }
        Ok(std::fs::rename(&tmp, &path)?)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("writing {}", path.display()))
}

/// The skill's folder in an agent's skills folder.
fn skill(dir: &Path, opts: &Options) -> Result<(Action, Option<PathBuf>)> {
    if dir.is_symlink() {
        return Ok((Action::Linked, None));
    }
    let have: Vec<Option<String>> = SKILL_FILES
        .iter()
        .map(|(name, _)| std::fs::read_to_string(dir.join(name)).ok())
        .collect();
    let any = have.iter().any(Option::is_some);
    let action = if opts.remove {
        removed(any)
    } else {
        let same = have
            .iter()
            .zip(SKILL_FILES)
            .all(|(h, (_, want))| h.as_deref() == Some(*want));
        added(any, same)
    };
    if !opts.dry_run {
        for (name, text) in SKILL_FILES {
            let path = dir.join(name);
            match action {
                Action::Added | Action::Updated => write(&path, text)?,
                Action::Removed if path.exists() => std::fs::remove_file(&path)
                    .with_context(|| format!("removing {}", path.display()))?,
                _ => {}
            }
        }
        if action == Action::Removed {
            // Not if someone put other files there.
            let _ = std::fs::remove_dir(dir.join("languages"));
            let _ = std::fs::remove_dir(dir);
        }
    }
    Ok((action, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(home: &Path, agents: &[Agent]) -> Options {
        Options {
            places: Places {
                home: home.into(),
                ..Places::default()
            },
            agents: agents.to_vec(),
            command: "/opt/ra".into(),
            trusted: false,
            remove: false,
            dry_run: false,
        }
    }

    fn removing(home: &Path, agents: &[Agent]) -> Options {
        Options {
            remove: true,
            ..opts(home, agents)
        }
    }

    fn put(path: PathBuf, text: &str) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn read(path: impl AsRef<Path>) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn every_agent_gets_the_server_and_the_skill_and_loses_them() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        assert!(setup(&opts(h, &Agent::ALL)).unwrap().ok);
        let p = Places {
            home: h.into(),
            ..Places::default()
        };
        for a in Agent::ALL {
            assert!(read(a.settings(&p)).contains("/opt/ra"), "{a:?}");
            let skill = a.dir(&p).join("skills/rattle-anything");
            assert!(skill.join("languages/go.md").is_file(), "{a:?}");
        }
        let again = setup(&opts(h, &Agent::ALL)).unwrap();
        assert_eq!(
            again.text.matches(" unchanged ").count(),
            10,
            "{}",
            again.text
        );
        assert!(setup(&removing(h, &Agent::ALL)).unwrap().ok);
        for a in Agent::ALL {
            assert!(!read(a.settings(&p)).contains(NAME), "{a:?}");
            assert!(!a.dir(&p).join("skills/rattle-anything").exists(), "{a:?}");
        }
    }

    #[test]
    fn the_skill_is_embedded_whole() {
        fn walk(dir: &Path, n: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { walk(&p, n) } else { *n += 1 }
            }
        }
        let mut n = 0;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("skills/rattle-anything");
        walk(&dir, &mut n);
        assert_eq!(n, SKILL_FILES.len());
    }

    #[test]
    fn json_keeps_everything_else_as_it_was() {
        let old = "{\n\t\"z\": 0.1234567890123456789,\n\t\"mcpServers\": {\n\t\t\"b\": {\n\t\t\t\"url\": \"u\"\n\t\t}\n\t},\n\t\"a\": 1\n}";
        let o = opts(Path::new("/h"), &[]);
        let (new, action) = edit_json(Agent::Cursor, old, &o).unwrap();
        assert_eq!(action, Action::Added);
        assert!(
            new.starts_with("{\n\t\"z\": 0.12345678901234568,\n\t\"mcpServers\": {\n\t\t\"b\": {")
        );
        let (back, action) =
            edit_json(Agent::Cursor, &new, &removing(Path::new("/h"), &[])).unwrap();
        assert_eq!(action, Action::Removed);
        assert_eq!(
            back,
            old.replace("0.1234567890123456789", "0.12345678901234568")
        );
    }

    #[test]
    fn an_entry_is_turned_on_and_keeps_what_the_user_added() {
        let o = opts(Path::new("/h"), &[]);
        let old = r#"{"mcp": {"servers": {"rattle-anything": {"type": "local", "command": ["/opt/ra", "mcp"], "disabled": true, "environment": {"A": "b"}}}}}"#;
        let (new, action) = edit_json(Agent::OpenCode, old, &o).unwrap();
        assert_eq!(action, Action::Updated);
        assert!(!new.contains("disabled") && new.contains("environment"));
        let old = "[mcp_servers.rattle-anything]\ncommand = \"/opt/ra\"\nargs = [\"mcp\"]\nenabled = false\n";
        let (new, action) = edit_toml(old, &o).unwrap();
        assert_eq!(action, Action::Updated);
        assert!(!new.contains("enabled"));
    }

    #[test]
    fn only_the_user_gives_every_tool_and_it_stays() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        let p = Places {
            home: h.into(),
            ..Places::default()
        };
        let trusted = || {
            Agent::ALL
                .into_iter()
                .filter(|a| is_trusted(*a, &read(a.settings(&p))))
                .count()
        };
        let first = setup(&opts(h, &Agent::ALL)).unwrap();
        assert!(first.text.contains("only the docs"), "{}", first.text);
        assert!(first.text.contains("setup --trusted"));
        assert_eq!(trusted(), 0);
        let all = Options {
            trusted: true,
            ..opts(h, &Agent::ALL)
        };
        let given = setup(&all).unwrap();
        assert_eq!(given.text.matches(" updated ").count(), 5);
        assert!(!given.text.contains("only the docs"), "{}", given.text);
        assert_eq!(trusted(), 5);
        // Running it again, or with another path, isn't a change of mind.
        let again = setup(&opts(h, &Agent::ALL)).unwrap();
        assert_eq!(again.text.matches(" unchanged ").count(), 10);
        assert_eq!(again.text.matches("keeps your --trusted").count(), 5);
        let moved = Options {
            command: "/new/ra".into(),
            ..opts(h, &Agent::ALL)
        };
        assert!(setup(&moved).unwrap().ok);
        assert_eq!(trusted(), 5);
        // Taking it out is.
        assert!(setup(&removing(h, &Agent::ALL)).unwrap().ok);
        assert!(setup(&opts(h, &Agent::ALL)).unwrap().ok);
        assert_eq!(trusted(), 0);
    }

    #[test]
    fn toml_is_edited_however_it_is_written() {
        let o = opts(Path::new("/h"), &[]);
        let r = removing(Path::new("/h"), &[]);
        let ours = "\n[mcp_servers.rattle-anything]\ncommand = \"/opt/ra\"\nargs = [\"mcp\"]\n";
        // Added at the end, and taken out again.
        let old = "# mine\nmodel = \"x\"   # keep\n\n[mcp_servers.b]\ncommand = \"b\"\n";
        let (new, _) = edit_toml(old, &o).unwrap();
        assert_eq!(new, format!("{old}{ours}"));
        assert_eq!(edit_toml(&new, &r).unwrap().0, old);
        // Values over several lines, and a table inside ours.
        let old = "[mcp_servers.rattle-anything]\ncommand = \"old\"\nargs = [\n  \"mcp\",\n  \"x\",\n]\n\n[mcp_servers.rattle-anything.env]\nA = \"b\"\n\n[tui]\nt = 1\n";
        let (new, action) = edit_toml(old, &o).unwrap();
        assert_eq!(action, Action::Updated);
        assert_eq!(
            new,
            "[mcp_servers.rattle-anything]\ncommand = \"/opt/ra\"\nargs = [\"mcp\"]\n\n[mcp_servers.rattle-anything.env]\nA = \"b\"\n\n[tui]\nt = 1\n"
        );
        assert_eq!(edit_toml(&new, &r).unwrap().0.trim(), "[tui]\nt = 1");
        // Inline tables and dotted keys.
        for old in [
            "mcp_servers = { b = { command = \"b\" } }\n",
            "[mcp_servers]\nrattle-anything = { command = \"old\" }\n",
            "mcp_servers.rattle-anything.command = \"old\"\nmodel = \"x\"\n",
            "mcp_servers.b.command = \"b\"\nmodel = \"x\"\n",
        ] {
            let (new, _) = edit_toml(old, &o).unwrap();
            assert_eq!(edit_toml(&new, &o).unwrap().1, Action::Unchanged, "{new}");
            assert!(!edit_toml(&new, &r).unwrap().0.contains(NAME), "{new}");
        }
        // Comments above our table stay when it goes.
        let old = "# about something else\n[mcp_servers.rattle-anything]\ncommand = \"old\"\n";
        assert!(
            edit_toml(old, &r)
                .unwrap()
                .0
                .contains("# about something else")
        );
        let windows = Options {
            command: r"C:\a\ra.exe".into(),
            ..opts(Path::new("/h"), &[])
        };
        assert!(edit_toml("", &windows).is_ok());
    }

    #[test]
    fn a_file_it_cannot_read_is_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        let json = "{\n  // mine\n  \"theme\": \"dark\"\n}\n";
        let toml = "model = \n";
        let g = put(h.join(".gemini/settings.json"), json);
        let c = put(h.join(".codex/config.toml"), toml);
        let r = setup(&opts(h, &[Agent::Gemini, Agent::Codex])).unwrap();
        assert!(!r.ok);
        assert!(r.text.contains("\"mcpServers\""), "{}", r.text);
        assert!(
            r.text.contains("[mcp_servers.rattle-anything]"),
            "{}",
            r.text
        );
        assert_eq!((read(g).as_str(), read(c).as_str()), (json, toml));
    }

    #[test]
    fn moved_folders_are_followed() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        let mut o = opts(h, &Agent::ALL);
        o.places.claude = Some(h.join("cc"));
        o.places.codex = Some(h.join("cx"));
        o.places.gemini_home = Some(h.join("g"));
        o.places.xdg_config = Some(h.join("x"));
        assert!(setup(&o).unwrap().ok);
        for f in [
            "cc/.claude.json",
            "cc/skills/rattle-anything/SKILL.md",
            "cx/config.toml",
            "g/.gemini/settings.json",
            "x/opencode/opencode.json",
        ] {
            assert!(h.join(f).is_file(), "{f}");
        }
        assert!(!h.join(".claude.json").exists() && !h.join(".codex").exists());
    }

    #[test]
    fn a_dry_run_writes_nothing_and_only_agents_found_are_set_up() {
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        assert!(setup(&opts(h, &[])).is_err());
        std::fs::create_dir(h.join(".cursor")).unwrap();
        let mut o = opts(h, &[]);
        o.dry_run = true;
        let r = setup(&o).unwrap();
        assert!(r.text.contains("cursor    added"), "{}", r.text);
        assert!(!r.text.contains("claude "), "{}", r.text);
        assert_eq!(std::fs::read_dir(h.join(".cursor")).unwrap().count(), 0);
    }

    #[test]
    fn the_first_copy_stays() {
        let t = tempfile::tempdir().unwrap();
        let f = put(t.path().join(".cursor/mcp.json"), "{\"a\":1}\n");
        for command in ["/one", "/two"] {
            let mut o = opts(t.path(), &[Agent::Cursor]);
            o.command = command.into();
            setup(&o).unwrap();
        }
        assert!(read(&f).contains("/two"));
        assert_eq!(
            read(f.with_file_name("mcp.json.rattle-anything.bak")),
            "{\"a\":1}\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_and_permissions_are_kept() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let t = tempfile::tempdir().unwrap();
        let h = t.path();
        let real = put(h.join("dotfiles/claude.json"), "{}\n");
        std::fs::set_permissions(&real, PermissionsExt::from_mode(0o600)).unwrap();
        symlink(&real, h.join(".claude.json")).unwrap();
        // A skill linked to a checkout: its files are the user's.
        let checkout = put(h.join("checkout/SKILL.md"), "mine");
        std::fs::create_dir_all(h.join(".claude/skills")).unwrap();
        symlink(h.join("checkout"), h.join(".claude/skills/rattle-anything")).unwrap();

        for o in [opts(h, &[Agent::Claude]), removing(h, &[Agent::Claude])] {
            let r = setup(&o).unwrap();
            assert!(r.text.contains("claude    linked"), "{}", r.text);
            assert!(h.join(".claude.json").is_symlink());
            assert_eq!(real.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(read(&checkout), "mine");
        }
    }
}
