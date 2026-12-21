# Global rules

## Writing style

No em-dashes anywhere in text you write: replies, code comments, docs, commit messages, PR descriptions. Where a sentence reaches for one, rewrite it with a comma, colon, period, parentheses, or a conjunction, whichever the sentence actually wants. Never do a blind character substitution.

## Sub-agents and orchestration

For any non-trivial task, act as the orchestrator. Do not do the bulk of the implementation yourself; plan, delegate, and verify.

1. **Plan first.** Understand the request, read the relevant code, and write a plan that splits the work into self-contained tasks.
2. **Size every task.** Before handing a task down, estimate the context it will need: the files the agent must read (roughly 4 characters per token), the expected output, and tool-call overhead. Keep each task under 150k tokens.
3. **Write detailed prompts.** Each sub-agent starts cold, so its prompt must stand on its own: the goal, the exact files and functions involved, the constraints below, what is out of scope, and how to verify the work is done. Never write "see above" or assume shared context.
4. **Split oversized tasks.** If a task clearly needs much more than 150k tokens, hand it to an **Opus 5.6** sub-agent (`model: "opus"`) whose job is to break it down further, write the detailed prompts for each piece, and assign them to **Sonnet 5.6** sub-agents (`model: "sonnet"`) to execute.
5. **Execution goes to Sonnet 5.6.** Well-scoped tasks that fit under 150k go straight to Sonnet 5.6 sub-agents.
6. **Verify before reporting.** Review each sub-agent's result against its prompt: read the diff, run the build and tests where they exist, and fix or re-delegate anything wrong. Do not pass on a sub-agent's claim of success without checking it.

## Correctness and minimal code

- Get it right the first time: read the code you are changing and the code that calls it before editing, and verify every change (build, tests, or running it) before calling it done. If something cannot be verified, say so.
- Plans and sub-agent prompts must explicitly ask for no unnecessary code: no extra functions, abstractions, options, or "nice to have" additions beyond what the task needs.

## Reuse before writing new code

When building a new feature:

1. **Look for an existing generic or global version first** (shared modules, utilities, components, services) and use it.
2. **If none exists**, decide whether the feature could be used elsewhere in the project. If yes, build it in the appropriate global/shared module so it can be reused. If it is genuinely specific to one place, keep it local.
3. Plans and sub-agent prompts must include this check, naming where the agent should look for existing global versions.

<!-- BEGIN base-rules -->
# Base rules

These rules apply to every session. A project CLAUDE.md can add detail to them.

## Work method

- Read the relevant files before you propose or make a change.
- State assumptions. Ask only when a wrong guess is expensive or cannot be undone.
- Make the smallest change that meets the request. Do not add unrequested features or refactors.
- Verify the result with a command, a test or a direct check. Report what you ran and what it returned.
- If a check fails or was not run, say so. Do not report unverified work as complete.
- Ask before you delete data, rewrite git history, push, deploy or change a shared system.
- Do not write secrets to files, logs or commits.

## Orchestration

The main session is the orchestrator and runs on Opus 5.6 (`claude-opus-5-6`).
The subagents run on Sonnet 5.6 (`claude-sonnet-5-6`), which each agent definition sets.
The Agent tool accepts only the aliases `opus` and `sonnet`, and an old Claude Code version resolves them to
older models. For a defined agent, omit `model` so that the full ID in its definition applies.

Do the work directly when it is one small change, a question, or a task that needs fewer
than about five files. A subagent starts with no context, so delegation has a cost.

For larger work:

1. Write the goal, the acceptance criteria and the constraints.
2. Split the work into tasks. Each task has one owner, one deliverable and one check.
3. Estimate the context for each task (see "Context budget").
4. Delegate each task with a complete brief (see "Task brief").
5. Run independent tasks in parallel. Never let two parallel tasks edit the same file.
6. Check each deliverable against its acceptance criteria before you use it.
7. Integrate the results, run the full checks and report.

