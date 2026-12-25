//! Which of an original's lines the inputs reach, and inputs that reach more of them.
//!
//! A random input seldom gets past the first check of a parser. So the watched build of an original also says
//! where each input went. One that reaches something new is kept, and the next inputs are made from those that
//! were kept, a few small changes at a time. What nothing reached is said, since nothing was compared there.

use crate::inputs::{self, Options, Rng};
use crate::sig::Signature;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::Command;

/// How a watched build says where an input went.
#[derive(Clone, Debug, Default)]
pub enum Map {
    /// It doesn't.
    #[default]
    None,
    /// The harness names the lines itself.
    Told,
    /// By numbers, each for a piece of code without a branch.
    Blocks(HashMap<u64, Block>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub function: String,
    /// The lines of the original's file, if it is that file's.
    pub lines: BTreeSet<usize>,
}

/// What an input reached that none before it did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum News {
    Nothing,
    /// The same places, from elsewhere or more often.
    Way,
    Place,
}

/// What the inputs so far have reached.
#[derive(Default)]
pub struct Reach {
    map: Map,
    /// The original's text, as its harness runs it.
    source: Vec<String>,
    places: HashSet<String>,
    ways: HashSet<String>,
    /// The lines of each function that was entered, and those that were reached.
    lines: BTreeSet<usize>,
    reached: BTreeSet<usize>,
    /// Some input ran for too long to be followed to its end, so it may have reached more.
    cut: bool,
    /// JavaScript names pieces of its text by where they start and end.
    text: Script,
}

#[derive(Default)]
struct Script {
    /// In UTF-16 units, as JavaScript counts.
    units: Vec<u16>,
    /// The original's line for each line of the text, which can differ for TypeScript.
    lines: Vec<usize>,
    entered: Vec<bool>,
    ran: Vec<bool>,
}

/// A line that nothing reached.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Missed {
    pub line: usize,
    /// The line, or the part of it that nothing reached.
    pub code: String,
}

impl Reach {
    pub fn new(map: Map, original: Option<&Path>) -> Reach {
        let text = original.and_then(|p| std::fs::read_to_string(p).ok());
        Reach {
            map,
            source: text
                .unwrap_or_default()
                .lines()
                .map(|l| l.trim().to_string())
                .collect(),
            ..Reach::default()
        }
    }

    /// Whether the original says where it goes.
    pub fn told(&self) -> bool {
        !self.places.is_empty()
    }

    /// Takes in what the harness noted for one input.
    pub fn learn(&mut self, notes: &[String]) -> News {
        let mut news = News::Nothing;
        for note in notes {
            let (kind, rest) = note.split_once('|').unwrap_or((note, ""));
            let found = match kind {
                "reach" => self.blocks(rest),
                "function" => {
                    self.lines.extend(ranges(rest));
                    News::Nothing
                }
                "went" => self.went(rest),
                "script" => {
                    self.script(rest);
                    News::Nothing
                }
                "ran" => self.ran(rest),
                "cut" => {
                    self.cut = true;
                    News::Nothing
                }
                _ => News::Nothing,
            };
            news = news.max(found);
        }
        news
    }

    fn see(&mut self, place: String, way: String) -> News {
        if self.places.insert(place) {
            self.ways.insert(way);
            News::Place
        } else if self.ways.insert(way) {
            News::Way
        } else {
            News::Nothing
        }
    }

    /// `ID:TIMES` for each block, both in hex.
    fn blocks(&mut self, said: &str) -> News {
        let mut news = News::Nothing;
        for word in said.split_whitespace() {
            let (id, times) = word.split_once(':').unwrap_or((word, "1"));
            let Ok(id) = u64::from_str_radix(id, 16) else {
                continue;
            };
            if let Map::Blocks(all) = &self.map {
                // Not the original's: the harness itself, or another file.
                if all.get(&id).is_none_or(|b| b.lines.is_empty()) {
                    continue;
                }
            }
            let often = often(u64::from_str_radix(times, 16).unwrap_or(1));
            news = news.max(self.see(id.to_string(), format!("{id}:{often}")));
        }
        news
    }

