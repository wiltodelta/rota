# Agent questions

Rota distinguishes suspended protocol requests from asynchronous message questions.
An acknowledgment from the agent runtime is not evidence that Rota displayed a form.
Provider text alone never becomes a question: the adapter requires structured metadata.

Codex restores async question lifetimes from the entire paginated thread history
before emitting pending forms or notifications. Its existing
`Answer to your question <id>:\n<JSON>` receipts must match the original fields
and contain a valid accept, decline or cancel answer. Ordinary text, malformed
receipts and events from other threads cannot resolve a question. Duplicate
items do not reopen answered questions. In-flight receipts temporarily suppress
replay; the scheduler keeps the form until native delivery acknowledgment, so a
failed start or steer can be retried without losing the question.
`CodexQuestionRestoreTests` covers pagination, deferred/live events, repeated
resume, receipt validation and delivery failure with synthetic peers.

## Protocol inventory

The inventory follows installed Claude hook/control requests, Codex's experimental
JSON schema, Grok's installed guide and native ACP requests, and Pi's RPC
extension UI reference. Installed versions
are emitted by `scripts/check-harnesses.sh` and saved with runs. Recheck those
producers when upgrading a runner; fixtures are examples, not the schema.
Grok's live `initialize` response advertises capabilities and hook metadata but
not a complete list of interaction methods. This is a release-specific inventory,
not a claim to recognize every future vendor extension.

| Provider | Incoming request | Answer path | Lifetime |
| --- | --- | --- | --- |
| Codex | `item/tool/requestUserInput`, legacy `tool/requestUserInput` | RPC `answers`, keyed by question id | Until answer or `serverRequest/resolved` |
| Codex | Completed `agentMessage` with `questions`, emitted by `request_user_input_async` | Explicit user message, steering or continuing the same thread | Durable until an explicit answer/cancel/decline |
| Codex | `item/commandExecution/requestApproval` | Exact offered decision, including policy amendments | Pending RPC |
| Codex | `item/fileChange/requestApproval` | File approval decision, with proposed changes shown | Pending RPC |
| Codex | `item/permissions/requestApproval` | Requested permission subset and turn/session scope | Pending RPC |
| Codex | `execCommandApproval`, `applyPatchApproval` | Legacy decision spelling | Pending RPC |
| Codex | `mcpServer/elicitation/request` | MCP action and typed content | Pending RPC |
| Claude Code | `AskUserQuestion`, `ExitPlanMode` | Per-run `PreToolUse` hook, selected answers or plan decision | Suspended hook |
| Claude Code | `PermissionRequest`, stream `can_use_tool` | Explicit allow/deny and original tool input | Hook or stream control request |
| Claude Code | `Elicitation` | MCP action/content through a hook | Suspended hook |
| Claude Code (interactive) | A terminal dialog no hook answers, announced by a `Notification` hook | Option digit (numbered) or Up/Down arrows plus Return from live focus (unnumbered) typed into `screen`; Escape to cancel | Until answered or the dialog closes |
| Grok | `_x.ai/ask_user_question`, `x.ai/ask_user_question` | `accepted` answers or `cancelled` | Pending ACP request |
| Grok | `_x.ai/exit_plan_mode`, `x.ai/exit_plan_mode` | `approved` or `abandoned` | Pending ACP request |
| Grok | `_x.ai/mcp/elicit`, `x.ai/mcp/elicit` | MCP content with Grok's `outcome` spelling | Pending ACP request |
| Grok | `session/request_permission` | Offered ACP option id or cancellation | Current runner retains automatic execution permissions |
| Antigravity | Native archive `ask_question` call; stream step is `unknown` | Explicit user message continuing the same conversation | Durable until explicit answer/cancel/decline |
| Antigravity | Archived `ask_permission`, `ask_custom_permission`, unsupported questionnaire | Cancel/decline instruction only; no native grant/revocation | Durable message question |
| Pi | RPC `extension_ui_request` with `select`, `confirm`, `input` or `editor` from an extension | `extension_ui_response` with the `value`, `confirmed` or `cancelled` | Pending dialog; withdrawn when Pi resolves a timed dialog itself |

Ordinary execution policies remain configured by the runners. A native question,
plan decision or elicitation is a separate interaction, not permission to execute.
Unrecognized JSON-RPC methods receive a method-not-found error, not an approval.
Authentication token refresh, attestation generation, time requests and arbitrary
dynamic tool execution are not user-question protocols.

## Form shapes and explicit limits

