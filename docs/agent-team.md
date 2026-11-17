---
type: reference
status: draft
updated: 2026-11-17
---

# Assetarium — Agent Team and Configuration

**Recommendation.** Run the lead session on Opus. Put the engineers on Sonnet in separate git worktrees, the architect and the end-of-phase reviewer on Opus, and the maintenance roles on Haiku. Use ordinary subagents, not the experimental agent-teams feature. Do the bulk classification as a CLI batch job; the agents write its rules and audit its output.

The role files are in `.claude/agents/` and the working contract is in `CLAUDE.md`. They follow the current Claude Code documentation and have not been run yet; section 6 is the smoke test. Plan: [`plan.md`](plan.md).

## 1. Orchestrator

| Seat | Model | Effort | Why |
|---|---|---|---|
| Lead (your main session) | `opus` | `high` | The lead decomposes work, freezes contracts, merges and judges evidence. Its mistakes multiply across every worker, and its share of tokens is small because workers do the reading. Opus is already the default model on Pro, Max, Team, Enterprise and the API |
| Lead, for Phase 0 decisions and the end-of-phase review | `fable`, if your plan includes it | default | The documentation positions it for architecture decisions and long sessions. It is never a default; you select it with `/model fable`. Optional |
| Engineers | `sonnet` | default | Volume work against frozen contracts and tests |
| Architect, fresh-eyes reviewer | `opus` | `high` | Few calls, high consequence, read-only |
| Pack intake, classifier | `haiku` | `low` | Summarizing deterministic reports and labelling against a fixed vocabulary |

Two points behind this table:

- A subagent with no `model`, or with `model: inherit`, runs on the lead's model. With an Opus lead that makes every worker an Opus session, including the classifier. Every role here sets its model explicitly.
- A per-invocation override beats the file. "Use core-engineer on opus for WP-03" is how to give one hard package (the ledger reconciler, for example) a stronger model without editing the role.

`opusplan` is not useful here. It switches the main session between Opus and Sonnet at the plan boundary, and in this setup the main session does not implement.

Start the lead with `claude --model opus`, then `/effort high`.

## 2. Roster

### Build team

| Role | Model | Tools | Isolation | Owns | Does not touch |
|---|---|---|---|---|---|
| `asset-architect` | opus, high | Read, Glob, Grep, WebSearch, WebFetch | none | Nothing; proposes contracts and work packages | Any file |
| `core-engineer` | sonnet | Read, Glob, Grep, Bash, Edit, Write | worktree, passed per call | `crates/asset-core/`, `rules/` | Other crates, `src/` |
| `analyzer-engineer` | sonnet | same | worktree, passed per call | `crates/asset-analyze/`, `crates/asset-render/`, `datasets/` | Index schema, CLI |
| `surface-engineer` | sonnet | same | worktree, passed per call | `crates/asset-catalog/`, `crates/assetarium-cli/` | Core internals |
| `ui-engineer` | sonnet | same | worktree, passed per call | `src/`, `src-tauri/` | Rust crates under `crates/` |
| `qa-verifier` | sonnet | Read, Glob, Grep, Bash | none | Evidence under `docs/evidence/` | Source |
| `fresh-eyes-reviewer` | opus, high | Read, Glob, Grep | none | A findings list | Any file |

### Maintenance team

| Role | Model | Tools | Job |
|---|---|---|---|
| `pack-intake` | haiku, low | Read, Glob, Grep, Bash | Runs `pack update` in report mode and `doctor`, summarizes the diff, flags anything that is not a plain move or addition |
| `asset-classifier` | haiku, low | Read, Bash | Labels the low-confidence queue interactively from contact sheets, writes through `assetarium-cli tag` only |
| `taxonomy-curator` | sonnet | Read, Glob, Grep, Bash, Edit, Write | Owns `taxonomy.yaml` and the rule packs, audits classifier samples, promotes repeated model decisions into rules |

Ten role files is not a ten-agent team. A definition costs nothing until it is invoked.

### Who runs when

