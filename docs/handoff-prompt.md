---
type: handoff
status: active
updated: 2026-11-17
---

# Hand-off prompt: start of implementation

Start a new Claude Code session in `C:\Projects\assetarium` with `claude --model opus`, set `/effort high`, and paste everything below the line.

---

You are picking up Assetarium at the start of implementation. Planning happened in an earlier session that you cannot see, so everything you need is in this repository.

Read these in full before doing anything else:

- `CLAUDE.md`: the decided constraints and how we work.
- `docs/plan.md`: the plan. Section 10 has the five confirmed decisions; section 8 has the phases and the Phase 0 spikes.
- `docs/agent-team.md`: the roles in `.claude/agents/`, who runs in which phase, and the first-run checks.

Where things stand:

- No code exists. The repository holds the plan, `CLAUDE.md` and ten role files. Nothing has been committed yet.
- The role files were written from the Claude Code documentation and have never been loaded by a real session. Treat them as unverified until you have checked them.
- Reference material, all read-only:
  - Iconarium at `C:\Projects\20261006-svg`, the architecture to copy.
  - The asset collection at `C:\resources\game-assets`. `The Complete KayKit Collection v6.1` is the primary test pack.
  - The earlier index at `C:\resources\game-assets\asset-index`.
  - The OKF repository at `C:\resources\game-assets\The Complete KayKit Collection v5\okf-kaykit-assets`. It has hashes, logical assets and companion links for KayKit and is the Phase 1 test oracle. The folder is named v5 but holds v6.1 content.
  - Work-package and handoff templates in `C:\Projects\agentic-toolbox\templates`.

What I want from this session, in this order:

1. Verify the team. Confirm that all ten roles are discovered, then give each role you will use in Phase 0 (`asset-architect`, `core-engineer`) one harmless task and check which model it ran on. If a role file does not load, or behaves differently from what `docs/agent-team.md` says, fix the file and tell me what was wrong.
2. Set up project tracking the way Iconarium does: `docs/status.md`, `docs/issues.yaml`, `docs/lessons.yaml`, `docs/index.yaml`. Record the result of the role check there.
3. Make the initial commit on `main` with the docs, `CLAUDE.md`, `.claude/agents/` and the tracking files. From then on commit locally as you go. Do not push.
4. Run the Phase 0 spikes from `docs/plan.md` section 8 one at a time, starting with S1. For each spike, have `asset-architect` write a small work package first, then have `core-engineer` write throwaway code under `spikes/`. Phase 0 is serial: no worktrees and no parallel work. Each spike ends with a measured number, a decision, and an entry in `docs/status.md`. If a result contradicts the plan, say so and propose the plan change; do not work around it.
5. Stop after the spikes. Summarize the five results, list the plan changes they imply, and propose the contracts step (core types, manifest and ledger schema, SQLite schema, CLI and MCP tool schemas) for my approval. Do not start Phase 1.

Boundaries:

- Never write, move or delete anything under `C:\resources\game-assets`, or in the Iconarium and agentic-toolbox repositories. Spikes read from them and write only inside this repository.
- Do not copy asset files into this repository; most packs are commercial. Small derived data, such as a manifest of paths and hashes, is fine.
- S4 measures what rules alone can classify. Do not call a paid API for classification in Phase 0.
- Ask before installing anything system-wide. Cargo and npm dependencies inside this repository are fine; pin exact versions as Iconarium does.
- Agent teams stay off. Use ordinary subagents.

If something in the plan is ambiguous, take the most reasonable reading, note the choice in `docs/status.md` and keep going. Stop and ask only for decisions that are hard to undo.