`AgentQuestion.context` is optional technical tool input, displayed separately
under a collapsed Tool details disclosure. The instructions and answer controls
stay outside its bounded scroll area. Interactive Claude retries unreadable
terminal choices after a notification; once readable, they replace the fallback
question without submitting an answer.

Native questionnaires preserve multiple questions, single/multiple selection,
option descriptions and previews, custom text, and Codex private input. The
async Codex wire format supplies titles and optional string options, without
field ids; Rota assigns stable indices inside the original message id.

MCP `form`, `openai/form` and `openaiForm` use the shared field adapter.
Rota does not opt in to unrestricted OpenAI form schemas; it recognizes these
wire aliases if delivered and checks that their fields are representable. Supported
fields are strings, booleans, numbers, integers, string enums (including titled
`oneOf`, legacy `enumNames`) and arrays of enums (including titled `anyOf`).
Required fields and numeric/length/item bounds are validated; defaults never
stand in for consent. Unanswered optional fields are omitted rather than becoming
false or an empty string. Password/write-only string inputs use private entry.
URL requests show a link and wait for an explicit completion, decline or cancel;
a local test does not authenticate to a real service.

`openai/userVerification` requires device proof Rota cannot generate. The app
shows the request and offers cancel/decline, directing the user to the provider's
app. Extended forms requiring nested objects, references or unsupported root
schemas likewise have a visible refusal path instead of silently returning
strings or an empty object. These paths are deliberately not advertised as
successful device verification or full support for arbitrary JSON Schema.

Asynchronous questions stay in history outside the session retention limit.
The app does not retain a dead RPC callback for them. A pending blocking request
is shown before an earlier async question, because steering an answer cannot
replace its RPC reply. Switching to that request preserves the earlier form draft. Failed continuation leaves
them pending, and a second question is not cleared by answering the first.
Answer fields and submission actions stay in the question card; the ordinary
composer always keeps its own draft. Async questions allow independent messages
and attachments. Blocking requests prevent sending those messages, while still
allowing editing; answering the form never automatically sends the ordinary draft.
Show Question stays pinned outside the transcript so scrolling cannot hide the
route back to the pending form.
Native Terminal replies are unstructured and cannot automatically prove which
persisted async decision was answered; answer the form in Rota for a recorded decision.

## Verification

`QuestionCoverageTests`, `AgentQuestionTests`, `SchedulerTests`, `StorageTests`
and `JSONRPCPeerTests` exercise adapters, refusal paths, scheduler state,
restart, retention, cancellation, replay deduplication and late RPC replies.
The runner seam test sends an actual `item/completed` notification through
`CodexDaemonRun` and verifies that its metadata reaches `RunEvents`.

Opt-in live checks spend vendor quota and create native sessions:

```sh
bash scripts/check-harnesses.sh --live
```

The live and contract suites check installed agents, tool output and mid-turn
messaging, while `crates/rota-core/tests/installed_harness_contracts.rs` walks
interaction methods in the installed Codex JSON schema without inference, as part
of the ordinary test suite. Interactive Claude
also needs `ROTA_INTERACTIVE_TEST_DIR` set to an already trusted test workspace.
Tests never create trust grants or change the agents' own configuration.

With `ROTA_INTERACTIVE_TEST_DIR`, two live tests drive interactive Claude in
`default` mode through a wrapper. One drops the `PermissionRequest` hook, so the
permission dialog waits on the screen alone; it must reach the host once and
take "No". The other keeps the hook waiting for 20 seconds; Claude's
notification about the same dialog must not reach the host. Both passed on
2026-10-27 with claude 2.1.311, and disabling the open-question check made the
second fail. Computer use's own dialog was not induced on that day; an isolated
live test (`testClaudeInteractiveUnnumberedDialogIsAnswered`) drives a real
unnumbered (`hideIndexes`) MCP project-approval dialog in `screen -U` and answers
it from live focus (claude 2.1.323, 2026-11-13).

Live questionnaire checks do not cover every vendor approval, real MCP server,
URL login or device-verification flow. Those variants have deterministic wire
and lifecycle coverage, with the unsupported paths explicitly marked above.
`scripts/ui-check.sh --questions-only` renders finished async choice/text forms,
the device-verification refusal surface, mixed async/blocking requests and a
Claude terminal dialog with its four permission options in
both appearances at 820 x 520 pt,
measures their window and element bounds and never starts an agent. The full
script includes the async form too. A full-script attempt on 2026-10-19 stopped
at its cold menu-panel window lookup before reaching the question checks; a
separate cold-panel probe did show the panel. The focused question check passed,
including typing an async draft, injecting a blocking request through the real
control socket, canceling it and verifying that the draft returns unchanged.
With `ROTA_UI_QUESTION_HARNESS=antigravity`, the focused check also exercises
multiple selection and the permission-refusal surface. A separate check using
the same fixtures, the development panel hook and the
actual Open Rota button through Accessibility rendered all question states in
both appearances. The standard launcher also reproduced an empty window tree
with an idle app after signing. Reopening without environment flags did not
reliably resolve it, and a fresh-signed panel launch also failed once. No app
launch fix is claimed from these checks; the successful rendered check used the
already built bundle, and the cold-launch test limitation remains open.

