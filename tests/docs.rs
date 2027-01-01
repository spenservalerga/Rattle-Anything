//! The documentation: its links lead somewhere, it names every command, and the README's first port does what it says.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The Markdown in a folder, but for that of the ports and the originals, and what Bazel left.
fn pages(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() {
            if !matches!(name, "target" | "ports" | "originals" | "node_modules")
                && !name.starts_with('.')
                && !name.starts_with("bazel-")
            {
                pages(&path, found);
            }
        } else if name.ends_with(".md") {
            found.push(path);
        }
    }
}

/// The lines that aren't in a code block.
fn prose(text: &str) -> Vec<&str> {
    let mut code = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            code = !code;
        } else if !code {
            lines.push(line);
        }
    }
    lines
}

/// The anchors that GitHub gives the headings of a page.
fn anchors(text: &str) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut all = Vec::new();
    for line in prose(text) {
        let title = line.trim_start_matches('#');
        if title.len() == line.len() || !title.starts_with(' ') {
            continue;
        }
        let slug: String = title
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .map(|c| if c == ' ' { '-' } else { c })
            .collect();
        let count = seen.entry(slug.clone()).or_default();
        all.push(if *count == 0 {
            slug
        } else {
            format!("{slug}-{count}")
        });
        *count += 1;
    }
    all
}

/// What a page links to and shows.
fn links(text: &str) -> Vec<String> {
    let text = prose(text).join("\n");
    let mut all = Vec::new();
    for (start, end) in [("](", ')'), ("href=\"", '"'), ("src=\"", '"')] {
        for part in text.split(start).skip(1) {
            all.push(part[..part.find(end).unwrap()].to_string());
        }
    }
    all
}

#[test]
fn every_link_in_the_docs_leads_somewhere() {
    if !root().join("bench").is_dir() {
        eprintln!("skipped: the published crate leaves out what some of them lead to");
        return;
    }
    let mut found = Vec::new();
    pages(root(), &mut found);
    assert!(found.contains(&root().join("docs/README.md")));
    let mut broken = Vec::new();
    let mut checked = 0;
    for page in &found {
        for link in links(&read(page)) {
            if link.contains("://") || link.starts_with("mailto:") {
                continue;
            }
            checked += 1;
            let (path, anchor) = link.split_once('#').unwrap_or((&link, ""));
            let mut target = if path.is_empty() {
                page.clone()
            } else {
                page.parent().unwrap().join(path)
            };
            let mut fine = target.exists();
            if fine && !anchor.is_empty() {
                if target.is_dir() {
                    target.push("README.md");
                }
                fine = anchors(&read(&target)).iter().any(|a| a == anchor);
            }
            if !fine {
                broken.push(format!(
                    "{}: {link}",
                    page.strip_prefix(root()).unwrap().display()
                ));
            }
        }
    }
    assert!(checked > 100, "only {checked} links were found");
    assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
}

#[test]
fn every_page_is_in_the_index_and_every_command_in_its_table() {
    let index = read(&root().join("docs/README.md"));
    let mut found = Vec::new();
    pages(&root().join("docs"), &mut found);
    for page in found {
        let name = page.file_name().unwrap().to_str().unwrap();
        assert!(
            name == "README.md" || index.contains(&format!("]({name})")),
            "docs/README.md doesn't list {name}"
        );
    }

    let help = Command::new(env!("CARGO_BIN_EXE_rattle-anything"))
        .arg("--help")
        .output()
        .unwrap();
    let help = String::from_utf8(help.stdout).unwrap();
    let commands: Vec<&str> = help
        .lines()
        .skip_while(|l| *l != "Commands:")
        .skip(1)
        .take_while(|l| !l.is_empty())
        .filter(|l| l.starts_with("  ") && !l.starts_with("   "))
        .map(|l| l.split_whitespace().next().unwrap())
        .filter(|c| *c != "help")
        .collect();
    assert!(commands.len() > 20, "{help}");
    let table = read(&root().join("docs/commands.md"));
    for command in commands {
        let named = table.lines().filter(|l| l.starts_with("| `")).any(|l| {
            l.split('`')
                .any(|code| code.split_whitespace().next() == Some(command))
        });
        assert!(named, "docs/commands.md doesn't have `{command}`");
    }

    let version = format!("version {}.", env!("CARGO_PKG_VERSION"));
    assert!(
        read(&root().join("docs/status.md")).contains(&version),
        "docs/status.md isn't about {version}"
    );
}

#[test]
fn the_first_port_in_the_readme_does_what_it_says() {
    for tool in ["python3", "rustc"] {
        if Command::new(tool).arg("--version").output().is_err() {
            eprintln!("skipped: no {tool}");
            return;
        }
    }
    let readme = read(&root().join("README.md"));
    let part = &readme[readme.find("\n## Try it\n").unwrap()..];
    let part = &part[..part[1..].find("\n## ").unwrap()];
    let block = |language: &str| {
        let text = part.split_once(&format!("```{language}\n")).unwrap().1;
        text.split_once("```").unwrap().0
    };
    let dir = tempfile::tempdir().unwrap();
    // The commands as they are printed, without the comments.
    let run = |command: &str| {
        let line = part
            .lines()
            .find(|l| l.starts_with(&format!("rattle-anything {command} ")))
            .unwrap();
        let args = line.split('#').next().unwrap().split_whitespace().skip(1);
        let done = Command::new(env!("CARGO_BIN_EXE_rattle-anything"))
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        String::from_utf8(done.stdout).unwrap()
    };
    fs::write(dir.path().join("clamp.py"), block("python")).unwrap();
    assert!(run("analyze").contains("| `clamp` | clamp.py:1 |"));
    run("bridge");
    assert!(run("record").contains("Recorded 200 cases"));

    let port = dir.path().join("rattle/clamp-rt/src/lib.rt");
    fs::write(&port, block("rust")).unwrap();
    let said = run("diff");
    for line in block("text").lines() {
        assert!(
            said.lines().any(|l| l == line),
            "the README says {line:?}, and diff:\n{said}"
        );
    }

    let (high, low) = ("x > high {\n        high", "x < low {\n        low");
    let swapped = block("rust")
        .replace(high, "HIGH")
        .replace(low, high)
        .replace("HIGH", low);
    assert_ne!(swapped, block("rust"));
    fs::write(&port, swapped).unwrap();
    let said = run("diff");
    assert!(said.contains("200/200 recorded cases match"), "{said}");
}
