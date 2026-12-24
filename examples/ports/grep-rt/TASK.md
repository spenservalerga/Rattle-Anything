# Port `grep` to Rattle at L3 correct

- Original: the program `../../originals/grep.py` (python), run as `python3 ../../originals/grep.py`
- Signature: `fn grep(files: &[(Vec<u8>, Result<Vec<u8>, u16>)], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)`
- Claim when done: always returns, and its result meets the spec
- Write the port in `src/lib.rt`. Don't edit `harness/` or the BUILD files.

## A whole program

- Each case gives the original program its stdin and arguments and records what it prints on stdout and its exit status. What it prints on stderr counts only if the signature returns it: `(stdout, stderr, status)`.
- Port it as the function in the signature: `input` is all of stdin, `args` the arguments after the program's name. Keep reading and printing out of it.
- `shell/NAME/` is generated: it reads stdin, calls the function and prints. `diff` and `gate` run it on the recorded cases too.
- From L1 up, Rattle proves the shell with the port, if the port has no `requires`. With the clause `ensures { result ≡ specs.NAME input.now args.now }` the proof says what the whole program prints. The shell follows the port's clauses, so run `rattle-anything bridge --refresh .` after you change them.
- With `files`, each case also has a folder of files, some of them missing (error 2) or folders (error 21). The port has two functions: `NAME_files` says which files the program reads, by its arguments alone (`-` is stdin), and `NAME` gets those, in that order, with what they hold. The proof then needs a second clause, `ensures { result ≡ specs.NAME_files args.now }`. Every file is read before anything is printed, so this fits no program that must answer before its input ends.
- Name the files in the argument lists: with `--args "-n the a.txt b.txt"`, each case has an `a.txt` and a `b.txt`. In `record --inputs`, the first item is an object: `[{"-": "stdin", "a.txt": "text", "dir": {"err": 21}}, [args...]]`.
- A crash in the original is behavior to match: a Python traceback is status 1 with what was printed before it, a Rust panic status 101. Only a signal or a timeout leaves a case out.
- Give the argument lists that matter with `bridge --args "-l -w"` (repeat it), and real inputs with `record --inputs FILE`: one JSON array `[stdin, [args...]]` per line.

## The loop

```sh
rattle-anything record .            # once: ground truth from the original
rattle-anything bugs .              # where the original goes wrong: show the user, who decides what the port does
rattle-anything diff . --runner preview   # seconds: behavior only, contracts stripped
rattle-anything lint .              # Rattle traps in the port, specs and BUILD files
rattle-anything goals .             # what Rattle can't prove yet; --function NAME shows the facts
rattle-anything diff .              # through Rattle's own build
rattle-anything contract review .   # the contract in plain words, which you write above each clause
rattle-anything contract lock .     # the user reads that review and the original, then locks them
rattle-anything mutate .            # planted bugs: each must fail the cases or the proof
rattle-anything gate .              # done only when this passes
```

## Rules

- Match the original on every recorded case. Where it fails (an exception, a value outside the type), a port that can't panic leaves the input out with a `requires`, or returns Option/Result. The user accepts how many inputs are left out.
- Never get a pass by weakening a contract, strengthening a `requires`, or adding `proved = False`, `unproved` or `axioms`. If a goal can't be proved, say which and why.
- Don't edit the spec, the contract or the original after `contract lock`, or the lock itself. The gate compares them with the lock, and only the user relocks.
- A contract can be too weak and still prove. `mutate` plants bugs; each must fail.

## Rattle habits

- `+`, `-`, `*`, `[i]`, `as` and float operators are proof goals: nothing checks them at run time. Use `wrapping_add` and friends where the original wraps.
- Prefer `for` loops and indices to iterator chains and closures, which are hard to prove things about.
- Every loop needs an invariant in `proofs/Invariants.antt`; a `while` in total code also needs a measure.
- Structs and enums are linear unless they `#[derive(Drop)]`.
- Clauses are AnTT: `length xs.now`, not `xs.len()`; `≡`, not `==`; `x <ℤ pos 100` for signed values.
- In a spec's body, test signed values with `ltb_ℤ`, `leb_ℤ`, `eqb_ℤ` (from `RattleIntegers.Integer`), which give a `Bool` for `cond`; `<ℤ` is a type, for clauses and proofs.
- Read the `rattle` skill (skills/rattle/SKILL.md in Rattle's folder, which `rattle-anything toolchain status` names) before writing contracts or proofs.
