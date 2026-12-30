# Contracts: review, lock and sign

[All docs](README.md)

A contract says what is proved about a port. An agent can write one, but only you decide that it says what you want.

```sh
rattle-anything contract review rattle/clamp-rt        # read it in plain words, with examples
rattle-anything contract lock rattle/clamp-rt          # agree to it; the gate holds it fixed
```

[The gate](gate.md#the-contract) says what the lock covers and what the review shows.

## Files that the original uses

A change in a helper can change an answer even when the original file stays the same.
`bridge`, `contract review`, `contract lock` and `trust` name the local files that the original imports,
includes or shares a Go package with and that the lock doesn't cover. They read the source, so they miss
data files, imports made at run time and other packages. Before reviewing a multi-file port, select
the local files that affect it.

```sh
rattle-anything contract track port --auto --include data/table.bin
rattle-anything contract review port
rattle-anything --json contract review port
```

Each `track` replaces the selection for the whole port. Repeat `--include FILE` for
extra files relative to the current directory, or use it alone for an exact list.
`--clear` restores the default selection. The command leaves the lock untouched.
The user reviews and locks again after changing the selection. Existing ports keep
their original comparison until tracking is enabled.

`--auto` scans local sources and manifests at each check. It uses Cargo crates and
workspaces, Go modules and workspaces, JavaScript and TypeScript packages, Python
packages and C projects with a Makefile, Meson or CMake. For loose files it scans
siblings. It includes matching files even if they are never imported. It skips the
port directory, directory symlinks and common output and cache directories such as
`target`, `node_modules`, `.venv` and `dist`. It never runs the package manager.
Check the list for missing data, generated inputs, external modules and dynamic imports.
Pin third-party tools and libraries separately.

The lock and its signature cover the selection, paths and SHA-256 of the exact bytes.
Review shows added, modified and removed files (`result.dependencies` in JSON).
Changes invalidate saved comparisons and gate results. A missing explicit file
must be restored or removed from the selection before the user can lock again.

## A lock that only you can make

An agent that can edit a port can also lock an easier contract. It can't sign one, if you keep your key from it:

```sh
rattle-anything contract sign rattle/clamp-rt --key ~/.ssh/id_ed25519      # you agree, with your SSH key
rattle-anything gate rattle/clamp-rt --signers ~/.config/rattle-anything/signers
```

You sign the whole contract, its level, what it is compared with and all that you accepted. `signers` holds the public
keys that you trust, one to a line, such as your `id_ed25519.pub`, or OpenSSH's own `allowed_signers` format. With it,
the gate refuses a lock that none of those keys signed. `RATTLE_ANYTHING_SIGNERS` names the file for every command, the
MCP server included. The tool refuses a list inside the port's own repository, since whoever edits the port could edit
that too.

What makes it worth something is where the key and the list are:

- **A key that the agent can't use.** One in a security key asks for your touch (`ssh-keygen -t ed25519-sk`). One with a
  passphrase asks for that, but not while `ssh-agent` holds it. An agent that runs as you can use any other.
- **A gate that the agent doesn't run.** On its own machine it could change the list, the variable or this tool. In CI,
  take the list from the repository's settings, and review changes to the workflow itself:

  ```yaml
  - run: |
      echo "$KEYS" > "$RUNNER_TEMP/signers"
      rattle-anything gate rattle/clamp-rt --runner rattle --signers "$RUNNER_TEMP/signers"
    env:
      KEYS: ${{ vars.RATTLE_SIGNERS }}
  ```

For a key on another device, print the text with `contract sign DIR --print > lock.txt`, sign it there with
`ssh-keygen -Y sign -n rattle-anything -f KEY lock.txt`, and bring the signature back with
`contract sign DIR --signature lock.txt.sig`. All of this needs OpenSSH 8.1 or later.

A signature doesn't expire. Someone could put back an older contract that you signed for the same function, which your
repository's history shows.

## When upstream changes

In a trusted checkout, run this on every pull request that updates an original
or its dependencies. It runs both the original and a Rust preview of the port,
so use a job without secrets or write permissions.

```sh
rattle-anything --json maintain port --output proposed
```

The command replays each unit's existing inputs, including hand-picked ones, against the updated original. It compares
the port with those fresh answers. The report lists changed outcomes by case ID and gives examples of port mismatches.
Exit 1 flags a changed reference even if the sample answers are identical. It also flags changed outcomes, mismatches,
skipped comparisons or a lack of comparable inputs. Exit 2 means the check could not finish, for example because the
baseline is missing or the contract itself changed.

Omit `--output` to check only. Otherwise give a new directory outside the scanned
sources. Keep it as a CI artifact even on exit 1. It contains proposed `cases*.jsonl`
with the same IDs, inputs and origins, plus `report.json`. Compare them with the
port's `.rattle-anything/` and inspect the upstream changes before adopting any file.
The command leaves existing recordings, the lock and saved gate results alone.

Fix mismatches, add cases for new behavior, and review the changed dependencies with `contract review`. Only the user
can decide whether to approve a new comparison. A clean maintenance check covers the recorded inputs in preview. Run
`gate --runner rattle` for held-out checks, signature policy and proofs.
