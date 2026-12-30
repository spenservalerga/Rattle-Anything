# Use it from a coding agent

[All docs](README.md)

`rattle-anything setup` connects the coding agents it finds: Claude Code, Codex, Cursor, Gemini
CLI and OpenCode. Each gets the MCP server in its user settings and the skill in its skills
folder. Restart the agent afterwards.

```sh
rattle-anything setup --dry-run           # what would change; writes nothing
rattle-anything setup                     # every agent found
rattle-anything setup --agent codex       # only this one; repeat for more
rattle-anything setup --remove            # takes the server and the skill out again
```

It changes only its own entry, and leaves the first version of each settings file beside it as
`<file>.rattle-anything.bak`. If it can't read a file (JSON with comments, say), it leaves the
file alone and prints the entry to paste. The skill's files are replaced by this version's,
unless the folder is a link. If you use the Claude Code plugin below, you don't need `setup`
for Claude Code.

Or connect an agent yourself:

- **Skill.** [`skills/rattle-anything`](../skills/rattle-anything/SKILL.md) follows the Agent
  Skills format. It tells an agent the loop, the ladder and the rules, and points it at
  Rattle's own `rattle` and `antt` skills for the proof language.
- **MCP.** `rattle-anything mcp`, also declared in [`.mcp.json`](../.mcp.json). By default it has only the docs,
  `explain`, and an agent with the skill runs the `rattle-anything` command for the rest. `rattle-anything setup
  --trusted`, or `mcp --trusted` in the settings, adds the other tools, which change files and run code as you: only you
  should turn them on.
- **Claude Code plugin.** This repository is a plugin marketplace: `/plugin marketplace add
  spenservalerga/Rattle-Anything`, then `/plugin install rattle-anything@rattle-anything`.
