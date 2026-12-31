# User guide

[Back to Rota](../README.md).

## Start with a Shell command

To check a Git project for whitespace errors each morning, press **Command-N**,
choose the repository folder and select **Shell**. Use a repository with at
least one commit. Enter this command in the routine editor.

```sh
git diff --check HEAD
```

Choose a daily schedule, save the routine and click **Run Now** to try it.
Git checks staged and unstaged changes to tracked files. A clean check
finishes with no output. If you added trailing spaces, Git can report a
failure like this.

```text
README.md:12: trailing whitespace.
+See the installation guide.
```

Open the finished session to read the result. You can stop here. This check
needs no agent CLI and uses no AI tokens. Other Shell commands can use tokens
if they call an AI service themselves.

### Ask about the result

Two spaces at the end of a Markdown line can mark a hard line break.
To investigate, choose an installed agent beside **Send** and enter
the following question in **Ask an agent about this run**.

> Is the line break on line 12 intentional? Check the surrounding paragraph.

Send the question to start a separate agent session in the project folder.
The agent uses your configured account.

Rota attaches `run-context.md` with the routine name and ID, command, outcome,
end of the output and path to the full log. Check the command and log for
sensitive information before sending. If you need more detail, ask a follow-up
in the discussion. Use the link in its header to return to the original run.
The daily check still runs in Shell.

## Features

- **One scheduler for every harness.** Pick Claude Code, Codex, Grok Build, Antigravity, Pi or
  Shell per routine and switch at any time, with the model and reasoning
  effort to run on: Rota lists the models each agent's CLI offers. Run once at a
  chosen date and time, repeat a limited number of times, or keep a recurring
  schedule. Custom repetition accepts standard five-field cron and shows the next run.
- **Sessions are the main view.** The collapsible Routines section stays at the top of the sidebar
  and remembers whether you left it expanded. The search field above it (Edit > Find Routine…,
  Command-F) narrows the routines by name, ignoring case and accents; Return or Down opens the
  first match, and Escape clears the search. Below it, the Sessions section lists every routine's sessions,
  most recently active first, grouped by the day of the latest activity. Continuing an older
  conversation brings it to the top; opening or reading it does not change its position.
  A session reads as a chat laid out like
  super.engineering's: your prompt and messages in bubbles, agent messages
  under the agent's own logo and model, basic tool activity, optional plans,
  and one completion line with the time, result, and duration. New sessions keep messages and
  actions in their recorded order. Older sessions retain their folded
  "Worked for …" sections. While a session works, the field shows the clock
  and turns its button into Stop. Its footer shows the session model and reasoning
  effort as resolved by the CLI, including Antigravity's concrete default variant.
  While resolution is pending it says "Resolving model…"; older sessions with no
  recoverable model say "Model unavailable". Model names match the routine pickers,
  routine details and session history; effort is shown separately. Model choices include their versions, and
  unsupported or unavailable effort is labeled explicitly. Between runs the
  model and the effort in the footer are two pickers (also Session > Model and
  Effort): each changes on its own, from the lists the agent's CLI reports, and
  the next message continues the same session on them, on every agent. A model
  without an effort setting dims the effort picker. Each answer keeps the label of the
  model that wrote it. Attach
  files with the paperclip or by dropping them into the composer. Rota keeps
  copies with the session and sends their local paths for the agent to read;
  originals stay untouched. Quick replies above the field send a ready message in
  one click and leave your draft alone: Rota ships Commit, Commit and Push and
  Continue. They step aside while a question or a request for attention waits.
  Settings > Chat > Quick replies edits, removes and adds them, and
  Restore Default Replies brings back a removed default. Session > Quick Replies
  sends the first nine with Option-Command-1 to Option-Command-9. The chat follows the session unless you
  scroll up. Adjacent tool calls stay collapsed behind a summary, and longer multi-step
  runs of reasoning and tool activity fold into one work disclosure; expand them
  to read the full steps and commands. Code blocks name their language and copy in one click.
  Select any part of a message by dragging across its paragraphs and lists;
  hover a message for a Copy button that copies the whole of it.