| Phase | Roles |
|---|---|
| 0. Spikes | Lead, `asset-architect`, `core-engineer` (throwaway scripts, serial) |
| Contracts | Lead, `asset-architect` |
| 1 to 3. Core, MCP, pack update | `core-engineer` and `surface-engineer` in parallel, `qa-verifier` per candidate, `fresh-eyes-reviewer` at the end of each phase |
| 4. Analyzers and previews | Add `analyzer-engineer` |
| 5. Classification | `core-engineer` for the rules engine, `taxonomy-curator` for content |
| 6. Desktop app | Add `ui-engineer`; it can start after Phase 4 |
| Operations | `pack-intake`, `asset-classifier`, `taxonomy-curator` |

## 3. Operating rules

These are in `CLAUDE.md`; the reasons are here.

| Rule | Reason |
|---|---|
| Commit contracts to the default branch before any parallel work | `isolation: worktree` branches from the default branch, not from the lead's working tree. Uncommitted contracts are invisible to workers |
| Pass `isolation: worktree` on the call, not in the role file | A frontmatter value cannot be switched off per call, so it would force a worktree in serial Phase 0. Passing it on the call also stops a named subagent from becoming an agent-teams teammate if teams are ever enabled. Changed 2026-11-17 after the role check |
| One role per path | Iconarium lesson 12: disjoint ownership and separate worktrees for agents that compile the same workspace |
| The lead merges and runs `just ci` | One integrator. Workers hand back a branch and a report, not a merged tree |
| QA gets a commit SHA and confirms `git rev-parse HEAD` first | Otherwise QA may verify a clean tree that is not the candidate |
| Any change after QA invalidates the affected checks | Same discipline as your toolbox's frozen-candidate rule |
| Stop after two failed repairs without a new hypothesis | Prevents retry loops that turn tests green by weakening them |
| A reviewer with fresh context at the end of each phase | Iconarium's review found three High findings its own tests missed (lesson 9). Running the same review in Codex as well gives you a reviewer whose errors are less correlated with the builders' |

## 4. Maintenance operations

Every operation is a CLI command that works without a model. The agent reads the result and decides what needs your attention. The commands below are proposed; their names and flags are settled in the contracts step, and the maintenance roles have nothing to run until Phases 3 and 5 deliver them.

| Operation | Trigger | Deterministic step | Agent | Your gate |
|---|---|---|---|---|
| Add or update a pack | New download | `assetarium-cli pack update <pack> --from <path> --report` | `pack-intake` summarizes the diff and the project impact | Accept the report before it is applied |
| Classify new payloads | After an update | `assetarium-cli classify` (Haiku through the Batch API) | None for the bulk run | Budget cap per run |
| Low-confidence queue | After classify | `assetarium-cli classify --queue` | `asset-classifier` | None; results are tagged as model output |
| Audit | After classify | `assetarium-cli audit --sample 200` | `taxonomy-curator` checks the sample and reports accuracy | Accept or reject the run |
| Rule promotion | Audit finds a repeated pattern | Edit `rules/<publisher>` and re-run rules | `taxonomy-curator` | Review the rule diff |
| Catalog health | Monthly, or before a release | `assetarium-cli doctor --catalog` | `pack-intake` | Read the summary |
| Project drift | In each game repo's CI | `assetarium-cli sync --check` | None | Fails the build |

Classification economics: an interactive agent pays for its growing context on every turn, so use `asset-classifier` for tens or hundreds of exceptions and the batch job for everything else. The batch job caches by content hash, so a pack update classifies only new payloads; for KayKit v6.1 that was about 420 files out of 28,000.

## 5. Why not agent teams

| Fact from the documentation | Effect here |
|---|---|
| Experimental; in-process teammates do not survive `/resume` | Multi-day build phases lose their team on resume |
| Split panes are not supported in Windows Terminal or the VS Code terminal | In-process display only on your machine |
| Enabling teams makes any named subagent launch as a teammate | Ordinary delegation changes behind your back |
| Each teammate is a full session | Cost grows with team size |
| A teammate's role file loses its `skills`, and in-process its `mcpServers` | Role scoping you configured is partly ignored |

The one place a team earns its cost is a design debate: Phase 0, three read-only teammates (architect, a skeptic, an "agent consuming the MCP server" advocate) arguing over the identity model. That is optional, and one session.

## 6. First run