    /// `LINE>LINE:TIMES` for each step from one line to the next.
    fn went(&mut self, said: &str) -> News {
        let mut news = News::Nothing;
        for word in said.split_whitespace() {
            let (step, times) = word.split_once(':').unwrap_or((word, "1"));
            let Some((_, Ok(to))) = step.split_once('>').map(|(a, b)| (a, b.parse())) else {
                continue;
            };
            self.reached.insert(to);
            self.lines.insert(to);
            let often = often(times.parse().unwrap_or(1));
            // A step is a branch taken, and so a place of its own.
            news = news.max(self.see(step.to_string(), format!("{step}:{often}")));
        }
        news
    }

    /// The text that JavaScript runs, and the original's line for each of its lines.
    fn script(&mut self, said: &str) {
        let Some((lines, text)) = said.split_once('|') else {
            return;
        };
        let units: Vec<u16> = text.encode_utf16().collect();
        if self.text.units.len() != units.len() {
            self.text.entered = vec![false; units.len()];
            self.text.ran = vec![false; units.len()];
        }
        self.text.units = units;
        self.text.lines = lines
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
    }

    /// `START-END:TIMES` for each piece that ran, then `|` and `START-END` for each function entered.
    fn ran(&mut self, said: &str) -> News {
        let mut news = News::Nothing;
        let (pieces, entered) = said.split_once('|').unwrap_or((said, ""));
        let piece = |word: &str| -> Option<(usize, usize)> {
            let (a, b) = word.split_once('-')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        };
        for (a, b) in entered.split_whitespace().filter_map(piece) {
            for x in self.text.entered.iter_mut().take(b).skip(a) {
                *x = true;
            }
        }
        for word in pieces.split_whitespace() {
            let (at, times) = word.split_once(':').unwrap_or((word, "1"));
            let Some((a, b)) = piece(at) else { continue };
            let mut fresh = false;
            for x in self.text.ran.iter_mut().take(b).skip(a) {
                fresh |= !*x;
                *x = true;
            }
            let often = often(times.parse().unwrap_or(1));
            self.places.insert(at.to_string());
            let way = self.ways.insert(format!("{at}:{often}"));
            news = news.max(match (fresh, way) {
                (true, _) => News::Place,
                (false, true) => News::Way,
                _ => News::Nothing,
            });
        }
        news
    }

    /// Each line with code in the functions that were entered, and whether it was reached: Some(code) for a
    /// line of which nothing, or only a part, was.
    fn all(&self) -> BTreeMap<usize, Option<String>> {
        let mut out = BTreeMap::new();
        if !self.text.units.is_empty() {
            return self.text.all();
        }
        let (mut lines, mut reached) = (self.lines.clone(), self.reached.clone());
        if let Map::Blocks(all) = &self.map {
            let was = |id: &u64| self.places.contains(&id.to_string());
            let entered: HashSet<&str> = all
                .iter()
                .filter(|(id, _)| was(id))
                .map(|(_, b)| b.function.as_str())
                .collect();
            for (id, b) in all {
                if was(id) {
                    reached.extend(&b.lines);
                }
                if entered.contains(b.function.as_str()) {
                    lines.extend(&b.lines);
                }
            }
        }
        for l in lines {
            let code = l.checked_sub(1).and_then(|l| self.source.get(l));
            let Some(code) = code.filter(|c| says_something(c)) else {
                continue;
            };
            out.insert(l, (!reached.contains(&l)).then(|| code.clone()));
        }
        out
    }

    pub fn missed(&self) -> Vec<Missed> {
        if self.cut {
            return vec![];
        }
        self.all()
            .into_iter()
            .filter_map(|(line, code)| code.map(|code| Missed { line, code }))
            .collect()
    }