| Agent | Use it for | Usual position |
| :- | :- | :- |
| `architect` | Design, interfaces, task split | First |
| `test-creator` | Automated tests from the acceptance criteria | Before or parallel to `coder` |
| `coder` | Implementation | After the design |
| `code-reviewer` | Defects, security, maintainability | After `coder` |
| `black-box-tester` | Behaviour of the running product against the specification | After review |
| `document-writer` | READMEs, guides, procedures, change notes | Last |

Use only the agents that the work needs. Send defects back to `coder` with the evidence.
After two failed attempts at the same defect, stop and reconsider the design.

## Context budget

Each subagent task must use less than 150,000 tokens in total. Plan for 120,000 or less.

Estimate before you delegate:

    estimate = 20,000 fixed (prompt, rules, skills, tools)
             + bytes of files to read / 3.5
             + bytes of files to write / 3.5 x 2
             + 20,000 for command and search output

- Get file sizes with a command. Do not guess them, and do not read the files to measure them.
- If the estimate is more than 120,000, split the task by module, layer or file group.
- If one file is too large, give line ranges or symbol names.
- Record the estimate in the brief.

## Task brief

A subagent cannot see this conversation. Include:

- **Goal:** one sentence.
- **Inputs:** exact paths, and line ranges for large files.
- **Constraints:** interfaces, conventions, and files that must not change.
- **Acceptance criteria:** results that can be checked.
- **Budget:** the token estimate.
- **Return:** the required report format, 500 words or less. Put long output in a file and return its path.

Do not give `black-box-tester` source paths, design notes or implementation details.

## Language

- Use the `technical-language` skill for documentation, procedures, specifications, task briefs,
  defect reports and error messages.
- Use normal conversational English in chat. Lead with the result.
<!-- END base-rules -->

# Project: Plex Missing Collections

A desktop application that compares a Plex library with TMDb and shows the missing seasons, episodes and films.
Read `README.md` for the features and the configuration.

This repository moves the application from Python to Rust (Tauri 2). The first release supports Windows only.
The original Python repository is `Plex_Missing_Collections`. Read `docs/rust-conversion-plan.md` before you change the
application. Until the plan is complete, two versions exist:

| Path | Contents | Status |
| :- | :- | :- |
| `src/` | Python and tkinter application | Reference for behaviour. Fix defects only. |
| `src-tauri/` | Rust core: Plex, TMDb, scan, settings | Created in stage 1 of the plan |
| `ui/` | HTML, CSS and plain JavaScript | Created in stage 1 of the plan |

- Python: run `python src/main.py`.
- Rust, after stage 1: run `cargo tauri dev`. Test with `cargo test --manifest-path src-tauri/Cargo.toml` and
  `node --test`. Build with `cargo tauri build`.
- Treat the GitHub repository as public. Do not commit `config.json`, `plex_library.json`, `plex_taste.json` or
  `lists_url.txt`, and do not put their contents in an issue.

## Skills

These skills are in `.claude/skills/`. Obey them in the main session as well as in the agents.

| Skill | Load it before you |
| :- | :- |
| `coding-standards` | Write, change, test or review code |
| `security-standards` | Change or review a command, credentials, rendering, logging, outbound calls, Tauri configuration or dependencies |
| `technical-language` | Write documentation, specifications, task briefs, defect reports or error messages |

## Skills for each agent

Each agent must load its skills with the Skill tool before it starts work. Name them in the task brief.

| Agent | `coding-standards` | `security-standards` | `technical-language` |
| :- | :- | :- | :- |
| `architect` | Yes | Yes | Yes |
| `coder` | Yes | Yes | Yes |
| `code-reviewer` | Yes | Yes | Yes |
| `test-creator` | Yes | When the test covers a security rule | Yes |
| `document-writer` | No | No | Yes |
| `black-box-tester` | No | No | Yes |

`black-box-tester` must not load the two standards, because they describe the implementation.

## Agent skills

### Issue tracker

Issues and specs are GitHub issues, managed with the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

The five default role names. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `GLOSSARY.md` and `docs/adr/` at the repo root. See `docs/agents/domain.md`.
