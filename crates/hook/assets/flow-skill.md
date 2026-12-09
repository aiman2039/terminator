---
name: terminator-flow
description: Work as one step of a Terminator flow. Use when this terminal is a step of a flow (`terminator-hook flow context` answers), to read the context of the step, report the result, or ask the user a question.
---

# Terminator flow step

A Terminator flow runs steps in an order. You are one step, in your own terminal. Other steps wait for your result.

## Commands

Run these in your terminal. The same commands are MCP tools of `terminator-hook mcp`: `flow_context`, `flow_report`, `flow_ask`, `flow_status`.

| Command | Use |
|---|---|
| `terminator-hook flow context` | Your run, your step, `rules`, `round`/`max_rounds`/`attempt`, `loop_note`, `inputs`, and the steps you need (with session IDs, notes, and gate choices). |
| `terminator-hook ctl read SESSION` | The terminal text of a needed step. |
| `terminator-hook flow inbox` | Read messages sent to this step's mailbox (`flow send`). |
| `terminator-hook flow report done --note "result" --output PATH` | End your step as done with optional output paths for later steps. |
| `terminator-hook flow report failed --note "why"` | End your step as failed. The steps after you do not start. |
| `terminator-hook flow ask "question"` | Ask the user. The command waits and prints the answer. |
| `terminator-hook flow propose ID COMMAND` | Propose a new step to run inside this flow (`--prompt`, `--worktree`, `--needs`). |
| `terminator-hook flow status RUN` | The state of all steps of the run. |

## Procedure

1. Run `flow context` first. If it gives an error, this terminal is not a flow step: stop using this skill.
2. Read the output of the steps you need, if your task depends on them.
3. Do your task.
4. If a decision is the user's, use `flow ask`. Do not guess.
5. Report the result one time, with `flow report done --note "..."` or `flow report failed --note "..."`. In the note of a done step, write what the next steps must know (for example the file that has the plan). Keep it short and on one line.

## Notes for the person who writes the flow file

- A step's `prompt` is the last argument of its command: `command = "claude"` with `prompt = "Write the plan."` runs `claude "Write the plan."`. The command must take the prompt as its last argument (Claude Code and Codex do).
- Claude Code with a `prompt` runs as a background process with no terminal: `command = "claude"` runs as `claude -p --output-format json "…"`, does the prompt and ends. Its answer is in `RUN/jobs/STEP.md`, and its session ID, tokens and cost are in the run state (`flow status`, field `job`). It cannot ask for a permission there, so give the permissions that the step needs in the command (for example `claude --permission-mode acceptEdits`) or in the Claude Code settings. A step without a `prompt` stays interactive.
- A step ends as done when the agent ends its turn (hook), or when the step runs `flow report done`.
- Run inputs: declare `[inputs.NAME]` with an optional `description` and `default` (no default: required). Use `{{inputs.NAME}}` in a command, prompt, gate or `rules`. Run with `terminator-hook flow run PROJECT FLOW --set NAME=VALUE`; Terminator asks for the values in its Run form. In a command, Terminator quotes each value as one shell word, so do not put quotes around the placeholder for safety (quotes are allowed). A placeholder in `$'…'`, `${…}` or backticks is an error. `flow context` shows the run's values.
- Gate options: a gate can set `options = ["ship", "rework"]` (2 to 8 names of a-z, 0-9, `-` or `_`). The user approves it with one option: one button per option in Terminator, or `terminator-hook flow approve RUN STEP --option ship`. Reject stays. A gate without options takes a plain Approve.
- Branches: a step after such a gate can set `when = "GATE.OPTION"`. GATE must be in its `needs`. The step runs only when the user chose that option; else it is "skipped". A step whose needed steps were all skipped is skipped too. A step that needs some done and some skipped steps runs. A skipped step counts as ended: a run whose steps are all done or skipped is done.
- Loops: a step can set `loop_to = "STEP"` with `max_rounds = N` (2 to 10), for example on the rework branch of a review gate. STEP must be a step that this step needs, directly or through other steps. The loop's steps are STEP, this step and each step between them. When this step is done before round N, each loop step starts again as the next round, in a new terminal (old terminals stay; nothing is closed or used again). Steps after the loop's steps that are not running also wait again. The first loop step gets the loop step's note of the round before with its prompt. After round N the step stays done and the run goes on. Two loops cannot share a step. Terminator shows "round 2 of 3" on the loop's steps.
- After a step fails, the runner waits. `terminator-hook flow retry RUN STEP` (or Retry in Terminator) starts it again as the next attempt in a new terminal; `flow cancel` ends the run. `flow run --end-on-failure` ends the run at the first failure.
- Parallel limit: a run starts at most 4 agent terminals at one time; the other ready steps wait for a free slot. `flow run --max-parallel N` (1 to 16) sets the limit, and `terminator-hook flow limit RUN N` (or plus and minus on the Agent track page) changes it for a live run. Running agents continue. A gate uses no slot. A race larger than the limit starts when no other agent runs.
- Step time limit: `flow run --step-timeout MINUTES` fails a step whose agent works longer than that. Its terminal stays open; Retry applies.
- In a race step, each racer's `flow ask` is its own question. The user sees one question at a time ("Racer 2: …"), and the answer goes to that racer only.

## Rules

- Report `done` only when the task is complete and checked.
- Do not start, approve, reject or cancel a flow. Those commands are for the user.
- Do not send text to the terminals of other steps.