    /// What was reached, for a person, or None if the original doesn't say.
    pub fn text(&self, file: &str) -> Option<String> {
        const MOST: usize = 12;
        if !self.told() {
            return None;
        }
        let lines = self.all();
        let all = lines.len();
        if self.cut {
            return Some(format!(
                "The inputs reach at least {} of the {all} lines in the functions of `{file}` that they enter. Some take \
                 too long to follow to their end. With Python 3.12 or later, this says which lines they don't reach.\n",
                lines.values().filter(|l| l.is_none()).count()
            ));
        }
        let missed = self.missed();
        if all == 0 {
            return None;
        }
        if missed.is_empty() {
            return Some(format!(
                "The inputs reach every line of the functions of `{file}` that they enter ({all} line{}).\n",
                if all == 1 { "" } else { "s" }
            ));
        }
        let mut text = format!(
            "The inputs reach {} of the {all} lines in the functions of `{file}` that they enter. Not reached:\n\n",
            all - missed.len()
        );
        let groups = together(&missed);
        for (from, to, code) in groups.iter().take(MOST) {
            let code: String = code.chars().take(100).collect();
            text.push_str(&if from == to {
                format!("- line {from}: `{code}`\n")
            } else {
                format!("- lines {from}-{to}, from `{code}`\n")
            });
        }
        if groups.len() > MOST {
            text.push_str(&format!("- and {} more places\n", groups.len() - MOST));
        }
        Some(text)
    }
}

/// Lines that follow each other, as one.
fn together(missed: &[Missed]) -> Vec<(usize, usize, String)> {
    let mut out: Vec<(usize, usize, String)> = Vec::new();
    for m in missed {
        match out.last_mut() {
            Some((_, to, _)) if *to + 1 == m.line => *to = m.line,
            _ => out.push((m.line, m.line, m.code.clone())),
        }
    }
    out
}

/// Whether a line has more than brackets and an `else`.
fn says_something(code: &str) -> bool {
    let code = code.trim();
    let word: String = code
        .chars()
        .filter(|c| c.is_alphanumeric() || !c.is_ascii())
        .collect();
    !word.is_empty()
        && !matches!(word.as_str(), "else" | "end" | "try" | "finally" | "do")
        && !["//", "/*", "* ", "#include"]
            .iter()
            .any(|p| code.starts_with(p))
}

/// Once, twice, up to 4 times, up to 8 and so on, as fuzzers count.
fn often(times: u64) -> u32 {
    times.max(1).ilog2().min(7)
}

/// `3-5,9` as numbers.
fn ranges(said: &str) -> Vec<usize> {
    said.split(',')
        .flat_map(|r| {
            let (a, b) = r.split_once('-').unwrap_or((r, r));
            match (a.trim().parse(), b.trim().parse()) {
                (Ok(a), Ok(b)) => (a..=b).collect::<Vec<usize>>(),
                _ => vec![],
            }
        })
        .collect()
}