- **Keep talking to a session, on every agent, while it works or after.** The
  field under the chat sends your message:
  - Claude Code runs interactively, as in a terminal, inside a detached
    `screen` session: it gets computer use where you turned it on, a message
    is typed in and joins the current turn, and **Open in Terminal** shows the
    live session. A choice Claude asks for in its terminal, such as which apps
    computer use may control, appears in the chat with Claude's own options.
    If those options are not readable yet, Rota keeps checking and updates the
    card when they appear. Technical tool input is collapsed under **Tool details**.
    Afterwards the session continues with `--resume`. A folder
    Claude Code has not been trusted in, or Settings > Agents with the switch
    off, runs `claude -p` with stream-json instead. Computer use acts as Rota,
    so Settings asks macOS to allow Rota Accessibility and Screen Recording.
  - Codex runs on its local app-server daemon: a message joins the current
    turn (`turn/steer`). Afterwards the thread continues (`thread/resume`).
  - Grok Build runs through its shared leader: a message is answered right
    after the current turn. Afterwards the session is loaded and continued.
  - Antigravity runs through `agy` with stream-json. Messages wait for the
    current turn to finish; finished conversations continue by ID in Rota.
    Models are grouped by family, with a separate effort picker containing
    only the tiers its CLI reports for that model. Fixed-effort models disable
    the effort picker. Antigravity's questionnaire is
    answered as a later message.
  - Pi runs as `pi --mode rpc`. A message joins the current turn (Pi's steering
    queue) and is delivered before its next model call. Models are listed as
    `provider/model` from the providers Pi has credentials for, and the effort
    picker offers the thinking levels Pi supports for that model. Dialogs from
    Pi extensions (choices, confirmations, text input) appear as questions.
    Afterwards the session continues with `--session` in the folder it started
    in. Pi ends a turn when Rota quits, so a session cut off that way is
    recorded as interrupted, not continued in the background.
  - Shell commands run in a detached `screen` session; **Open in Terminal**
    attaches with `screen -r`, where you can type into the command or stop it.
    Once the command ends, you can [ask about the result](#ask-about-the-result). Pick Claude
    Code, Codex, Grok Build, Antigravity or Pi beside Send (or from Session > Ask
    Agent About Run), and your message starts that agent's session in the
    routine's folder. The chat shows your message; the command, its result and
    the end of its output go along as an attached `run-context.md`. Rota opens
    the discussion, its header leads back to the Shell run, and the Shell session
    keeps a button for each discussion above its field. Rota asks the agent to
    investigate with read-only checks first, rerun the command only on request
    and get your approval before editing the command with `rota update` or
    editing the script. The model and effort pickers set them independently,
    from the lists its CLI reports, as in a routine; Rota remembers them per agent and
    falls back to the agent's default when it stops offering a choice. With no
    agent installed, the agent picker offers Agent Settings.
  A continued session runs again and appends to the same chat. Older conversations
  can continue while another session of the same routine runs. **Stop** in a
  session stops that session; the routine-level Stop action stops all its sessions.
  Scheduled slots still skip while the routine has an active session; **Run Now** is unavailable.
  Finished Claude Code, Codex, Grok Build, Antigravity and Pi
  sessions also open in their own CLI with **Continue in Terminal**. Rota follows
  that continuation: new messages and tool calls appear in the same chat and
  session preview, with **Working in Terminal** or **Waiting in Terminal** as
  the turn progresses. Type replies and approve actions in Terminal. Closing the
  terminal window returns the session to Rota once the agent waits for input: Rota
  ends the CLI and its composer continues the same session. While a turn is still in
  progress, **Open in Terminal** reconnects, and **Stop** ends the owned session.
  A finished session you continue yourself, in the agent's own terminal or app, catches up
  too: its new messages follow a **Continued outside Rota** note, within seconds in an open
  chat and within about half a minute otherwise.
  Codex continuation also finds compressed and archived native sessions; Codex
  itself restores the writable journal while Rota follows new entries.
  Continuing an archived Codex session restores it from the archive first. Terminal
  continuations have no routine time limit and are not automatically resumed
  after an interruption. After a Rota restart, it reconnects to the surviving terminal session. Sessions
  open in the terminal app picked in Settings (Terminal, iTerm2, Ghostty or
  any other), or in the macOS default terminal, the one that opens executables
  (iTerm2 after "Make iTerm2 Default Term"). iTerm2 asks "OK to run" before
  each script until you tick "Suppress this message permanently" once. The last
  50 finished sessions of each routine are kept. Running sessions, pinned sessions and unanswered questions are protected;
  skipped slots have a separate history limit and never displace sessions.
  Each routine's session list shows the last reply or command output beside
  its date, agent, duration and status. Pending questions take precedence over
  earlier replies, and failures show their recorded reason.
  **Restart With…** continues a finished agent session in a new one, on the same
  harness or any other installed one, with its original request and recent
  transcript as context. Rota opens the new session and keeps the original in
  history. The routine's scheduled harness, model, effort and next run stay
  unchanged. On the same harness the new session keeps the session's model and
  effort; on another it uses that harness's defaults. Stop an active run before
  restarting it.
  When the latest turn reports a usage or rate limit, a banner offers the same
  choice. Shell sessions are discussed from their field instead. A missing or unreadable source log must
  be resolved before restarting.
  Delete a finished session and its local logs with the trash button or
  **Delete Session…** in its context menu. Confirmation is required; the
  routine and the agent's own history stay unchanged.
  If the log files of a print-mode Claude, Antigravity or terminal session
  disappear while it runs, it stays on **Reconnecting** and
  its routine waits. Put the files back to reconnect, or delete the session: Rota
  warns first that its agent may still be working.
- **Schedule.** The calendar button in the toolbar shows the next seven days
  across all routines: a strip with a dot for each routine that runs that day
  (orange for a skipped slot), then each day's slots in order. A schedule that runs more than six times a day collapses into one
  row. Finished runs stay in Sessions; the Schedule adds only what Sessions
  hides, slots that were skipped. Click any entry to open its routine.
- **Agents manage routines.** A Claude Code, Codex, Grok Build, Antigravity or Pi session can
  schedule a routine ("run this every weekday at 9"), change, run, pause or
  delete one, inspect the schedule calendar, and read or message its sessions, through Rota's MCP server.
  Turn it on per agent in Settings > Agents > Routines from agents. A routine an agent
  adds runs on its schedule and Rota notifies you. The same works from a
  terminal with the `rota` command: `rota list`, `rota calendar`, `rota add`, `rota run`,
  `rota log`, `rota help`. Both interfaces also expose session state and pending
  questions, explicit answers, attention dismissal, read marks, finished-session
  deletion and file attachments. `rota tools` lists the commands and MCP schemas
  shipped with the installed app; the shared catalog and coverage tests keep
  the two interfaces aligned as the control API grows. MCP is optional when an
  agent can use the CLI.
  The [Rota skill](../skills/rota/SKILL.md) teaches an agent to use either one:
  `npx skills add wiltodelta/rota --skill rota`.
- **Answer agents in Rota.** Native questions from Claude Code, Codex,
  Grok Build and Pi extensions appear in the session with their options or input fields. The
  session stays marked as needing your reply until you send an answer or
  explicitly decline/cancel the request. Multiple selections, private input,
  plan approvals and standard MCP forms/URL requests use the same flow.
  Free-text answers use fields inside the question card. The message composer
  stays available for separate messages and keeps its own draft and attachments.
  While a blocking question waits, you can write a message but sending waits for
  your answer to the form. It is never sent automatically. Async questions allow
  separate messages while the form remains pending. Show Question returns to a
  card that has scrolled out of view.
  Numbered options highlight your selection; Command and the option's number (Command-1 to
  Command-9) choose it from the keyboard, even while you type in the message field.
  Something else focuses the card's answer field.
  Multiple questions appear one at a time, with Back/Next and preserved drafts.
  Ordinary message drafts and attachments are kept separately. Codex's asynchronous
  questions and Antigravity questionnaires remain available after the turn ends
  and after restarting Rota; answering continues the same session. Codex keeps
  the form available until delivery succeeds. Answered questions stay closed
  when its session is continued or restored. Antigravity's
  headless CLI skips its native questionnaire, so Rota reads its structured
  call from the native archive and sends the explicit answer as a later user turn.
  Device verification and forms Rota cannot
  render explain how to continue in the provider's app and never offer a false approval.
  Supported request types and verification coverage: [agent questions](agent-questions.md).
