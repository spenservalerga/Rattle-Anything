# Documentation

New here? The [main README](../README.md#try-it) ports a first function in a few minutes. Most of this is in the terminal
too: `rattle-anything explain`.

## Start

- [Install](install.md): with Cargo or the script, what else to have, and whether it works.
- [Use it from a coding agent](agents.md): Claude Code, Codex, Cursor, Gemini CLI, OpenCode, or any other with MCP or skills.
- [Examples](../examples/README.md): what has been ported and proved, with pictures.

## Port and prove

- [Port a function](porting.md): the four levels, the loop of commands, and several functions in one crate.
- [Port a whole program](whole-programs.md): a command-line tool, with its input, output and files.
- [Languages and types](languages.md): what can be ported from which language, and how to add one.
- [Verify with Rattle](verify-with-rattle.md): setting up Rattle's toolchain, step by step, and what it needs.
- [Proofs](proofs.md): written by an AI, for code that gets faster, and about two functions.

## Trust the result

- [What the gate checks](gate.md): each check, why it is there, and what a pass doesn't cover.
- [Contracts](contracts.md): reviewing, locking and signing one, and what to do when the original changes.
- [In CI](ci.md): reports, several ports at once, and storage.
- [Security](../SECURITY.md): trust boundaries, downloads, the sandbox and signed evidence.

## Look up

- [Commands and runners](commands.md): every command, and what each runner proves.
- [What has been run, and what hasn't](status.md): the evidence so far, and the known limits.
- [Following Rattle upstream](upstream.md): for maintainers: how new versions of Rattle are tried and adopted.
- [Changes](../CHANGELOG.md): what is new in each version.