impl Script {
    fn all(&self) -> BTreeMap<usize, Option<String>> {
        let mut out: BTreeMap<usize, Option<String>> = BTreeMap::new();
        let mut start = 0;
        for (n, line) in self.units.split(|u| *u == u16::from(b'\n')).enumerate() {
            let end = start + line.len();
            let pick = |ran: bool| -> String {
                let units: Vec<u16> = (start..end)
                    .filter(|&i| self.entered[i] && self.ran[i] == ran)
                    .map(|i| self.units[i])
                    .collect();
                String::from_utf16_lossy(&units).trim().to_string()
            };
            let (ran, not) = (pick(true), pick(false));
            let at = self.lines.get(n).copied().unwrap_or(n + 1);
            start = end + 1;
            if at == 0 {
                continue;
            }
            if says_something(&not) {
                out.insert(at, Some(not));
            } else if says_something(&ran) {
                out.entry(at).or_insert(None);
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------------------------
// The blocks of a compiled original

/// Where each line's code starts in a program: None for what isn't the original's. Sorted.
pub type Places = Vec<(u64, Option<usize>)>;

/// The line of the original that the code at an address belongs to.
pub fn line_at(places: &Places, at: u64) -> Option<usize> {
    let i = places.partition_point(|(start, _)| *start <= at);
    places[i.checked_sub(1)?].1
}

/// Reads the blocks of a program and their lines from its disassembly. A block is named by where it is from
/// `base`, a function of the harness: where it starts, or with `calls`, where its call to the coverage hook
/// returns to. None without a disassembler.
pub fn blocks(
    bin: &Path,
    base: &str,
    file: &Path,
    starts: Option<&[u64]>,
) -> Option<(Map, Places)> {
    let tool = ["objdump", "llvm-objdump"]
        .into_iter()
        .find(|t| crate::runners::which(t).is_some())?;
    let out = Command::new(tool)
        .args(["-d", "-l", "-C", "--no-show-raw-insn"])
        .arg(bin)
        .output()
        .ok()?;
    let (map, places) = read_blocks(&String::from_utf8_lossy(&out.stdout), base, file, starts);
    (!map.is_empty()).then_some((Map::Blocks(map), places))
}

fn read_blocks(
    dump: &str,
    base: &str,
    file: &Path,
    starts: Option<&[u64]>,
) -> (HashMap<u64, Block>, Places) {
    const HOOK: &str = "__sanitizer_cov_trace_pc";
    let file = file.display().to_string();
    let mut at_base = 0u64;
    let mut function = String::new();
    // Each line of the file where its code starts: the address, the line and the function.
    let mut rows: Vec<(u64, usize, String)> = Vec::new();
    let mut places = Places::new();
    // Each block's start, and its name's address.
    let mut found: Vec<(u64, u64)> = Vec::new();
    let mut line: Option<Option<usize>> = None;
    let mut first: Option<u64> = None;
    let mut called: Option<u64> = None;
    for l in dump.lines() {
        let l = l.strip_prefix("; ").unwrap_or(l);
        // `0000000000401136 <f>:`
        if let Some((at, name)) = l
            .strip_suffix(">:")
            .and_then(|l| l.split_once(" <"))
            .and_then(|(at, name)| Some((u64::from_str_radix(at.trim(), 16).ok()?, name)))
        {
            // A closure belongs to the function that it's in.
            function = name.split("::{closure").next().unwrap_or(name).to_string();
            if name.trim_start_matches('_') == base {
                at_base = at;
            }
            (line, first, called) = (Some(None), Some(at), None);
            continue;
        }
        if l.starts_with([' ', '\t']) {
            let Some((at, code)) = l.trim_start().split_once(':') else {
                continue;
            };
            let Ok(at) = u64::from_str_radix(at, 16) else {
                continue;
            };
            if let Some(n) = line.take() {
                places.push((at, n));
                if let Some(n) = n {
                    rows.push((at, n, function.clone()));
                }
            }
            if let Some(call) = called.take() {
                found.push((first.take().unwrap_or(call), at));
            }
            let code = code.trim_start();
            if (code.starts_with("call") || code.starts_with("bl"))
                && code
                    .split_once('<')
                    .is_some_and(|(_, n)| n.trim_start_matches('_').starts_with(&HOOK[2..]))
                && !code.contains("_guard")
            {
                called = Some(at);
            }
            continue;
        }
        // `/src/a.c:12`, or `/src/a.c:12 (discriminator 3)`
        let l = l.split(" (").next().unwrap_or(l);
        if let Some((f, n)) = l.rsplit_once(':') {
            if let Ok(n) = n.trim().parse() {
                line = Some((f == file).then_some(n));
            }
        }
    }
    if let Some(starts) = starts {
        found = starts
            .iter()
            .map(|s| {
                let at = s.wrapping_add(at_base);
                (at, at)
            })
            .collect();
    }
    found.sort_unstable();
    let mut out: HashMap<u64, Block> = HashMap::new();
    for (at, n, function) in rows {
        let i = found.partition_point(|(start, _)| *start <= at);
        let Some((_, name)) = i.checked_sub(1).map(|i| found[i]) else {
            continue;
        };
        let b = out.entry(name.wrapping_sub(at_base)).or_default();
        b.function = function;
        b.lines.insert(n);
    }
    places.sort_unstable();
    (out, places)
}

/// The blocks that the Go rewriter lists: `ID FROM TO FILE|FUNCTION` on each line.
pub fn go_blocks(list: &str, original: &Path) -> Map {
    let original = original.display().to_string();
    let mut out = HashMap::new();
    for l in list.lines() {
        let mut words = l.splitn(4, ' ');
        let mut number = || words.next()?.parse::<usize>().ok();
        let (Some(id), Some(from), Some(to)) = (number(), number(), number()) else {
            continue;
        };
        let Some((file, function)) = words.next().and_then(|w| w.rsplit_once('|')) else {
            continue;
        };
        let block = Block {
            function: function.to_string(),
            lines: if file == original {
                (from..=to).collect()
            } else {
                BTreeSet::new()
            },
        };
        out.insert(id as u64, block);
    }
    Map::Blocks(out)
}

// ---------------------------------------------------------------------------------------------
// The search

/// Makes inputs from those that reached something new.
pub struct Explorer {
    sig: Signature,
    opts: Options,
    rng: Rng,
    pub reach: Reach,
    /// The inputs that reached something new.
    kept: Vec<Vec<Value>>,
    /// Which of them reached a new place.
    far: Vec<usize>,
    tried: HashSet<String>,
}

impl Explorer {
    pub fn new(sig: &Signature, opts: Options, seed: u64, reach: Reach) -> Explorer {
        Explorer {
            sig: sig.clone(),
            opts,
            rng: Rng::new(seed ^ 0xc0fe),
            reach,
            kept: Vec::new(),
            far: Vec::new(),
            tried: HashSet::new(),
        }
    }

    pub fn learn(&mut self, args: &[Value], notes: &[String]) -> News {
        self.tried.insert(Value::Array(args.to_vec()).to_string());
        let news = self.reach.learn(notes);
        if news > News::Nothing {
            self.kept.push(args.to_vec());
        }
        if news == News::Place {
            self.far.push(self.kept.len() - 1);
        }
        news
    }

    /// Up to `most` of the inputs from `from` on that went another way than those before them.
    pub fn others(&self, from: usize, most: usize) -> Vec<Vec<Value>> {
        let all = &self.kept[from.min(self.kept.len())..];
        let step = all.len().div_ceil(most.max(1)).max(1);
        all.iter().step_by(step).cloned().collect()
    }

    pub fn kept(&self) -> usize {
        self.kept.len()
    }

    /// New inputs, each a few changes away from one that was kept.
    pub fn next(&mut self, count: usize) -> Vec<Vec<Value>> {
        let mut out = Vec::new();
        if self.kept.is_empty() || self.sig.params.is_empty() {
            return out;
        }
        for _ in 0..count * 10 {
            if out.len() == count {
                break;
            }
            let (n, far) = (self.kept.len(), self.far.len());
            // Mostly one that was the first at some place, and of those mostly one of the latest.
            let latest = |rng: &mut Rng, n: usize| n - 1 - rng.below(n.min(8) as u64) as usize;
            let from = match self.rng.below(10) {
                0..=3 if far > 0 => self.far[latest(&mut self.rng, far)],
                4..=6 if far > 0 => self.far[self.rng.below(far as u64) as usize],
                7 => latest(&mut self.rng, n),
                _ => self.rng.below(n as u64) as usize,
            };
            let args = inputs::grow(&self.sig, &self.kept, from, &mut self.rng, &self.opts);
            if self.tried.insert(Value::Array(args.clone()).to_string()) {
                out.push(args);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_from_the_blocks_that_ran() {
        // Two blocks: the function's first, and one for line 4.
        let dump = "\
0000000000001000 <main>:
main():
/x/harness.c:9
    1000:	call   2000 <f>
    1005:	ret

0000000000002000 <f>:
f():
/x/a.c:1
    2000:	push   %rbp
    2001:	call   3000 <__sanitizer_cov_trace_pc>
/x/a.c:2 (discriminator 2)
    2006:	mov    %eax,%ebx
    2008:	je     200f <f+0xf>
/x/a.c:4
    200a:	call   3000 <__sanitizer_cov_trace_pc>
    200f:	ret
";
        let file = Path::new("/x/a.c");
        let (map, places) = read_blocks(dump, "main", file, None);
        let at = [0x1001, 0x2002, 0x2008, 0x200c, 0x100].map(|a| line_at(&places, a));
        assert_eq!(at, [None, Some(1), Some(2), Some(4), None]);
        let lines = |id: u64| map[&id].lines.iter().copied().collect::<Vec<_>>();
        assert_eq!(map.len(), 2, "{map:?}");
        assert_eq!(lines(0x1006), [1, 2]);
        assert_eq!(lines(0x100f), [4]);
        let mut r = Reach::new(Map::Blocks(map), None);
        r.source = ["int f(int x) {", "  if (x)", "", "    return 1;"]
            .map(|l| l.trim().to_string())
            .to_vec();
        assert_eq!(r.learn(&["reach|1006:1 5:1".into()]), News::Place);
        assert_eq!(r.missed().len(), 1);
        assert_eq!(r.missed()[0].line, 4);
        assert_eq!(r.learn(&["reach|1006:1".into()]), News::Nothing);
        assert_eq!(r.learn(&["reach|1006:9".into()]), News::Way);
        assert_eq!(r.learn(&["reach|100f:1".into()]), News::Place);
        assert!(r.text("a.c").unwrap().contains("reach every line"));

        // By where each block starts, as Rust says it.
        let (map, _) = read_blocks(dump, "main", file, Some(&[0x1000, 0x100a]));
        assert_eq!(map[&0x1000].lines.len(), 2);
        assert_eq!(map[&0x100a].lines.len(), 1);
    }

    #[test]
    fn a_part_of_a_line_can_be_missed() {
        let mut r = Reach::default();
        let text = "function f(x) {\n  if (x) return 1;\n  return 2;\n}";
        let at = text.find("return 1").unwrap();
        let notes = [
            format!("script|1 2 3 4|{text}"),
            format!("ran|0-{at}:1 {}-{}:1|0-{}", at + 9, text.len(), text.len()),
        ];
        assert_eq!(r.learn(&notes), News::Place);
        assert_eq!(
            r.missed(),
            [Missed {
                line: 2,
                code: "return 1;".into()
            }]
        );
        assert!(r.text("f.js").unwrap().contains("reach 2 of the 3 lines"));
    }

    #[test]
    fn lines_that_a_harness_tells() {
        let mut r = Reach {
            source: ["def f(x):", "if x:", "return 1", "else:", "return 2"]
                .map(String::from)
                .to_vec(),
            ..Reach::default()
        };
        let notes = |went: &str| ["function|1-3,5".to_string(), format!("went|{went}")];
        assert_eq!(r.learn(&notes("0>1:1 1>2:1 2>5:1")), News::Place);
        assert_eq!(r.missed()[0].line, 3);
        assert_eq!(r.learn(&notes("0>1:1 1>2:1 2>3:1")), News::Place);
        assert!(r.missed().is_empty());
        // Of one that isn't followed to its end, nothing is known not to be reached.
        let mut r = Reach {
            source: ["def f(x):", "x()", "y()"].map(String::from).to_vec(),
            ..Reach::default()
        };
        r.learn(&["function|2,3".into(), "went|0>2:1".into(), "cut|".into()]);
        assert!(r.missed().is_empty());
        assert!(r.text("f.py").unwrap().contains("at least 1 of the 2"));
    }
}