- **Background work finishes inside the session.** When Claude Code or Grok
  Build ends a turn while a background command or agent it started is still
  running, the session shows "Waiting for N background tasks" and stays
  running; the agent's answer to the finished task follows in the same session
  before it completes. A message sent as a session ends continues it right
  after, and an interactive Claude session that outlived a Rota restart is
  followed again in its chat.
- **Routines can notify you.** A routine (or its skill) runs
  `"$ROTA_CLI" notify "…"`, or an agent calls the `notify_user` tool, and Rota
  shows a Mac notification from that session. With `--needs-reply` the session
  is marked "Needs your reply" until you answer in its chat, from the notification's
  Reply field, or dismiss it. Shell sessions say "Needs your attention" and offer
  dismissal instead of Reply. Click
  the notification to open the session. This gives routines on every agent a
  Mac notification channel.
- **An inbox.** A session that finished since you last opened it is unread:
  bold in the list with a blue dot and counted in the menu bar panel. The Dock
  badge counts sessions that are unread or need your reply or attention, counting
  each session once. It clears when all sessions are read and all requests are resolved.
  A session that finishes while it is open is read at once.
  To come back to a session you read but have not dealt with, choose
  Session > Mark as Unread (Shift-Command-U) or Mark as Unread in the session's
  context menu. It stays unread, even while open, until you open it again or it finishes another run;
  the same command reads Mark as Read on an unread session.
