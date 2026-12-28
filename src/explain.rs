//! `explain`: short docs on each concept, for people and agents.

use crate::lint::{RULES, Severity};
use std::fmt::Write;

pub const TOPICS: &[(&str, &str)] = &[
    (
        "ladder",
        "the four verification levels and how to climb them",
    ),
    ("loop", "the order of commands for one unit"),
    ("wire", "the line format that every harness speaks"),
    (
        "clauses",
        "how contracts see Rust values (ℕ, ℤ, List, .now)",
    ),
    (
        "runners",
        "rattle, unproved, preview and cmd: what each one proves",
    ),
    ("gate", "what a passing gate means, step by step"),
    ("rules", "every lint rule"),
    (
        "proofs",
        "answering Rattle's open goals: invariants, the default tactic, bits, casts",
    ),
    (
        "writing",
        "a program from scratch: build and run it, what Rattle lacks, slow vector casts",
    ),
    ("python", "porting Python to Rattle"),
    ("typescript", "porting TypeScript and JavaScript to Rattle"),
    ("rust", "porting Rust to Rattle"),
    ("c", "porting C to Rattle"),
    ("go", "porting Go to Rattle"),
];

pub fn explain(topic: &str) -> Option<String> {
    Some(match topic {
        "ladder" => LADDER.to_string(),
        "loop" => LOOP.to_string(),
        "wire" => WIRE.to_string(),
        "clauses" => CLAUSES.to_string(),
        "runners" => RUNNERS.to_string(),
        "gate" => GATE.to_string(),
        "rules" => rules(),
        "proofs" => include_str!("../skills/rattle-anything/proofs.md").to_string(),
        "writing" => include_str!("../skills/rattle-anything/writing.md").to_string(),
        "python" => include_str!("../skills/rattle-anything/languages/python.md").to_string(),
        "typescript" | "javascript" | "ts" | "js" => {
            include_str!("../skills/rattle-anything/languages/typescript.md").to_string()
        }
        "rust" => include_str!("../skills/rattle-anything/languages/rust.md").to_string(),
        "c" => include_str!("../skills/rattle-anything/languages/c.md").to_string(),
        "go" => include_str!("../skills/rattle-anything/languages/go.md").to_string(),
        _ => return None,
    })
}

pub fn index() -> String {
    let mut s = String::from("Topics (`rattle-anything explain <topic>`):\n\n");
    for (t, d) in TOPICS {
        let _ = writeln!(s, "  {t:<11} {d}");
    }
    s
}

fn rules() -> String {
    let mut s = String::from("Lint rules. Errors fail the gate.\n\n");
    for r in RULES {
        let sev = match r.severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Info => "info",
        };
        let _ = writeln!(s, "{} {:<5} {}", r.id, sev, r.summary);
    }
    s
}

const LADDER: &str = "\
The verification ladder. Each level keeps the ones below it.

  L0 safe        src/lib.rs, Rattle's Rust dialect. Rattle proves the port memory safe with no
                 contracts and no proofs from you. Overflow and bad indices panic, and a panic
                 aborts. Most Rust ports start here for free.
  L1 panic-free  src/lib.rt, #[never_panics]. Every +, -, *, [i] and `as` is now a proof goal
                 instead of a run-time check. The port can't abort.
  L2 total       #[total]. It also always returns: every loop and recursion needs a measure.
  L3 correct     #[total] and `ensures { result ≡ specs.f .. }`, with the spec in
                 specs/Lib.antt. The proof says the result is the spec's, for every input,
                 not just the ones recorded. The user reviews and locks the contract.

