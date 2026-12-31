# Rota

**Run Claude Code, Codex, Grok Build, Antigravity, Pi and shell commands on a schedule, on your Mac**

Rota is a free, open-source Mac app for scheduled tasks and automations across
all your coding agents. Each run opens as a conversation, so you can read the
result, ask about it, or have an agent fix what it found.

```bash
brew install --cask wiltodelta/tap/rota
```

[Download Rota](https://github.com/wiltodelta/rota/releases/latest) ·
[Get started](#get-started) · [User guide](docs/user-guide.md) ·
[Website](https://wiltodelta.com/projects/rota/) ·
by [Victor Kuznetsov](https://wiltodelta.com/)

[![Build Rota App](https://github.com/wiltodelta/rota/actions/workflows/build.yml/badge.svg)](https://github.com/wiltodelta/rota/actions/workflows/build.yml)
[![Glama MCP server](https://glama.ai/mcp/servers/wiltodelta/rota/badges/score.svg)](https://glama.ai/mcp/servers/wiltodelta/rota)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/questions-dark.png">
  <img src="docs/screenshots/questions-light.png" alt="Claude Code has finished the daily code review. Codex is waiting for a choice between a short summary and a detailed weekly report with links." width="884">
</picture>

*Claude Code finished the review. Pick a format and click Send Answer to
let Codex finish the weekly report. Both sessions use sample data.*

## What you get

- **Five agents, one schedule.** Claude Code, Codex, Grok Build, Antigravity and
  Pi run side by side under your existing accounts. Pick the agent, model and
  effort for each routine, and see the whole week in one calendar.
- **Shell first, agent when you need one.** [Schedule a plain
  command](docs/user-guide.md#start-with-a-shell-command) that uses no tokens
  unless it calls AI itself. When it fails, ask your favorite model about that
  run and let it fix the problem in the same project.
- **Hit a limit, switch agents.** Restart a session in another agent with the
  conversation as context. The routine's schedule stays as it was.
- **Step in at any moment.** Write to an agent while it works, answer its
  question hours later, or open the session in Terminal and come back.
- **Your agents can manage it.** Tell one "run this every weekday at 9" and it
  adds the routine through [MCP, the `rota` command or the Rota
  skill](#let-agents-manage-routines).
- **Built for a Mac that sleeps.** A recently missed run starts once when Rota
  is back. Agent work cut off by sleep or a lost connection can pick up in the
  same session.
- **Quiet until something breaks.** A routine can notify you only about
  failures, and one that keeps failing pauses itself.
- **Native and local.** The scheduler is written in Rust and the interface in
  SwiftUI, with no browser engine inside. Schedules and logs stay on your Mac,
  with no remote analytics.

Already have scheduled tasks in Claude Desktop or the Codex app?
[Import them](#bring-the-routines-you-already-have).

## Choose the harness for the job

Choose a project folder and a schedule. Give an agent a prompt or a project
skill, or choose Shell to run a command. For example, schedule
`git diff --check HEAD` to flag whitespace errors in your local changes.
You can read the result in Rota without installing an agent.

Pick the agent, model, and supported reasoning effort for each routine.
Change them without rebuilding the schedule. Rota reads model choices from
the installed CLIs, so the options come from the harness you actually use.

Rota runs those harnesses through their own interfaces, with the project
context and configured tools available in that execution mode. Browser
automation, computer use, and MCP support depend on the harness and your
setup. For example, Claude Code's built-in computer use needs an interactive
session, which Rota supports in trusted project folders. Its print-mode
fallback cannot load that tool.

The [user guide](docs/user-guide.md#features) explains the execution modes
and differences between agents.
The [compatibility procedure](docs/harness-compatibility.md) explains adapter
checks, recovery guarantees, and updates when a CLI changes.

## Every run is a conversation

Sessions from all your routines appear in one inbox. Open a result to read
the agent's response, inspect its tool activity, or ask a follow-up. Attach
files and keep working in the same conversation, while the agent runs or
after it finishes. Older conversations can continue alongside newer sessions
of the same routine.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/sessions-dark.png">
  <img src="docs/screenshots/sessions-light.png" alt="A Claude Code review found that long exports repeat the header row and suggests a fix. The Continue this session field is below the result." width="1064" loading="lazy">
</picture>

*Ask "Which export cases should I test before merging?" in the same session.*

If a session hits a usage limit, **Restart With…** lets you continue in another
harness with the conversation as context. The same action is available for any
finished agent session, on the same harness or another, without changing the
routine's scheduled harness.

If the Shell check flags a line, open that run and ask an agent
"Would trimming this line change the way the Markdown renders?"
Rota starts a separate conversation in the project folder and attaches
the command, result and last part of the output as `run-context.md`.
The next scheduled check still runs in Shell.

When an agent needs a decision, supported questions appear with their
choices or input fields. The session stays marked as needing your reply
until you answer it or explicitly cancel the request.

Claude Code, Codex, Grok Build, Antigravity, and Pi sessions can also continue in Terminal.
Rota follows the new activity while it stays open. Question forms,
mid-run messages, and terminal continuation differ by agent; see
[agent questions](docs/agent-questions.md) and the [user guide](docs/user-guide.md).

## Bring the routines you already have

Import copies existing schedules from **Claude Desktop and the Codex app**.
It is the quickest way to move them into Rota without recreating everything
by hand. Once imported, each routine can run on the harness you choose.

Use **File > Import Routines…**, select the routines, and review the copies.
Rota reads the original stores without changing them. Imports start paused:
turn off each original schedule before enabling its Rota copy.

## Get started

You need **macOS 15 Sequoia or later, on Apple silicon**. You can
[start with Shell](docs/user-guide.md#start-with-a-shell-command) right away.
To schedule an agent or discuss a run, install and sign in to the CLI you
want to use (`claude`, `codex`, `grok`, `agy` or `pi`).

```bash
brew install --cask wiltodelta/tap/rota
```

Or download `Rota-vX.Y.Z-macOS.zip` from the
[latest release](https://github.com/wiltodelta/rota/releases/latest), unzip it,
and move **Rota.app** to `/Applications`. Releases are signed with a Developer ID
and notarized by Apple.

To check an agent, open **Settings > Agents**. Rota finds CLIs on your login
shell's PATH and in common install locations; you can also choose an executable.

To create a routine:

1. Choose **File > New Routine…** or press **Command-N**.
2. Choose the project folder and harness. Write a prompt or select a project
   skill. For a Shell routine, enter the command.
3. Choose a date and time for a one-time run, or pick a repetition. Repeating
   routines can end after a chosen number of scheduled runs. Custom repetition
   accepts five-field cron. For an agent, choose a model and supported effort.
   You can set a time limit for either kind of routine.
4. Save. The routine runs on its schedule; **Run Now** starts it immediately.

Rota lives in the menu bar and runs routines while the app is open. The
calendar button in the toolbar shows what runs next across your routines, day
by day, and any slot that was skipped. Turn on **Launch at login**
in Settings to have Rota available after a restart, and pause any routine with
its switch. The panel uses Liquid Glass on macOS 26 and later.

## Handle the gaps between runs

A local scheduler has to deal with a sleeping Mac, a lost connection, and
work that takes longer than expected.

- A recently missed schedule runs once when Rota returns. Older slots are
  recorded as skipped.
- A routine with a running session skips its next scheduled slot.
- Agent work cut off by sleep or a network error can resume in the same
  session. After a shutdown or a crash, Rota reconnects to work that is still
  running; a run whose agent stopped is marked Interrupted, and a message
  continues it. Shell commands are never automatically retried.
- Failures and questions can notify you. Normal completion notifications
  are optional, a routine can be set to notify only on failure, and repeated
  scheduled failures pause the routine.

Unread results and unanswered questions stay visible in Rota. See the
[user guide](docs/user-guide.md#features) for catch-up windows, recovery
limits, retention, and notification behavior.

## Let agents manage routines

Enable an agent in **Settings > Agents > Routines from agents** to let it create,
change, run, or pause routines through Rota's MCP server. The same controls
are available through the `rota` CLI, including reading sessions and
answering questions. Enable the command in Settings, then start with:

```bash
rota list
rota calendar
rota help
rota tools
```

The Rota skill teaches an agent to write a routine that runs well unattended,
read its results, and ask before it deletes anything:

```bash
npx skills add wiltodelta/rota --skill rota
```

In Claude Code you can add it as a plugin instead:

```text
/plugin marketplace add wiltodelta/rota
/plugin install rota@rota
```

## Your Mac, your agent accounts

Rota stores routines, session logs, attachment copies, and bounded performance
diagnostics locally. It has no remote analytics or hosted scheduling service.
Agents use their own services under your existing accounts and configuration.

**Routines run with unattended tool permissions.** They can change files
and use the tools available to their agent. Use projects and skills you
trust. Supported questions and explicit plan confirmations that reach Rota
wait for your answer. The [execution policy](docs/user-guide.md#usage)
describes each harness's configuration.

Settings controls the terminal app, interface scale, chat typography, and
notifications. [Sparkle](https://sparkle-project.org) checks for updates
daily; installation happens when you choose. **Check for Updates…** checks
immediately.

## Why I built Rota

I started with Claude Code, then added Codex. I also used Grok Build for some
tasks, and now use Antigravity. Managing routines across different tools
became a chore. I wanted one place to schedule them and see what they did,
whichever harness ran the work.

The choice of agent matters. A routine that works well on Claude Code today
might work better on Codex with a different model tomorrow. I wanted to make
that choice per routine and keep its schedule and results together.

The scheduler in super.engineering didn't fit this workflow, so I built
Rota as a companion Mac app for recurring work. Keeping
access to native harness capabilities was a requirement from the start,
including browser automation and computer use. Those differences are part
of why I use several harnesses in the first place.

## Troubleshooting

- **Slow interface or high resource use?** Review the [local diagnostic journal](docs/performance.md).
  The external collector also works with older installed builds, without restarting them.
- **Icon hidden by the notch or a menu bar manager?** Open Rota again from
  Finder or Spotlight to show its window.
- **Agent unavailable?** Check Settings > Agents, then confirm its CLI works
  and is signed in from Terminal.
- **Routine did not run?** Check that Rota is open and the routine is enabled.
  Its history shows skipped slots and errors.
- **Notifications disappear too quickly?** Choose the Persistent alert style
  for Rota in System Settings > Notifications. Informational notices still
  expire as described in the [user guide](docs/user-guide.md#features).

## Build from source

Requires Xcode 26 or later and the Rust stable toolchain (`rustup`, target `aarch64-apple-darwin`).

```bash
git clone https://github.com/wiltodelta/rota.git
cd rota
./create-app.sh
open Rota.app
```

This builds a separate development app that leaves an installed release and its
data alone. [Contributing](CONTRIBUTING.md) covers tests, UI checks and the
design documents.

## Uninstall

In **Settings > Agents > Routines from agents**, choose **Remove** for each agent,
so none keeps an MCP server that points at the deleted app. Then quit Rota and move
**Rota.app** to the Trash. To also remove the `rota` command, settings, routine
history, and attachment copies:

```bash
rm -f ~/.local/bin/rota
defaults delete com.wiltodelta.rota
rm -rf ~/Library/Application\ Support/Rota ~/Library/Logs/Rota ~/Library/Caches/Rota
```

## License

[Apache License 2.0](LICENSE).

Made by [Victor Kuznetsov](https://wiltodelta.com/).