- **Pinned sessions.** To keep a session at hand while you work in it for days, choose
  Session > Pin Session (Shift-Command-P) or Pin Session in the session's context menu.
  It stays under Pinned above the other sessions, and in history past the 50-session limit,
  until you choose Unpin Session. A session filter still applies to pinned sessions.
- **Interface scale.** Settings > General scales app content from 80% to 150%.
  Rota uses bundled IBM Plex Sans for interface text.
  View > Zoom In, Zoom Out and Reset (Command-Plus, Command-Minus,
  Command-0) adjust it immediately. Toolbar height, buttons, backgrounds, text
  and the Settings sections grow together. Text and icons render at their new size.
- **Readable chat text.** Settings > Chat independently controls the chat's
  font, monospaced font for commands and output, and text scale (70% to 200%).
  View > Chat Zoom offers Zoom In, Zoom Out and Reset (Option-Command-Plus,
  Option-Command-Minus, Option-Command-0). Each step changes the chat scale by
  five percentage points; Reset returns it to 100% without changing interface zoom.
  Text scale multiplies the interface scale: 110% interface and 120% text make
  chat text 132% of its base size. Headings, code, line heights and paragraph
  spacing grow together. At 100% for both scales, body text is 14 pt with a
  22 pt line height; code blocks use 12.5 pt with a 20 pt line height.
  An existing text size is converted to a scale, preserving the body size.
  The defaults are IBM Plex Sans for messages and JetBrains Mono for code,
  bundled with Rota so no font installation is needed. Existing font choices,
  including System and System monospaced, are preserved.