Where the original fails (an exception, a value that doesn't fit the type), a port at L1 and
up can't panic, so it leaves those inputs out of its domain with a `requires`, or returns
Option/Result. The gate counts such inputs and the user accepts them in the lock.

Climb with `rattle-anything level <dir> <level>`. The gate checks the source really reaches
the level it claims: the file, the marks, and an ensures clause at L3.
";

const LOOP: &str = "\
The loop for one unit:

  rattle-anything analyze .                          rank candidates, pick a starting level
  rattle-anything bridge FILE FN --level total       scaffold the Rattle crate
  rattle-anything record DIR                         ground truth from the original
  rattle-anything bugs DIR                           where the original itself goes wrong; the user decides
  (write the port in DIR/src/lib.rt)
  rattle-anything diff DIR --runner preview          seconds: behavior only
  rattle-anything lint DIR                           Rattle traps
  rattle-anything goals DIR                          open proof goals; --function NAME for the facts
  rattle-anything prove DIR --with CMD               an AI answers the goals, round after round
  rattle-anything diff DIR                           through Rattle's own build
  rattle-anything contract review DIR                the contract in plain words, for the user
  rattle-anything contract lock DIR                  L1 up: the user reviews and locks
  rattle-anything mutate DIR --proofs                planted bugs must fail
  rattle-anything gate DIR                           done only when this passes
  rattle-anything stress DIR                         what no proof covers: the stack, and Rattle's compiler
  rattle-anything improve DIR --at '[ARGUMENTS]'     then: keep a rewrite only if it is proved and faster

A whole program: `bridge FILE --program --args \"-l\"`. Each case runs the original with stdin
and arguments and records stdout and the exit status; the port is the function
fn NAME(input: &str, args: &[String]) -> (String, u8), and a generated shell does the IO.
`record DIR --args \"-c\"` adds an argument list; record and mutate name flags the source
has that no list uses (check what one does before recording with it: the original runs).

Several functions in one crate: bridge the first, then `bridge FILE FN --into DIR` for each
of the others. Each is a unit with its own pub fn, recording and spec; record, diff and
mutate take --unit NAME, and the gate checks every unit.

`prove DIR --with CMD --rounds N` has a command, such as an AI, answer the open goals until the
whole gate passes. It reads them on stdin and may change proofs/ only, or src/ too with --code.
Whatever else it touches, the contract above all, goes back to what it was. Without --with it
shows what the command would read.

Once the gate passes at L3 the code can be rewritten as often as you like. `improve DIR --at
'[1000000]' --note \"...\"` first takes the port for version 1. After that it judges what is in
the folder: a version that passes the whole gate and is faster is kept, and any other goes to
versions/refused/, with the last proved one put back. `--with CMD --rounds N` has a command,
such as an AI, write the next version each time; it reads what to do on stdin. Rattle proves
the answers. The speed is measured, on that one input.

Never get a pass by weakening a contract, strengthening a requires, or adding
proved = False, unproved or axioms. The gate and lint refuse those, and the lock keeps the
contract as the user reviewed it.
";

const WIRE: &str = "\
Every harness reads one case per line on stdin and answers on stdout, after printing `ready`.

  int     -?[0-9]+            42, -7
  bool    t | f
  f64     d<16 hex digits>    the IEEE 754 bits, so values round-trip exactly
  string  x<hex of UTF-8>     x68656c6c6f is \"hello\"; x alone is \"\"
  list    [v,v,...]           [] is empty
  option  n | s<v>            s42 is Some(42)
  unit    u
  char    c<decimal>          the Unicode scalar value: c97 is 'a'
  tuple   (v,v,...)           (1,t) is (1, true)
  array   [v,...]             as a list, of the array's length
  struct  {v,v,...}           the fields in their declared order
  result  k<v> | e<v> | e     Ok, Err, and an error whose value the original can't name
  enum    v<index>[{v,...}]   the variant's index in declaration order, then its fields if it
                              has any: v0, v2{5,t}

  request    <id> TAB <arg> TAB <arg> ...
  response   <id> TAB ok TAB <value>
             <id> TAB err TAB <hex of a message>     raised or returned an error
             <id> TAB range TAB <hex of a message>   a value that doesn't fit the Rattle type

A function with `&mut` parameters answers with a tuple: its return value (u for `()`), then
the final value of each `&mut` parameter, in order. A Python exception or a JS throw, from a
function whose Rattle type returns a Result, is the answer `e`: it matches any `Err`.

A harness reports a panic by dying: the runner marks the case without a response as an abort
and restarts the harness after it. Rattle panics abort with SIGILL, and stack overflows with
SIGTRAP.

To record an original in another language (Go, C, Java...), write a small program that speaks
this format and pass it to `bridge --original-cmd \"./my-harness\" --sig \"fn f(..) -> ..\"`.
";

const CLAUSES: &str = "\
Contracts are AnTT, not Rust. How clauses see values:

  u8..u64, usize        ℕ, where a - b stops at 0
  i8..i64               ℤ: x <ℤ pos 100, x +ℤ pos 1, pos 0 -ℤ pos 5
  bool                  Bool, which isn't a proposition: result ≡ true, result ≡ ltb a 3
  Vec<T>, [T; N], &[T]  List T. xs[i] gives get_elem? xs i ≡ Some v
  &str, String          the list of its bytes (not chars); char is ℕ
  f64                   Float, which the default tactic doesn't know
  x: &T                 x.now
  x: &mut T             x.old (on entry), x.new (when the borrow ends)
  Option<T>             Option T: None, Some v
  Result<T, E>          Result T E: Ok v, Err e (Ok, Err and Result come from the prelude)
  (A, B), [T; N]        A × B, flat, with .0 and .1; an array is a List T
  struct P              P, imported from Rattle.port.types, with fields as p.x
  f(a, b), xs.len()     f a b, length xs.now. Put spaces around every operator.

  ≡ equal   ≢ not equal   × and   ⊎ or   → implies   ⊥ false   ⊤ true   λ x. e  a function

In a spec's body, cond needs a Bool: test signed values with ltb_ℤ, leb_ℤ and eqb_ℤ from
RattleIntegers.Integer (the scaffold imports them when a signature has signed integers), and
unsigned ones with ltb, leb and eqb. <ℤ and ≤ℤ are types, for clauses and proofs.

An AnTT file imports nothing by itself, not even ℕ or ≡. The scaffold pastes the import block
from Rattle's `rattle` skill into each file; unused imports only draw warnings. Every `from`
line stands at the top of its file, above the first declaration.
";

const RUNNERS: &str = "\
How the port is run:

  rattle    `bazel build //harness` builds the port with Rattle's own compiler and runs it.
            The gate then runs `bazel build //:port`, which checks every proof. Needs
            Bazel, and Rattle from `rattle-anything toolchain install` or a bootstrapped one
            that RATTLE_HOME names. This is what the gate trusts.
  unproved  Rattle's own compiler builds the port and the harness step by step, as Rattle's
            bootstrap does (interface, codegen-interface, object, then `link --unproved`),
            without Bazel, and runs it: Rattle's dialect and semantics, but no proof is
            checked. Needs a compiler (RATTLE_COMPILER, the one in the Rattle folder, or
            `rattle` on the PATH; the stage-1 bootstrap compiler works) and that folder for the
            standard library's sources, compiled once per compiler into the user's cache
            (RATTLE_ANYTHING_CACHE to move it). The gate never passes on it.
  preview   rattle-anything removes contracts, ghost code, prove! and Rattle's marks, and
            compiles the port with rustc, overflow checks on. It runs in seconds and says how
            the port behaves, nothing about proofs. The gate never passes on a preview.
  cmd:...   any command that speaks the wire format.
  auto      rattle when the toolchain is there, else preview (the default).

The preview can't compile code that only Rattle has, such as a Model's view used in code,
std::slot or &pin. Use the rattle or unproved runner for those.
";

const GATE: &str = "\
`rattle-anything gate DIR` passes only when every step passes:

  level      the source reaches the level that the manifest claims
  lint       no lint errors: the build files and harness are the generated ones, with no
             axioms the user didn't allow, no extern contracts, no axiom in specs, no vacuous
             requires, no todo!()
  contract   from L1 up, the user locked the contract, and it, specs/, lemmas/, the constants
             and types they name, and the original are unchanged since
  recorded   every recorded case matches the original, which still gives the recorded answers
  domain     the inputs where the original fails, overflows or times out are as many as the
             user accepted (contract lock --accept-excluded N)
  held-out   fresh inputs from another seed, and nudges of recorded ones, match too
  proofs     `bazel build //:port` checks every proof (rattle runner only)
  requires   if the port has a `requires`: Rattle proves that it allows every recorded input
             that the original answers, but for as many as the user accepted (contract lock
             --accept-refused N; rattle runner only)
  strength   at L3: whether the contract allows only one answer, or Rattle proved that it also
             accepts one that the original doesn't give. That can be right, as when several
             answers are equally good, so it is a NOTE and never fails (rattle runner only)

At L0 Rattle checks memory safety. A lock is optional unless a signature is required.
From L1 up Rattle checks the locked contract over its domain. The behavior comparisons
cover the inputs tried. A contract may leave some behavior unspecified. `contract review` has it in plain words, with what else it would
accept, and `mutate --proofs` shows which bugs it lets through.
The lock shows accidents and careless edits. It isn't a signature: whoever can write
rattle-anything.json can also run `contract lock`, so review a change to it like one to code,
or have the user sign the lock (`contract sign`) and give the gate their public key from outside
the repository (--signers FILE, or RATTLE_ANYTHING_SIGNERS). `trust DIR` lists what a port rests on.
Rattle's own trusted base and known holes still apply (rattle/docs/THREAT_MODEL.md). One is
that a port is a library, and some of Rattle's checks run only on a whole program: rely on
its contract from a program that Rattle verified.
";
