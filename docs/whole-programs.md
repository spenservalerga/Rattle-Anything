# Port a whole program

[All docs](README.md)

A command-line tool ports as a whole: stdin and arguments in, stdout and exit status out.

```sh
rattle-anything bridge wc.py --program --args "" --args "-l" --args "-w -c" --level total
rattle-anything record rattle/wc-rt          # runs `python3 wc.py ARGS < input` once per case
```

## What is recorded

The original runs as a process for each case, so a program in any language works: the
extension picks Python, Node (JS or TS) or a Rust file that rustc compiles, and `--program-cmd
"ruby wc.rb"` names any other command. Inputs are texts that programs trip on (empty, no final
newline, blank lines, tabs and other whitespace, Unicode, CSV), each tried with every `--args`
list; `record --args "-c"` adds an argument list to the project and records with it, and
`record --inputs FILE` adds real inputs, one `[stdin, [args...]]` per line. When the original's
source names a flag (a string literal like `"-c"` or `"--words"`) that no list uses, `record`
and `mutate` name it and the command that adds it. They only suggest it: recording runs the
original, and a flag like `--delete` is yours to judge. A crash in the original is behavior to
match: a Python traceback is status 1, a Rust panic 101.

## What you write

The port is one function, `fn wc(input: &str, args: &[String]) -> (String, u8)`, which climbs
the ladder like any other. `--bytes` makes it one of raw bytes, for a program whose input,
arguments or output needn't be UTF-8, and `--errors` adds what it prints on stderr, which is
otherwise not compared: `fn wc(input: &[u8], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)`.

A generated shell, `shell/wc/`, reads stdin, calls the function and prints. `diff` and the gate replay
the recording through the function and through the built program end to end.

## What is proved

**From L1 up, Rattle proves the shell too, and so the whole program.** It is written over the system
calls that Rattle's standard library describes, with a contract and a proof that are generated with it:

| The port | What is proved of the program |
|---|---|
| L3, with `ensures { result ≡ specs.wc input.now args.now }` | When it exits, it has read all of its input, printed just what the spec says, and made no other system call |
| L1, L2 or another contract | It never panics, reads all of its input before it prints, and makes no other system call |
| L0, or with a `requires` | Nothing: the shell is plain Rust, and the gate says why |

If a read or a write fails, it exits with 74, as it does when a program of text gets bytes that aren't UTF-8.
The proof doesn't say that the program ends, since its input may never end. What the system calls do is taken
on trust. [`wc` and `grep`, proved this way.](../examples/README.md#a-whole-program)

## Programs that read files

A program that reads files takes `--files`. Name them in the argument lists, and each case has a folder with files of
those names in it, some of them missing or folders themselves:

```sh
rattle-anything bridge grep.py --files --args "the a.txt b.txt" --args "-v the -" --level correct
```

The port has two functions. The first says which files the program reads, by its arguments alone, and the second gets
them, in that order, each with what it holds or with Linux's number for why it can't be read:

```rust
fn grep_files(args: &[Vec<u8>]) -> Vec<Vec<u8>>
fn grep(files: &[(Vec<u8>, Result<Vec<u8>, u16>)], args: &[Vec<u8>]) -> (Vec<u8>, Vec<u8>, u8)
```

`-` is stdin. The shell opens, reads and closes the files, and at L3 Rattle proves that it reads just those, whole and in
order, for reading only. It reads them all before it prints anything, holds them in memory, and doesn't write to files.
Neither function takes a `requires`: anyone can run a program on any file.

## Limits

A whole program reads stdin and the files that its arguments name, not files that other files name. It writes no
files, and prints once it has read everything.