- **Agent Markdown as it is meant to read:** headings, lists, code blocks and
  tables with wrapping, content-based column widths and horizontal scrolling.
  Links to absolute local paths open the file in its default macOS application.
  On macOS 26, fully URL-encode link destinations that combine spaces and non-English characters.
  Local images appear as clickable previews; new sessions keep copies with their attachments.
  Tool screenshots and Codex generated images use the same previews. Codex file
  changes show each filename with an expandable diff. Large diffs scroll within
  the expanded section. Subagent activity appears as brief status notes when the
  harness supplies it; Antigravity reports confirmed launches.
- **Notifications** when a run fails, times out or cannot start, and when a
  missed slot is skipped; click one to open its session or routine. Completed runs notify too if you ask for it. A routine
  whose last five scheduled runs failed pauses itself and says so. Turn on
  **Notify only on failure** for a routine you look at only when it breaks,
  such as a health check or a data refresh: its unattended completed runs post no
  notification and arrive already read, so they stay out of the Unread filter
  and the Dock badge. Once you write into one of those sessions (in chat, by
  answering a question, in Terminal, or by asking an agent about a Shell run),
  that session switches back to normal completion notifications and unread
  tracking, while future unattended runs of the routine stay quiet. Failures,
  questions and agent notices still notify
  (`rota update <id> --quiet`, or `quiet` in the MCP routine tools).
  In System Settings > Notifications > Rota, select the **Persistent** alert
  style so questions and problems stay visible until dismissed. macOS applies
  this setting to the whole app. Rota removes informational notifications
  (successes, routine additions and ordinary agent notices) after 8 seconds,
  including from Notification Center, while Rota is running. Notices requiring
  a reply, sessions with outstanding questions, failures and automatic pauses
  do not expire.
  Agents must use `--needs-reply` or `needsReply: true` for requests requiring
  action; Rota does not infer urgency from notification text.
- **Import from Claude Desktop and Codex.** Reads the routines Claude Desktop
  schedules and the automations of the Codex app (read-only), with their
  schedules in words, and copies the ones you pick, turned off, so nothing runs
  twice. Search by name, project folder, or source app; already imported routines
  stay hidden until you ask to see them. Selection survives filtering, and the
  footer shows how many routines will be imported. Automations with the same
  name remain separate; imported source IDs are remembered across renames.
  Codex automations keep their model and reasoning effort. Automations with
  several project folders are listed as unsupported; create a separate Rota
  routine for each folder. Grok Build
  has no saved schedules to import: its `/loop` tasks live in one session.
- **Safe defaults, as in Claude Desktop.** Slots missed while the Mac slept or
  Rota was closed run once, late, marked **Run late**, if the last one is
  under seven days old; older ones are recorded as skipped. A slot that arrives
  while the previous run is still going is skipped quietly. Skips stay in the
  routine's history, out of the sessions list. A run takes as long as it
  needs; a routine can set a time limit if it should not.
- **Sleep and lost Wi-Fi do not lose work.** A due slot waits for
  the Mac to really wake and for the network, rather than starting in the
  seconds a closed Mac wakes for upkeep or failing on one that just woke. An agent run cut
  off by sleep or a network error
  simply continues in the same session once its agent's service answers again
  (twice at most per run); one that failed on the network before it started
  working runs again. Continuing or running it yourself first replaces that.
  A shutdown quits Rota without asking. Afterwards Rota reconnects to work that
  is still running; a run whose agent stopped is marked Interrupted, and a
  message continues it. Shell commands are never run again on their own.

## Usage

- **Add a routine** with **+**: the project folder, the skill it runs (the
  prompt defaults to "invoke the `<skill>` skill and follow it"), a schedule,
  the harness, and the model it runs on. A run takes as long as it needs
  unless you turn on a time limit. A Shell routine takes a command instead of a
  prompt and runs it with `zsh -c` in the project folder.