0. Status 2026-11-17: static checks and an emulated run passed (see `docs/status.md`); discovery in a real `claude` session on Windows is still to do.
1. Open the project and start `claude --model opus`. The `.claude/agents/` folder is new, so start a fresh session after the files exist.
2. Discovery gate: type `@agent-` and check that all ten roles appear; run `claude --debug` once and search the log for skipped files or `does not recognize or apply`; run `/doctor` for duplicate names.
3. One harmless task per role you are about to use, for example `@agent-asset-architect read docs/plan.md and list the five decisions in section 10, then stop`. Confirm the role and model in the transcript.
4. Pre-approve routine commands so workers do not stall on prompts. In `.claude/settings.json`:

   ```json
   {
     "permissions": {
       "allow": ["Bash(cargo *)", "Bash(just *)", "Bash(npm *)", "Bash(git status)", "Bash(git diff *)", "Bash(git rev-parse *)"]
     }
   }
   ```

   I did not write this file for you; permissions are yours to set.
5. When `assetarium-cli mcp` exists, register it for the project and give it only to the roles that need it with `mcpServers` in their frontmatter.

If you use the PowerShell tool instead of Bash on Windows, add it to each engineer's `tools` line; a role only has the tools its allowlist names.

## 7. How I would proceed

| Step | Who | Output |
|---|---|---|
| 1. Answer the five decisions in `plan.md` section 10 | You | Done 2026-11-17; recorded in `docs/plan.md` |
| 2. Smoke-test the roles (section 6) | You | Notes in `docs/status.md` |
| 3. Phase 0 spikes, serial, no worktrees | Lead, architect, core-engineer | Five numbers and five decisions |
| 4. Contracts: core types, manifest and ledger schema, SQLite schema, CLI and MCP tool schemas | Lead, architect | `docs/implementation-plan.md`, committed |
| 5. Scaffold the workspace, `justfile`, CI, pinned toolchain, from Iconarium | Lead | `just ci` green on an empty workspace |
| 6. Phases 1 to 3 in parallel worktrees | core-engineer, surface-engineer, qa-verifier | MCP server usable from a Godot project |
| 7. Fresh-eyes review, fixes, then Phase 4 onward | reviewer, then the wider team | |

Run the first real work package twice, once with a single Opus session and once with the team, on the same acceptance tests. Keep the team only if it wins on defects and your time, which is the comparison your own toolbox asks for.

Prompts to start with:

> Use the asset-architect subagent to read docs/plan.md and the Iconarium repository at C:\Projects\20261006-svg, then propose the Phase 0 spike S1 as one work package using templates from C:\Projects\agentic-toolbox. No edits.

> Implement work package [path]. You coordinate and integrate. Give core-engineer and surface-engineer their owned paths, the committed contract revision and the evidence each must return. When both branches are merged and `just ci` passes, commit, pass the SHA to qa-verifier, and report what passed, failed and was not run. Do not push.

## 8. What I corrected in `C:\Projects\agentic-toolbox`

Changes are in the working tree, uncommitted, so `git diff` shows all of them. They are checked against the documentation and the offline validator, not against a running `claude`.

| File | Change |
|---|---|
| `platforms/claude/README.md` | Rewritten: frontmatter field table, loader behaviours that skip or weaken a role silently, model routing, discovery gate, invocation forms, what is enforced, team facts for Windows, MCP scoping per role |
| 12 role files | `model` set by role type instead of `inherit` everywhere; `effort: high` on architect and security; descriptions say when to use the role; the "prose is not a permission boundary" note moved to the README; QA roles told to verify the commit first |
| `godot/PROMPTS.md`, `embedded/PROMPTS.md` | Explicit `@agent-` invocation; freeze the candidate by commit and pass the SHA |
| `godot/CLAUDE.md`, `embedded/CLAUDE.md` | Role list now says where roles are defined and how to invoke them |
| `platforms/claude/VALIDATION.md`, `docs/validation.md` | Dated documentation-review section with each earlier statement and its correction |
| `tools/validate_examples.py` | New checks for Claude roles: `---` as the first bytes, valid `name`, known field names, model value, unquoted colon in `description`. Passes on the pack; I ran it under Python 3.10 with a `tomli` shim, so run it once on your 3.11+ |

Not changed: the Codex, OpenCode and Devin packs, the operating guide and the templates.
