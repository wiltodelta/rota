---
name: rota
description: "Schedules and manages recurring agent work on a Mac through the Rota app: creates routines for Claude Code, Codex, Grok Build, Antigravity, Pi or a shell command, shows what runs next, reads results, continues sessions and answers their questions. Use when the user wants something to run every day, every weekday, on a cron schedule or once at a later time on this Mac, asks what is scheduled, why a routine failed or what it said, or names Rota. Not for scheduled tasks that must run in the cloud while the Mac is off, or for repeating a prompt inside the current session."
license: Apache-2.0
compatibility: macOS 15 or later on Apple silicon with the Rota app installed. Agent routines also need that agent's CLI, signed in.
metadata:
  author: wiltodelta
  homepage: https://wiltodelta.com/projects/rota/
  repository: https://github.com/wiltodelta/rota
---

# Rota

Rota runs routines on the user's Mac: a prompt for an agent, or a shell command, in a
project folder on a schedule. Every run is a session you can read and continue.

## Reach Rota

1. If Rota's MCP tools are available (`list_routines`, `create_routine`), use them. Their
   schemas are authoritative.
2. Otherwise use the CLI. Take the first that exists: `"$ROTA_CLI"` (set inside a Rota
   routine), `rota` on `PATH`, `/Applications/Rota.app/Contents/Helpers/rota`.
3. If none exists, Rota is not installed. Offer
   `brew install --cask wiltodelta/tap/rota` and run it only after the user agrees.

Run `rota help` before the first change: it lists the options of the installed version.
Commands other than `help` and `tools` start Rota when it is closed. Add `--json` to read
a result as data.

## Create a routine

A routine runs **unattended with tool approvals bypassed**, and it is on as soon as it is
added. Before you add one:

1. Settle the project folder, what to run, when, and which harness. Take them from the
   request and ask only for what is missing. The default harness is Claude Code.
2. Run `rota list` and look for a routine that already does this. Update it instead of
   adding a second one.
3. Choose `shell` when a plain command is enough: it uses no AI tokens, and the user can
   ask an agent about a finished run in the Rota app.
4. Write a prompt that stands alone. The run does not see this conversation: name the
   files, the expected result and what must not be touched.
5. If the task can delete, send, publish or pay, tell the user it will do so without
   asking, and add it only after they confirm.

```bash
# An agent, every weekday at 9:00 local time
rota add morning-review --folder /path/to/project --schedule "0 9 * * 1-5" \
  --harness claude --prompt "Review yesterday's commits on main. Report bugs with file and line. Change nothing."

# A project skill
rota add weekly-report --folder /path/to/project --schedule "0 16 * * 5" --harness codex --skill weekly-report

# A shell command that notifies only when it fails
rota add whitespace --folder /path/to/project --schedule "0 8 * * *" --harness shell \
  --prompt "git diff --check HEAD" --quiet

# Once
rota add release-check --folder /path/to/project --at 2027-01-15T09:00:00-08:00 --harness grok --prompt "..."
```

- An id is lowercase letters, digits, `-` and `_`. The folder is an absolute path that exists.
- `--schedule` is five-field cron in the Mac's local time. `--at` needs a date, time and zone.
- Leave out `--model` and `--effort` unless the user named them.
- `--off` adds the routine paused, for the user to review first.

Afterwards run `rota calendar <id>` (`--days N` past a week, `--paused` after `--off`) and
tell the user the id, the schedule in words and the next run. Rota must be open for a
routine to run. A slot missed while the Mac slept or Rota was closed runs once, late, if it
is under seven days old.

## Read and continue runs

```bash
rota calendar --days 7
rota sessions <id> --limit 5
rota log <id>                       # the latest session
rota send <id> "Which of these is a regression?"
```

To explain a failure, read `rota log <id>` first and quote what it says. Fix the prompt or
command with `rota update <id>`, then offer `rota run <id>` to check it. `send`
continues an agent session in its own harness. A shell session takes no messages: read its
log instead.

## Limits on what you may do

- `remove` and `delete-session` destroy history. Ask first, every time.
- `answer` submits the user's decision. Read `rota questions <id>`, show the choices and
  send only what the user chose. Never answer for them.
- Do not turn a routine off, stop a run or change its harness to work around an error
  without saying so.

## Inside a routine

`"$ROTA_CLI" notify "Report is ready"` shows a Mac notification that opens the session.
Add `--needs-reply` only when the user has to act: it marks the session until they do.