- **Run once or repeat.** Choose a date and time under **When**. **Does Not Repeat**
  schedules one run. Daily, Weekdays, Weekly and Monthly use that date and time
  to build the repetition; **Custom** exposes the cron field. A schedule that does
  not follow from the date under **When** shows as Custom. Repeating schedules
  can end after a chosen number of scheduled attempts in total, or continue
  without a limit. Manual **Run Now** and skipped slots do not consume that count;
  failed scheduled attempts do. Automatic recovery retries continue the same
  scheduled attempt and do not consume another count. Counts survive restarts. After the last attempt,
  the schedule shows **Schedule complete**, and all sessions remain available.
  Editing the date, repetition, cron or run limit starts a new count; renaming a
  routine or editing its prompt preserves progress. A completed schedule must be
  edited before it can be enabled again. Existing cron routines stay recurring.
- **Import** with the download button: pick routines from Claude Desktop or
  Codex. Turn each one off in its app before turning it on in Rota.
- Select a session to read it and write to it. **Show Routine** in its header
  opens the routine's page with its schedule, settings, and sessions.
  Under **Routines**, a routine
  shows its schedule and next run, the switch that pauses it, **Run Now** and its
  sessions; **Edit…** opens its settings, Delete included. A new routine runs
  on its schedule from the start.
- The calendar button in the toolbar (or **View > Show Schedule**, Shift-Command-S)
  replaces the session with the Schedule; the button, the shortcut (the menu item
  shows a checkmark while it is open) or Escape takes it away and returns to what was open. The arrows step a week at a time,
  **Today** starts at today again, and choosing a day in the strip scrolls to it.
  The filter menu, or **View > Schedule > Show Paused Routines**, adds where paused
  routines would run. `rota calendar [<id>] [--from YYYY-MM-DD] [--days N] [--paused]`
  and MCP `get_calendar` expose the same day-by-day view from the terminal and agents.
- Chat shows messages and basic tool activity. Unsupported tool-result content
  shows a notice with its type and available details. Resource links retain
  their name and URI as text; binary formats have no dedicated viewer. Optional
  control events are omitted. If chat history cannot be read, Rota shows a warning and uses the
  readable log. Long chats initially load about 50 entries; tool calls and their
  output stay together even when the group is larger. Load Earlier Messages
  brings in previous entries without splitting those groups. See [Transcript format](transcript-format.md) for the
  storage and compatibility contract.
- The sidebar folds away with the button beside the title, View > Hide
  Sidebar or Control-Command-S. Its visibility and resized width are kept across
  launches, so the divider returns to where you left it.
- The filter button beside **Sessions** offers **All Sessions**, **Running**, **Needs Attention**,
  **Unread**, **Failed**, and **Completed**. It filters sessions while keeping routines
  available. Select several categories to show sessions matching any of them. Each selected
  category appears as a pill below the section heading. Pills fill each row before
  wrapping to the next; press a pill's × to remove just that category.
  Choose All Sessions, or remove the last category, to show all sessions.
  Selected categories are restored after restarting Rota; resetting to All Sessions is saved too.
  Needs Attention includes questions, approvals, explicit attention requests,
  and sessions waiting in Terminal. Completed shows successful sessions without a pending request.
  An open session stays visible if it becomes read or finishes, until you select another
  session or change the filter. This keeps the chat from disappearing while you read.
- With the session list focused, Up and Down select sessions or routines, skipping day headings.
  Selecting a session keeps keyboard focus in the list. Shift-Tab focuses the session filter;
  its arrow keys choose a single category, and Tab returns to the list. Choosing a menu item also
  returns focus to the list. Inside the message field,
  arrows move the text cursor or selection as usual.
- With a session selected in the focused list, Return moves to its message field and
  Escape in the field returns to the list. Space and Page Down read further down the chat,
  Shift-Space and Page Up back up; paging to the end follows new messages again.
  Delete asks to delete the selected session, or the selected routine with its sessions.