Verification on 2026-10-19: the native question round trips passed for
Claude Code, Codex and Grok, including interactive Claude, Claude/Grok multiple selection and an
async Codex answer in a later turn. The installed Codex interaction-schema walk
passed. Regression live harness tests passed with only the separately exercised
interactive-mode configuration test skipped. Protocol tests cover the other
approval and elicitation families; real URL login and device proof were not
performed. Mutation checks rejected dropping async metadata, clearing pending
questions at completion, inventing optional values and losing blocking priority.

Owned Codex test threads should be deleted through the daemon that owns them,
over `app-server proxy` and the existing WebSocket/JSON-RPC transport. A second
independent stdio server can report an active writer even after a test turn has
finished; deleting through the owning daemon succeeded. Do not stop a shared
daemon that still hosts other sessions.

## Antigravity question coverage

Antigravity questionnaires use a durable message bridge. The installed CLI
emits the questionnaire's stream step as `unknown`, without its arguments.
`AntigravityQuestionArchive` incrementally reads completed native
`PLANNER_RESPONSE.tool_calls` metadata from the same conversation's archive;
`transcript_full.jsonl` preserves `args.questions` as an array; the summary
`transcript.jsonl` JSON-encodes and can truncate it. The reader prefers the full
archive and retains summary compatibility. It ignores prose and reasoning.
Single and multiple selection, multiple questions, custom text and empty-option
text fields become the shared Rota form. Stable conversation/step/call ids
deduplicate native row revisions. Resume starts beyond the old archive;
partial rows wait for their newline, and unreadable/truncated sources report
that question sync paused and mark the run failed rather than silently claiming
no questions exist, even if the model process returned success.
An incomplete final archive row is also an error once the native process exits.

The headless native tool returns `User Skipped` even while stdin remains open.
Rota does not pretend to answer that suspended tool. Its form stays pending
after the turn finishes; an explicit answer/cancel/decline continues the same
conversation with a user message. A live test through the real Scheduler
verified two forms, multiple selection and a new custom answer, which the
agent repeated on the next turn. It also verified that answered native calls
did not reappear. `AntigravityQuestionTests` covers the wire adapter, partial
and duplicate records, truncated summaries, full-archive continuation, corrupt
sources and the runner-to-host seam. `AntigravityQuestionRestoreTests` verifies
that saved fallback cards recover their fields at startup without reopening
answered questions, changing activity or launching the agent.

The runner's `--dangerously-skip-permissions` execution policy remains in
effect. Archived `ask_permission` and `ask_custom_permission` calls offer only
cancel/decline messages and explain that Rota cannot grant or revoke native
permissions here. This is an unsupported approval surface, not a blocking
permission gate. Unknown question shapes use the same visible refusal path.
The custom permission tool's argument/response contract and an MCP elicitation
bridge remain unverified. See [the runner's implementation and verification limits](architecture.md#antigravity-cli).

A no-generation protocol check on 2026-10-19 sent `control_request` and
`control_response` separately to the installed CLI in a disposable workspace.
Both returned exit 2 and an `ERROR` result stating that the input event is not
supported, with zero turns and zero usage. This matches the
[headless protocol reference](https://www.antigravity.google/docs/cli/headless/#unsupported-messages).
Thus a Claude-style response on stdin is not an available answer path. The
[official hooks reference](https://www.antigravity.google/docs/hooks) has a
different camelCase gating contract, not a documented native questionnaire
answer override. Rota does not install hooks or modify the agent's configuration
to provide its archive/message bridge.

## Sources

- [Codex app-server requests and approvals](https://learn.chatgpt.com/docs/app-server).
  The installed `generate-json-schema --experimental` also exposes async
  `agentMessage.questions`, form aliases and device verification.
- [Claude Code hooks](https://code.claude.com/docs/en/hooks), plus installed
  `claude --help` for stream input and permission hosting.
- Grok's installed user guide, sections 03 (question, elicitation and permission
  cards), 15 (ACP), 19 (plan approval) and 26 (configuration). The wire adapters
  retain both documented extension-prefix spellings.
- [MCP elicitation specification](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation).