- Settings… (Command-,), or Settings at the foot of the sidebar, opens
  Settings inside the main window: the sidebar lists General, Chat and Agents,
  and Back or Escape returns to your routines and sessions. It reopens on the
  section you used last.
- Menus: File > New Routine… (Command-N) and Import Routines…;
  Edit > Find Routine… (Command-F);
  View > Show Schedule (Shift-Command-S, checked while open) and View > Schedule (Today, Previous
  Week, Next Week, Show Paused Routines);
  Routine > Run Now (Command-R), Stop (Command-.) and Edit Routine…
  (Command-E), acting on the selected routine or the selected session's.
  Session > Show Routine (Shift-Command-R), Restart With, Ask Agent About Run, Quick Replies (Option-Command-1 to 9), Open or Continue in
  Terminal (Shift-Command-T), Show Log in Finder (Shift-Command-L), Show Question
  (Shift-Command-A), Dismiss Attention (Shift-Command-D), Pin Session (Shift-Command-P), Load Earlier Messages
  (Shift-Command-E) and Delete Session… act on the open session wherever keyboard
  focus is. With macOS keyboard navigation on, Tab does not reliably move between
  the sidebar and the session's buttons (a SwiftUI limitation); these menu commands
  and the keys above cover the same actions.
- The menu bar panel lists every routine with its next run; hover a row to run
  or stop it (VoiceOver offers both as actions), click it to open its latest session. Right-click the icon for Settings,
  updates and Quit. From the keyboard, Up and Down highlight a routine, Return opens its
  latest session, Command-R runs it, Command-. stops it, and Escape closes the panel.
- If the icon is hidden (behind the notch, or by a menu bar manager), open
  Rota again from Finder or Spotlight to get its window.

Routine tools retain their unattended execution policy (`bypassPermissions`
for Claude Code, `approvalPolicy: never` with `danger-full-access` for the Codex
daemon, `--always-approve` for Grok Build, and `--dangerously-skip-permissions`
for Antigravity; Pi never asks before a tool call, and in its RPC mode loads a
folder's `.pi` resources only where you trusted that folder in Pi). Rota does not grant or revoke Antigravity permissions;
permission requests surfaced from its archive offer only cancel/decline messages.
Native questions, explicit plan confirmations and MCP requests that reach Rota wait for your explicit answer,
in the app or through its CLI/MCP question tools.
Point a routine only at a project whose skill you trust.

Rota runs routines only while it is open; turn on **Launch at login** in
Settings, so schedules continue after the Mac starts. An
update installs without stopping running routines: they continue after Rota
relaunches.
Quitting Rota yourself while routines run asks first and stops them; their
sessions can be continued later.

After a Rota restart, Rota checks the existing native session or local process
before allowing another run. Recovery follows the same work without sending
another prompt. If the native state cannot be checked yet, the routine stays
occupied and Rota retries. A surviving terminal session can be opened with
Open in Terminal. Older runs without recovery metadata may have incomplete
recovered output; see [Harness compatibility](harness-compatibility.md).

Claude stream, Codex, Grok and Pi receive supported image attachments natively.
Other attachments remain file references for the agent's tools. Exposed
reasoning has a separate, expandable Reasoning row. Blocks without exposed text
do not appear. If the selected CLI and its
running service have different versions, the chat shows a warning; let other
sessions finish before restarting that service.

## Local performance diagnostics

Rota keeps a bounded diagnostic journal in `~/Library/Logs/Rota/Diagnostics`.
It records CPU, resident memory, main-queue delays and conversation read times,
with the app version and numeric UI context, and saves a stack sample of Rota's
own code when the interface freezes for a few seconds. Message text, routine
names and project paths are excluded. Nothing is uploaded. See
[Local performance diagnostics](performance.md) for the event format,
limitations and a collector for older installed builds.
