#!/bin/bash
# End-to-end UI check of the built Rota.app through the Accessibility API
# (scripts/ui-driver.swift): create a routine in the New Routine sheet, run it,
# follow its session, and capture every main surface in both appearances at the
# 820 pt minimum width. It runs the development build (com.wiltodelta.rota.dev)
# on a fresh data folder and its own defaults, beside the installed Rota, which it
# never quits or reads. Needs Accessibility and Screen Recording for the terminal.
#   scripts/ui-check.sh           shell routine only, no agent quota spent
#   scripts/ui-check.sh --live    also message a running Codex session
#   scripts/ui-check.sh --scroll-only     long transcript and question navigation only
#   scripts/ui-check.sh --parallel-only   continue and stop independent sessions with synthetic Claude
#   scripts/ui-check.sh --paint-only      first transcript paint without AX or scroll input
#   scripts/ui-check.sh --filters-only    combined session categories, resets and routine search only
#   scripts/ui-check.sh --calendar-only   the Schedule view, its toolbar button and menu only
#   scripts/ui-check.sh --keyboard-only   session/filter arrows, focus, session keys, panel keys, live states
#   scripts/ui-check.sh --switch-only     repeated session switches, paint checked before transcript AX
#   scripts/ui-check.sh --questions-only  finished question and verification states only
#   scripts/ui-check.sh --harnesses-only  reasoning and CLI/service compatibility states only
#   scripts/ui-check.sh --restart-only   cross-harness restart with synthetic agent output
#   scripts/ui-check.sh --discussion-only Shell discussion field: picker, keys, zoom, link, no agent
#   scripts/ui-check.sh --settings-only   Settings in the main window only
#   ROTA_UI_QUESTION_HARNESS=antigravity scripts/ui-check.sh --questions-only
#   ROTA_UI_TERMINAL=terminal scripts/ui-check.sh  use Terminal in both appearances
#   python3 scripts/ui-suite.py --modes filters questions  build once, actions and render matrix
# Internal suite options: --prepared MANIFEST, --phase all|actions|renders,
# --appearance both|light|dark, --scale both|normal|zoom (filters only).
# A failed check saves the screen, Rota's windows and its AX geometry under $OUT/failures.
set -Eeuo pipefail  # -E: functions trip the ERR trap too
cd "$(dirname "$0")/.."

# Default to a disposable VM. --host is only for host diagnostics agreed with Victor.
AUDIT="${ROTA_MACAUDIT:-$HOME/Documents/GitHub/claude-config/skills/ui-audit-macos/scripts/macaudit.py}"
if [[ "${1:-}" == --host ]]; then
    shift
    uv run -q "$AUDIT" scope --allow-host
else
    uv run -q "$AUDIT" scope
fi

OUT="${ROTA_UI_OUT:-$(mktemp -d /tmp/rota-ui-results.XXXXXX)}"
LIVE="${1:-}"
[[ $# == 0 ]] || shift
PREPARED=""; PHASE=all; APPEARANCE=both; SCALE=both
while [[ $# -gt 0 ]]; do
    [[ $# -ge 2 ]] || { echo "Missing value for $1" >&2; exit 2; }
    case "$1" in
        --prepared) PREPARED="$2" ;;
        --phase) PHASE="$2" ;;
        --appearance) APPEARANCE="$2" ;;
        --scale) SCALE="$2" ;;
        *) echo "Unknown UI option: $1" >&2; exit 2 ;;
    esac
    shift 2
done
case "$LIVE" in
    ""|--full|--live|--filters-only|--calendar-only|--questions-only|--settings-only|--harnesses-only|--restart-only|--discussion-only|\
        --keyboard-only|--scroll-only|--parallel-only|--paint-only|--switch-only) ;;
    *) echo "Unknown UI mode: $LIVE" >&2; exit 2 ;;
esac
case "$PHASE" in all|actions|renders) ;; *) echo "Unknown UI phase: $PHASE" >&2; exit 2 ;; esac
case "$APPEARANCE" in both) APPEARANCES=(light dark) ;; light|dark) APPEARANCES=("$APPEARANCE") ;;
    *) echo "Unknown appearance: $APPEARANCE" >&2; exit 2 ;; esac
case "$SCALE" in both) SCALES=(normal zoom) ;; normal|zoom) SCALES=("$SCALE") ;;
    *) echo "Unknown scale: $SCALE" >&2; exit 2 ;; esac
if [[ "$PHASE" != all || "$APPEARANCE" != both || "$SCALE" != both ]]; then
    [[ "$LIVE" == --filters-only || "$LIVE" == --calendar-only || "$LIVE" == --questions-only ]] \
        || { echo "Phase and appearance selection require filters, calendar or questions mode" >&2; exit 2; }
    [[ "$LIVE" == --filters-only || "$LIVE" == --calendar-only || "$SCALE" == both ]] \
        || { echo "Scale selection requires filters or calendar mode" >&2; exit 2; }
fi
WORK="$(mktemp -d /tmp/rota-ui-work.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT
# The build under test keeps everything here; the command inside it follows ROTA_DATA_DIR too.
export ROTA_DATA_DIR="$WORK/data"
SUPPORT="$ROTA_DATA_DIR"
LOGS="$ROTA_DATA_DIR/Logs"
DOMAIN="com.wiltodelta.rota.dev"
APP="$PWD/Rota.app"
DRIVER="$WORK/driver"
TERMINAL_MODE="${ROTA_UI_TERMINAL:-auto}"
[[ -f "$AUDIT" ]] || { echo "Set ROTA_MACAUDIT to the shared macaudit.py helper." >&2; exit 1; }
python3 scripts/ui_preparation.py idle
if [[ -n "$PREPARED" ]]; then
    python3 scripts/ui_preparation.py validate --manifest "$PREPARED" > "$WORK/prepared-paths"
    { IFS= read -r APP; IFS= read -r DRIVER; } < "$WORK/prepared-paths"
    export ROTA_BUNDLE_ID="$DOMAIN"
fi

pass() { echo "ok    $1"; }
fail() {
    echo "FAIL  $1"
    # Diagnose from what the failure saw, not from a second run.
    local pid
    pid="$(pgrep -f "^$APP/Contents/MacOS/Rota$" | head -1)" \
        && uv run -q "$AUDIT" evidence --pid "$pid" --out "$OUT/failures" --label "$1" >/dev/null || true
    exit 1
}
check() { if "$@" >/dev/null 2>&1; then pass "${*: -1}"; else fail "${*: -1}"; fi; }

# `wait_value <id> <value> [attempts]`, 0.2 s apart.
wait_value() {
    local actual attempt
    for ((attempt = 0; attempt < ${3:-30}; attempt++)); do
        if actual="$("$DRIVER" value "$1" 2>/dev/null)" && [[ "$actual" == "$2" ]]; then return 0; fi
        sleep 0.2
    done
    return 1
}

wait_text() {
    local attempt count
    for ((attempt = 0; attempt < 150; attempt++)); do
        count="$("$DRIVER" text-count "$1")" || return 1
        [[ "$count" -gt 0 ]] && return 0
        sleep 0.2
    done
    fail "text did not appear: $1"
}

wait_exists() {
    local attempt
    for ((attempt = 0; attempt < 150; attempt++)); do
        "$DRIVER" exists "$1" && return 0
        sleep 0.2
    done
    fail "element did not appear: $1"
}

wait_gone() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        "$DRIVER" exists "$1" || return 0
        sleep 0.2
    done
    return 1
}

wait_visible() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        "$DRIVER" visible "$1" >/dev/null 2>&1 && return 0
        sleep 0.2
    done
    return 1
}

# Only the build under test, by its full path: never the installed app.
quit_rota() {
    local app_pid child command
    # Settings inspections can still be running when a pane closes. Stop only
    # this build's read-only MCP children before their parent exits.
    for app_pid in $(pgrep -f "^$APP/Contents/MacOS/Rota$" || true); do
        for child in $(pgrep -P "$app_pid" || true); do
            command="$(ps -o args= -p "$child")" || continue
            case "$command" in
                *" mcp get rota"|*" mcp list --json"|*" mcp list") kill "$child" 2>/dev/null || true ;;
            esac
        done
    done
    pkill -f "^$APP/Contents/MacOS/Rota$" || true
    while pgrep -f "^$APP/Contents/MacOS/Rota$" >/dev/null; do sleep 0.5; done
}

cleanup() {
    if [[ ( -z "$LIVE" || "$LIVE" == --full || "$LIVE" == --live ) && -S "$SUPPORT/rota.sock" ]]; then
        local routine
        for routine in ui-shell-light ui-shell-dark; do
            "$APP/Contents/Helpers/rota" stop "$routine" >/dev/null 2>&1 || true
        done
    fi
    if [[ "$LIVE" == --keyboard-only && -S "$SUPPORT/rota.sock" ]]; then
        "$APP/Contents/Helpers/rota" stop keyboard-running >/dev/null 2>&1 || true
    fi
    quit_rota
    defaults delete "$DOMAIN" >/dev/null 2>&1 || true
    if [[ "$HAD_DEFAULTS" == 1 ]]; then
        defaults import "$DOMAIN" "$WORK/defaults.plist"
        defaults export "$DOMAIN" "$WORK/restored.plist"
        python3 - "$WORK/defaults.plist" "$WORK/restored.plist" <<'PYTHON'
import plistlib
import sys
with open(sys.argv[1], "rb") as before, open(sys.argv[2], "rb") as after:
    assert plistlib.load(before) == plistlib.load(after), "Development defaults were not restored"
PYTHON
    fi
    rm -rf "$WORK"
}

# LaunchServices can refuse to open an app that has just quit (error -600), so try again.
# The data folder goes along, since an app opened by LaunchServices does not inherit the shell's environment.
open_rota() {
    for _ in 1 2 3; do open --env "ROTA_DATA_DIR=$ROTA_DATA_DIR" "$@" "$APP" && return 0; sleep 2; done
    return 1
}

launch() {
    open_rota --env "ROTA_APPEARANCE=$1"
    sleep 4
    open_rota
    # LaunchServices can return before the main window is available to Accessibility.
    wait_exists newRoutine
}

check_layout() {
    local violations
    violations="$("$DRIVER" gate)"
    if [[ "${violations##*$'\n'}" == "0 violations" ]]; then pass "layout $1"
    else printf '%s\n' "$violations"; fail "layout $1"
    fi
}

check_agents_scrolling() {
    local mode amount
    wait_exists agentAccess-antigravity
    # AXReveal and scrollbar values bypass the wheel delivery path that can be
    # swallowed by a natural-height Form nested inside another scroll view.
    for mode in pixel line; do
        if [[ "$mode" == pixel ]]; then amount=3000; else amount=200; fi
        "$DRIVER" scroll-wheel Agents "$amount" "$mode"
        check wait_visible agentCLIsHeading
        "$DRIVER" scroll-wheel Agents "-$amount" "$mode"
        check wait_visible agentAccess-antigravity
        check wait_visible agentAccessFooter
    done
}

capture() {
    local title="$1" name="$2" id actual_width actual_height desired_height="${3:-600}"
    "$DRIVER" window "$title" 820 "$desired_height" || true
    sleep 1
    actual_width="$("$DRIVER" bounds "$title" | awk '{print $3}')"
    awk -v width="$actual_width" 'BEGIN { exit !(width >= 819.5 && width <= 820.5) }' \
        || fail "$name is not at minimum width: $actual_width"
    actual_height="$("$DRIVER" bounds "$title" | awk '{print $4}')"
    awk -v height="$actual_height" -v expected="$desired_height" \
        'BEGIN { exit !(height >= expected - 0.5 && height <= expected + 0.5) }' \
        || fail "$name has height $actual_height, expected $desired_height"
    id="$("$DRIVER" wid "$title")"
    screencapture -x -o -l "$id" "$OUT/$name.png" && pass "captured $name"
    check_layout "$name"
}

session_value() {
    python3 -c 'import json,sys; r=json.load(open(sys.argv[1]))[0]; print(sys.argv[2] in json.dumps(r["outcome"]), r.get("sessionID") or "")' \
        "$SUPPORT/runs/$1.json" "$2"
}

HAD_DEFAULTS=0
if defaults export "$DOMAIN" "$WORK/defaults.plist" 2>/dev/null; then HAD_DEFAULTS=1; fi
trap cleanup EXIT
trap 'fail "UI check command at line $LINENO"' ERR
case "$TERMINAL_MODE" in
    auto) ;;
    terminal) pass "terminal override: Terminal in both appearances" ;;
    *) fail "ROTA_UI_TERMINAL must be auto or terminal" ;;
esac
if [[ -z "$PREPARED" ]]; then
    RELEASE=0 ./create-app.sh >/dev/null
    swiftc -O scripts/ui-driver.swift -o "$DRIVER"
fi
mkdir -p "$OUT" "$WORK/project"
quit_rota
defaults delete "$DOMAIN" >/dev/null 2>&1 || true

# The terminal a process runs in: the app among its ancestors.
terminal_of() {
    local pid="$1" name
    while [[ -n "$pid" && "$pid" -gt 1 ]]; do
        name="$(ps -o comm= -p "$pid")"
        case "$name" in *iTerm*) echo iTerm; return ;; *Terminal.app*|*/Terminal) echo Terminal; return ;; esac
        pid="$(ps -o ppid= -p "$pid" | tr -d ' ')"
    done
}

ITERM="$(mdfind "kMDItemCFBundleIdentifier == 'com.googlecode.iterm2'" | head -1)"

# Render only synthetic question states when auditing the question adapters.
check_question_forms() {
    local appearance="$1" routine="$2" kind="${3:-async}"
    python3 - "$SUPPORT" "$routine" "$WORK/project" "$kind" "${ROTA_UI_QUESTION_HARNESS:-codex}" <<'PYTHON'
from pathlib import Path
from datetime import datetime, timezone
import json
import sys
import uuid
root, routine = Path(sys.argv[1]), sys.argv[2]
harness = sys.argv[5]
assert harness in {"codex", "antigravity"}, harness
root.mkdir(parents=True, exist_ok=True)
(root / "runs").mkdir(exist_ok=True)
if not (root / "routines.json").exists():
    (root / "routines.json").write_text(json.dumps([{
        "id": routine, "name": "UI check " + routine.removeprefix("ui-shell-"),
        "workingDirectory": sys.argv[3], "schedule": "0 10 * * *", "harness": "shell",
        "enabled": False, "prompt": "Synthetic question fixture",
    }]))
history = root / "runs" / f"{routine}.json"
if history.exists():
    records = json.loads(history.read_text())
else:
    log = root / "Logs" / routine / "questions.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    messages = ["Scroll fixture message %d.\n" % index + "\n\n".join(
        "A paragraph with enough wrapped text to exercise different transcript row heights. " * 3
        for _ in range(1 + index % 5)) for index in range(120)]
    log.write_text("\n".join(messages))
    size = log.stat().st_size
    kinds = ["agent", "tool", "output", "status", "agent"]
    entries = [{"version": 1, "type": "header", "logSize": 0}] + [
        {"version": 1, "type": "item", "id": index, "kind": kinds[index % len(kinds)],
         "text": text if kinds[index % len(kinds)] == "agent" else "Synthetic transcript update.", "logSize": size}
        for index, text in enumerate(messages)]
    log.with_name(log.name + ".chat.jsonl").write_text("".join(json.dumps(row) + "\n" for row in entries))
    stamp = datetime.now(timezone.utc).isoformat(timespec="seconds").replace("+00:00", "Z")
    records = [{"id": str(uuid.uuid4()).upper(), "routineID": routine, "trigger": "manual",
                "harness": "codex", "startedAt": stamp, "endedAt": stamp,
                "outcome": {"succeeded": {}}, "logPath": str(log)}]
records[0]["questions"] = [{
    "id": "synthetic-async", "title": "Codex needs your reply", "detail": "",
    "replyViaMessage": True, "allowsDecline": False,
    "actions": [{"id": "accept", "label": "Send Answer", "detail": ""}],
    "fields": [
        {"id": "0", "title": "Which color?", "detail": "", "kind": "choice", "required": True,
         "allowsOther": True, "options": [{"id": color, "label": color, "detail": ""}
                                           for color in ["Blue", "Green"]]},
        {"id": "1", "title": "Any notes?", "detail": "Explain any additional constraints. " * 12,
         "kind": "text", "options": [],
         "required": True, "allowsOther": True},
    ],
}]
records[0]["harness"] = harness
if harness == "antigravity":
    question = records[0]["questions"][0]
    question["title"] = "Antigravity needs your reply"
    question["fields"][1]["id"] = "2"
    question["fields"].insert(1, {
        "id": "1", "title": "Which fruit?", "detail": "", "kind": "multiple", "required": True,
        "allowsOther": True, "options": [{"id": fruit, "label": fruit, "detail": ""}
                                          for fruit in ["Apple", "Pear", "Plum"]],
    })
if sys.argv[4] == "verification":
    records[0]["questions"] = [{"id": "verification", "title": "Device verification required",
        "detail": "This request requires device verification in the provider's app. Cancel here to continue there.",
        "fields": [], "actions": [], "allowsDecline": True, "replyViaMessage": True}]
    if harness == "antigravity":
        records[0]["questions"][0].update({
            "title": "Permission request needs Antigravity",
            "detail": "Antigravity handles permissions through its headless execution policy. "
                      "Rota cannot grant or revoke them here. Cancel or decline to send that instruction "
                      "to the conversation; use Antigravity itself to manage permissions.",
        })
    records[0]["questions"][0]["context"] = "Synthetic tool request\n" + "\n".join(
        '  {"name": "inspect", "input": {"line": %d}}' % index for index in range(80))
records[0]["attention"] = records[0]["questions"][0]["title"]
# No native session id: this fixture must never start a real continuation.
records[0].pop("sessionID", None)
history.write_text(json.dumps(records))
PYTHON
    launch "$appearance"
    "$DRIVER" press showQuestion
    check wait_visible cancelQuestion
    if [[ "$PHASE" == renders && "$kind" == async ]]; then
        render_question_forms "$appearance"
        quit_rota
        return
    fi
    if [[ "$kind" == verification ]]; then
        "$DRIVER" reveal cancelQuestion
        check "$DRIVER" visible cancelQuestion
        check "$DRIVER" visible declineQuestion
        check "$DRIVER" exists questionContext
        if "$DRIVER" visible questionContextText; then fail "tool details must start collapsed"; fi
        capture "UI check $appearance" "$appearance-tool-details-collapsed" 520
        "$DRIVER" disclose questionContext Expanded
        check "$DRIVER" exists questionContextText
        "$DRIVER" reveal cancelQuestion
        check "$DRIVER" visible cancelQuestion
        capture "UI check $appearance" "$appearance-tool-details-expanded" 520
        "$DRIVER" disclose questionContext Collapsed
        if "$DRIVER" exists answerQuestion-accept; then fail "unsupported request must not offer approval"; fi
        local refusal="$appearance-verification-question"
        if [[ "${ROTA_UI_QUESTION_HARNESS:-codex}" == antigravity ]]; then
            refusal="$appearance-permission-question"
        fi
        capture "UI check $appearance" "$refusal" 520
        quit_rota
        return
    fi
    # Session > Show Question (Shift-Command-A) brings the card back into view.
    "$DRIVER" focus composer
    "$DRIVER" key shift-command-a
    check wait_visible questionOption-0-Blue
    check "$DRIVER" visible composer
    "$DRIVER" set composer "An unrelated draft"
    capture "UI check $appearance" "$appearance-async-question-finished" 520
    "$DRIVER" press questionOther-0
    wait_exists questionField-0
    "$DRIVER" set questionField-0 "A custom answer"
    wait_value composer "An unrelated draft" || fail "custom answers keep the ordinary editor independent"
    # Command and the row's number pick it while the message field keeps focus and text.
    "$DRIVER" focus composer
    "$DRIVER" key command-1
    wait_value questionOption-0-Blue Selected || fail "Command-1 picks the first option"
    wait_value composer "An unrelated draft" || fail "Command-1 leaves the draft unchanged"
    check wait_exists nextQuestion
    "$DRIVER" reveal nextQuestion
    "$DRIVER" press nextQuestion
    if [[ "${ROTA_UI_QUESTION_HARNESS:-codex}" == antigravity ]]; then
        check wait_visible questionOption-1-Pear
        "$DRIVER" press questionOption-1-Pear
        "$DRIVER" press questionOption-1-Plum
        capture "UI check $appearance" "$appearance-async-question-multiple" 520
        "$DRIVER" press nextQuestion
    fi
    local field=1
    [[ "${ROTA_UI_QUESTION_HARNESS:-codex}" == antigravity ]] && field=2
    check wait_exists "questionField-$field"
    "$DRIVER" set "questionField-$field" "A separate answer"
    if [[ "$LIVE" == --scroll-only ]]; then
        local mode amount first window
        for mode in line pixel; do
            if [[ "$mode" == line ]]; then amount=2000; else amount=60000; fi
            "$DRIVER" scroll-wheel "UI check $appearance" "$amount" "$mode"
            sleep 1
            if [[ "$mode" == line ]]; then
                local anchor before after
                # The tail opens at 70; the next page begins at 20. Keep the old row at its pixel offset.
                for anchor in 70 20; do
                    before="$("$DRIVER" bounds "transcriptItem-$anchor")"
                    "$DRIVER" press loadEarlierMessages
                    sleep 2
                    after="$("$DRIVER" bounds "transcriptItem-$anchor")"
                    python3 - "$before" "$after" <<'PYTHON'
import sys
before, after = (list(map(float, value.split())) for value in sys.argv[1:])
assert abs(before[1] - after[1]) <= 1, f"Paging moved the reading position: {before[1]} -> {after[1]}"
PYTHON
                    "$DRIVER" scroll-wheel "UI check $appearance" "$amount" "$mode"
                    sleep 1
                done
            fi
            first="$("$DRIVER" bounds transcriptItem-0)"
            window="$("$DRIVER" bounds "UI check $appearance")"
            python3 - "$first" "$window" <<'PYTHON'
import sys
row, window = (list(map(float, value.split())) for value in sys.argv[1:])
assert window[1] <= row[1] < window[1] + window[3], "First message must remain on screen after wheel input"
PYTHON
            capture "UI check $appearance" "$appearance-scroll-start-$mode" 520
            # Lazy rows replace estimates while scrolling; one fixed gesture may stop short.
            for _ in 1 2 3; do
                "$DRIVER" scroll-wheel "UI check $appearance" "-$amount" "$mode"
                if wait_visible answerQuestion-accept; then break; fi
            done
            check "$DRIVER" visible answerQuestion-accept
        done
    fi
    wait_value composer "An unrelated draft" || fail "ordinary draft stays separate from the answer"
    "$DRIVER" scroll-wheel questionCard 3000 pixel
    sleep 1
    if [[ "$LIVE" == --scroll-only ]] && "$DRIVER" visible answerQuestion-accept >/dev/null 2>&1; then
        fail "wheel input must leave the question"
    fi
    check "$DRIVER" visible composer
    check "$DRIVER" visible showQuestion
    "$DRIVER" press showQuestion
    check wait_visible "questionField-$field"
    check wait_visible "answerQuestion-accept"
    capture "UI check $appearance" "$appearance-async-question-text" 520
    for _ in 1 2 3; do "$DRIVER" key command-plus; done
    check wait_visible showQuestion
    "$DRIVER" press showQuestion
    check "$DRIVER" visible composer
    check wait_visible "answerQuestion-accept"
    capture "UI check $appearance" "$appearance-async-question-text-zoom" 520
    "$DRIVER" key command-zero
    quit_rota

}

render_question_forms() {
    local appearance="$1" field=1
    "$DRIVER" set composer "An unrelated draft"
    capture "UI check $appearance" "$appearance-async-question-finished" 520
    "$DRIVER" press questionOption-0-Blue
    check wait_exists nextQuestion
    "$DRIVER" reveal nextQuestion
    "$DRIVER" press nextQuestion
    if [[ "${ROTA_UI_QUESTION_HARNESS:-codex}" == antigravity ]]; then
        check wait_visible questionOption-1-Pear
        "$DRIVER" press questionOption-1-Pear
        "$DRIVER" press questionOption-1-Plum
        capture "UI check $appearance" "$appearance-async-question-multiple" 520
        "$DRIVER" press nextQuestion
        field=2
    fi
    check wait_exists "questionField-$field"
    "$DRIVER" set "questionField-$field" "A separate answer"
    "$DRIVER" press showQuestion
    check wait_visible answerQuestion-accept
    capture "UI check $appearance" "$appearance-async-question-text" 520
    for _ in 1 2 3; do "$DRIVER" key command-plus; done
    # The zoom invalidates AX nodes even when the button remains visible.
    check wait_visible showQuestion
    "$DRIVER" press showQuestion
    check wait_visible answerQuestion-accept
    capture "UI check $appearance" "$appearance-async-question-text-zoom" 520
    "$DRIVER" key command-zero
}

inject_question() {
    python3 - "$SUPPORT" "$1" "$2" <<'PYTHON'
import json
from pathlib import Path
import socket
import sys
root, session, kind = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
question = {"id": kind, "title": "Async note" if kind == "async-draft" else "Blocking approval",
            "detail": "", "fields": [], "allowsDecline": False,
            "actions": [{"id": "accept", "label": "Send Answer", "detail": ""}]}
if kind == "terminal-dialog":
    # Claude Code 2.1.311's permission dialog as an interactive run reads it off the screen.
    question["title"] = "Claude needs your permission"
    question["detail"] = "Do you want to proceed?\n\nBash\n{\n  \"command\" : \"touch notes.txt\"\n}"
    question["actions"] = [{"id": label, "label": label, "detail": ""} for label in (
        "Yes", "Yes, and always allow access to /tmp/work from this project",
        "Yes, and switch to auto mode auto mode handles these prompts for you", "No")]
if kind == "async-draft":
    question["replyViaMessage"] = True
    question["fields"] = [{"id": "note", "title": "Your note?", "detail": "", "kind": "text",
                            "options": [], "required": True, "allowsOther": True}]
with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as peer:
    peer.settimeout(10)
    peer.connect(str(root / "rota.sock"))
    peer.sendall((json.dumps({"id": 1, "method": "questions.create",
                             "params": {"session": session, "question": question}}) + "\n").encode())
    reply = json.loads(peer.makefile("r").readline())
    assert "error" not in reply, reply
PYTHON
}

check_mixed_questions() {
    local appearance="$1" routine="$2" session stopped=0
    cp scripts/fixtures/question-stream.py "$WORK/question-stream"
    chmod 700 "$WORK/question-stream"
    defaults write "$DOMAIN" executables -dict claude "$WORK/question-stream"
    defaults write "$DOMAIN" claudeInteractive -bool false
    launch "$appearance"
    "$APP/Contents/Helpers/rota" update "$routine" --harness claude --prompt "Synthetic initial message" >/dev/null
    "$DRIVER" menu "Run Now"
    wait_text "Received: Synthetic initial message"
    session="$("$APP/Contents/Helpers/rota" sessions "$routine" --json \
        | python3 -c 'import json,sys; print(next(r["session"] for r in json.load(sys.stdin) if r["running"]))')"
    inject_question "$session" async-draft
    wait_exists questionField-note
    "$DRIVER" set questionField-note "Keep this answer"
    if [[ "$PHASE" != renders ]]; then
        "$DRIVER" set composer "Separate message"
        "$DRIVER" press send
        wait_text "Received: Separate message"
        wait_value composer "" || fail "ordinary send clears only the ordinary editor"
    fi
    "$DRIVER" set composer "Keep this ordinary draft"
    if [[ "$PHASE" == renders ]]; then
        # Read the committed binding after ending field editing, rather than the live field editor's AX value.
        "$DRIVER" focus questionField-note
    fi
    wait_value questionField-note "Keep this answer" || fail "the answer was entered separately"
    wait_value composer "Keep this ordinary draft" || fail "the ordinary draft was entered"
    inject_question "$session" blocking
    wait_value questionTitle "Blocking approval" || fail "blocking request takes priority"
    check "$DRIVER" visible composer
    check "$DRIVER" exists composerBlockingNote
    if [[ "$PHASE" != renders ]]; then
        "$DRIVER" focus composer
        "$DRIVER" key return
        wait_value composer "Keep this ordinary draft" || fail "blocking input keeps the ordinary draft"
    fi
    "$DRIVER" reveal cancelQuestion
    capture "UI check $appearance" "$appearance-mixed-blocking-question" 520
    "$DRIVER" press cancelQuestion
    wait_value questionTitle "Async note" || fail "async question returns after the RPC answer"
    wait_value questionField-note "Keep this answer" || fail "the answer draft survives interruption"
    wait_value composer "Keep this ordinary draft" || fail "the ordinary draft survives interruption"
    [[ "$("$DRIVER" text-count 'Received: Keep this ordinary draft')" == 0 ]] \
        || fail "unblocking must not automatically send the ordinary draft"
    capture "UI check $appearance" "$appearance-mixed-restored-draft" 520
    inject_question "$session" terminal-dialog
    wait_value questionTitle "Claude needs your permission" || fail "a terminal dialog reaches the chat"
    capture "UI check $appearance" "$appearance-terminal-dialog-question" 520
    "$DRIVER" press cancelQuestion
    wait_value questionTitle "Async note" || fail "async question returns after the dialog is canceled"
    if [[ "$PHASE" != renders ]]; then
        "$DRIVER" reveal answerQuestion-accept
        "$DRIVER" press answerQuestion-accept
        wait_value composer "Keep this ordinary draft" || fail "answering must preserve the ordinary draft"
        [[ "$("$DRIVER" text-count 'Received: Keep this ordinary draft')" == 0 ]] \
            || fail "answering must not automatically send the ordinary draft"
        "$DRIVER" focus composer
        "$DRIVER" key return
        wait_text "Received: Keep this ordinary draft"
        wait_value composer "" || fail "ordinary Return sends only after an explicit send"
    fi
    "$APP/Contents/Helpers/rota" stop "$routine" >/dev/null
    for _ in {1..60}; do
        if [[ "$(session_value "$routine" cancelled)" == True* ]]; then stopped=1; break; fi
        sleep 0.2
    done
    [[ "$stopped" == 1 ]] || fail "the synthetic shell session stopped"
    quit_rota
}

# Settings, with each agent's installed copies and versions; the light pass
# shows the terminal picker on its default, which names the macOS default terminal.
check_settings() {
    local appearance="$1" zoom tab main_title width_before
    [[ "$appearance" == light ]] && { defaults delete "$DOMAIN" terminalApp >/dev/null 2>&1 || true; }
    open_rota --env "ROTA_APPEARANCE=$appearance" --env ROTA_OPEN_SETTINGS=general
    sleep 8
    # Settings is a mode of the main window: its sidebar lists the sections,
    # so the sidebar toggle is dimmed while it shows.
    check wait_exists settingsSidebar
    [[ "$("$DRIVER" enabled toggleSidebar)" == false ]] && pass "sidebar toggle dimmed in Settings" \
        || fail "sidebar toggle dimmed in Settings"
    for zoom in "" -zoom; do
        for tab in General Chat Agents; do
            [[ "$tab" == General && -z "$zoom" ]] || { "$DRIVER" select "$tab"; sleep 2; }
            if [[ "$tab" == Chat ]]; then
                check "$DRIVER" aligned 'Text scale' chatTextScale
                check "$DRIVER" aligned 'Text scale' chatTextScaleValue
                if [[ -z "$zoom" ]]; then
                    # A removed default reply comes back with Restore Default Replies, and only then.
                    if "$DRIVER" exists restoreQuickReplies; then fail 'all default replies present'; fi
                    "$DRIVER" press removeQuickReply
                    check wait_exists restoreQuickReplies
                    "$DRIVER" press restoreQuickReplies
                    sleep 1
                    if "$DRIVER" exists restoreQuickReplies; then fail 'restore adds the removed reply'; fi
                    pass 'quick replies remove and restore'
                fi
                "$DRIVER" scroll-wheel Chat -3000 pixel
                check wait_visible addQuickReply
                capture "$tab" "$appearance-settings-chat-replies$zoom"
                "$DRIVER" scroll-wheel Chat 3000 pixel
            fi
            if [[ "$tab" == General ]]; then
                "$DRIVER" scroll-wheel General -3000 pixel
                check wait_visible 'Check for Updates…'
            fi
            if [[ "$tab" == Agents ]]; then
                check_agents_scrolling
            fi
            capture "$tab" "$appearance-settings-$(echo "$tab" | tr A-Z a-z)$zoom"
        done
        # The second pass repeats every section at 150%.
        [[ -z "$zoom" ]] && { for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done; sleep 1; }
    done
    "$DRIVER" key command-zero
    # Escape leaves Settings for the sessions even from a form control;
    # Command-comma returns to the last section.
    "$DRIVER" select General; sleep 1
    check "$DRIVER" focus interfaceScale
    "$DRIVER" key escape
    check wait_exists routineSidebar
    "$DRIVER" key command-comma
    check wait_exists settingsSidebar
    # The window takes the last section's title.
    check "$DRIVER" bounds General
    "$DRIVER" press settingsBack
    check wait_exists routineSidebar
    # Settings at the foot of the sidebar opens the same mode.
    "$DRIVER" press sidebarSettings
    check wait_exists settingsSidebar
    "$DRIVER" press settingsBack
    check wait_exists routineSidebar
    # Showing the sidebar again takes room from the detail instead of widening the window.
    main_title="$("$DRIVER" value mainWindowTitle)"
    width_before="$("$DRIVER" bounds "$main_title" | awk '{print $3}')"
    "$DRIVER" press toggleSidebar; sleep 1
    "$DRIVER" press toggleSidebar; sleep 1.5
    [[ "$("$DRIVER" bounds "$main_title" | awk '{print $3}')" == "$width_before" ]] \
        && pass "showing the sidebar keeps the window width" || fail "showing the sidebar keeps the window width"
}

focus_session_filter() {
    "$DRIVER" focus routineSidebar
    "$DRIVER" key shift-tab
}

wait_focused() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        "$DRIVER" focused "$1" && return 0
        sleep 0.2
    done
    return 1
}

# Return writes to the selected session, Escape returns to the list, Page keys and
# Space read the transcript beside it, and Delete asks before removing a session.
check_keyboard_session_keys() {
    "$DRIVER" choose sessionFilter 'All Sessions'
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_alpha"
    "$DRIVER" focus routineSidebar
    check wait_exists quickReply-1
    "$DRIVER" key return
    # SwiftUI reports the focused editor without the field's identifier: type into it instead.
    "$DRIVER" key z
    check wait_value composer z
    "$DRIVER" key escape
    check wait_focused routineSidebar
    "$DRIVER" set composer ''
    "$DRIVER" focus routineSidebar
    "$DRIVER" key down
    check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_long"
    "$DRIVER" focus routineSidebar
    wait_text 'Long keyboard paragraph 80.'
    if "$DRIVER" exists scrollToLatest; then fail 'long transcript opens at its end'; fi
    "$DRIVER" key page-up
    check wait_exists scrollToLatest
    check wait_focused routineSidebar
    capture 'Keyboard conversations' "$appearance-keyboard-page-up"
    "$DRIVER" key shift-space
    check wait_exists scrollToLatest
    for _ in {1..20}; do
        "$DRIVER" exists scrollToLatest || break
        "$DRIVER" key space
        sleep 0.2
    done
    if "$DRIVER" exists scrollToLatest; then fail 'Space pages to the end and follows it'; fi
    "$DRIVER" key page-down
    check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_long"
    "$DRIVER" key delete
    check wait_exists confirmDeleteSession
    capture 'Keyboard conversations' "$appearance-keyboard-delete"
    "$DRIVER" key escape
    wait_gone confirmDeleteSession || fail 'Escape cancels Delete Session'
    check "$DRIVER" exists "sidebarPreview-$keyboard_long"
    # Rows follow their preview: a one-line excerpt sits on its captions and makes a shorter row than
    # a two-line one. Measured at 100%, since the short excerpt wraps when zoomed.
    # SidebarRowTilingTests covers the table misplacing rows, which cannot be provoked from here.
    "$DRIVER" key command-zero
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_alpha"
    read -r _ short_y _ short_h < <("$DRIVER" bounds "sidebarPreview-$keyboard_alpha")
    read -r _ short_caption_y _ caption < <("$DRIVER" bounds "sessionHarness-$keyboard_alpha")
    read -r _ beta_y _ _ < <("$DRIVER" bounds "sidebarPreview-$keyboard_beta")
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_epsilon"
    sleep 1
    read -r _ grown_y _ grown_h < <("$DRIVER" bounds "sidebarPreview-$keyboard_delta")
    read -r _ grown_caption_y _ _ < <("$DRIVER" bounds "sessionHarness-$keyboard_delta")
    read -r _ epsilon_y _ _ < <("$DRIVER" bounds "sidebarPreview-$keyboard_epsilon")
    awk -v py="$short_y" -v p="$short_h" -v cy="$short_caption_y" -v c="$caption" \
        'BEGIN { exit !(c > 0 && cy - (py + p) < 1.6 * c) }' \
        && pass 'sidebar preview sits on its captions' \
        || fail "sidebar preview sits on its captions (preview $short_y+$short_h, caption $short_caption_y+$caption)"
    awk -v gh="$grown_h" -v gc="$grown_caption_y" -v ey="$epsilon_y" -v c="$caption" \
        'BEGIN { exit !(c > 0 && gh > 1.6 * c && gc + c <= ey) }' \
        && pass 'a two-line sidebar preview stays inside its row' \
        || fail "a two-line sidebar preview stays inside its row (preview $grown_h, caption $grown_caption_y, next $epsilon_y)"
    awk -v sy="$short_y" -v sh="$short_h" -v by="$beta_y" -v gy="$grown_y" -v ey="$epsilon_y" -v c="$caption" \
        'BEGIN { exit !(c > 0 && sh < 1.6 * c && by - sy < ey - gy) }' \
        && pass 'a one-line sidebar row is shorter than a two-line one' \
        || fail "a one-line sidebar row is shorter than a two-line one (rows $short_y, $beta_y; $grown_y, $epsilon_y)"
    for _ in 1 2 3; do "$DRIVER" key command-plus; done
    "$DRIVER" select-in routineSidebar 'routineHarness-keyboard-running'
    "$DRIVER" focus routineSidebar
    "$DRIVER" key delete
    check wait_exists confirmDeleteRoutine
    "$DRIVER" key escape
    wait_gone confirmDeleteRoutine || fail 'Escape cancels Delete Routine'
    check "$DRIVER" exists 'routineHarness-keyboard-running'
    # The Session menu's shortcuts act on the open session wherever focus is.
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_long"
    check wait_exists loadEarlierMessages
    "$DRIVER" focus routineSidebar
    "$DRIVER" key shift-command-e
    wait_text 'Long keyboard paragraph 1.'
    "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_beta"
    check wait_exists dismissAttention
    "$DRIVER" focus composer
    "$DRIVER" key shift-command-d
    wait_gone dismissAttention || fail 'Shift-Command-D dismisses the attention mark'
    # Mark as Unread holds while the session stays open; the same key marks it read again.
    "$DRIVER" key shift-command-u
    wait_unread "$keyboard_beta" True
    sleep 2
    [[ "$(session_unread "$keyboard_beta")" == True ]] || fail 'an open session marked unread stays unread'
    pass 'Shift-Command-U marks the open session unread'
    "$DRIVER" key shift-command-u
    wait_unread "$keyboard_beta" False
    # Pin Session moves the open session under Pinned and keeps it open; the same key returns it.
    if "$DRIVER" exists Pinned; then fail 'nothing is pinned at first'; fi
    "$DRIVER" key shift-command-p
    check wait_exists Pinned
    check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
    capture 'Keyboard conversations' "$appearance-pinned-session"
    "$DRIVER" key shift-command-p
    wait_gone Pinned || fail 'Shift-Command-P unpins the session'
    "$DRIVER" key shift-command-r
    check wait_selected 'routineHarness-keyboard-conversations'
}

session_unread() {
    "$APP/Contents/Helpers/rota" session keyboard-conversations --session "$1" --json \
        | python3 -c 'import json,sys; print(json.load(sys.stdin)["unread"])'
}

wait_unread() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        [[ "$(session_unread "$1")" == "$2" ]] && return 0
        sleep 0.2
    done
    fail "session $1 unread is $2"
}

wait_selected() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        "$DRIVER" selected-in routineSidebar "$1" && return 0
        sleep 0.2
    done
    return 1
}

# The menu bar panel walks its routines like a menu: Up and Down, Command-R and
# Command-. on the highlighted row, Return to open its latest session.
check_keyboard_panel() {
    local panel_id
    open_rota --env "ROTA_APPEARANCE=$1" --env ROTA_OPEN_PANEL=1
    check wait_exists 'Keyboard running'
    "$DRIVER" key down
    "$DRIVER" key down
    "$DRIVER" key down
    "$DRIVER" key command-r
    for _ in {1..40}; do
        [[ "$(session_value keyboard-running running)" == True* ]] && break
        sleep 0.2
    done
    [[ "$(session_value keyboard-running running)" == True* ]] || fail 'Command-R runs the highlighted routine'
    panel_id="$("$DRIVER" wid "")"
    screencapture -x -o -l "$panel_id" "$OUT/$1-keyboard-panel.png" && pass "captured $1-keyboard-panel"
    "$DRIVER" key command-period
    for _ in {1..40}; do
        [[ "$(session_value keyboard-running cancelled)" == True* ]] && break
        sleep 0.2
    done
    [[ "$(session_value keyboard-running cancelled)" == True* ]] || fail 'Command-. stops the highlighted routine'
    "$DRIVER" key up
    "$DRIVER" key return
    check wait_exists routineSidebar
    check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
    quit_rota
}

check_session_filter_union() {
    "$DRIVER" choose sessionFilter 'All Sessions'
    "$DRIVER" choose sessionFilter Failed
    "$DRIVER" choose sessionFilter 'Needs Attention' 'Needs Attention, Failed'
    check wait_value sessionFilter 'Needs Attention, Failed'
    check "$DRIVER" exists "sidebarPreview-$keyboard_beta"
    check "$DRIVER" exists "sidebarPreview-$keyboard_gamma"
    if "$DRIVER" exists "sidebarPreview-$keyboard_alpha"; then fail 'combined filters hide other sessions'; fi
    capture 'Keyboard conversations' "$appearance-combined-filters-$zoom"
    "$DRIVER" choose sessionFilter Running 'Running, Needs Attention, Failed'
    "$DRIVER" choose sessionFilter Unread 'Running, Needs Attention, Unread, Failed'
    capture 'Keyboard conversations' "$appearance-all-filter-tokens-$zoom"
    "$DRIVER" choose sessionFilter Running 'Needs Attention, Unread, Failed'
    "$DRIVER" choose sessionFilter Unread 'Needs Attention, Failed'
    "$DRIVER" press clearSessionFilter-failed
    check wait_value sessionFilter 'Needs Attention'
    if "$DRIVER" exists "sidebarPreview-$keyboard_gamma"; then fail 'removed category hides failed sessions'; fi
    "$DRIVER" choose sessionFilter 'All Sessions'
}

# Edit > Find Routine narrows the sidebar's routines by name; Return opens the first match.
check_routine_search() {
    "$DRIVER" focus routineSidebar
    "$DRIVER" key command-f
    wait_focused routineSearch || fail 'Command-F focuses the routine search'
    render_routine_search
    "$DRIVER" set routineSearch 'no such routine'
    check wait_exists routineSearchEmpty
    "$DRIVER" set routineSearch conv
    "$DRIVER" focus routineSearch
    "$DRIVER" key return
    check wait_selected routineHarness-keyboard-conversations
    wait_focused routineSidebar || fail 'Return moves from the routine search to the list'
    "$DRIVER" focus routineSearch
    "$DRIVER" key escape
    check wait_value routineSearch ''
    check wait_exists routineHarness-keyboard-running
}

render_routine_search() {
    "$DRIVER" set routineSearch RUNNING
    check wait_exists routineHarness-keyboard-running
    if "$DRIVER" exists routineHarness-keyboard-conversations; then fail 'search hides routines that do not match'; fi
    capture 'Keyboard conversations' "$appearance-routine-search-$zoom"
    "$DRIVER" set routineSearch ''
}

render_session_filter_union() {
    "$DRIVER" choose sessionFilter 'All Sessions'
    "$DRIVER" choose sessionFilter Failed
    "$DRIVER" choose sessionFilter 'Needs Attention' 'Needs Attention, Failed'
    capture 'Keyboard conversations' "$appearance-combined-filters-$zoom"
    "$DRIVER" choose sessionFilter Running 'Running, Needs Attention, Failed'
    "$DRIVER" choose sessionFilter Unread 'Running, Needs Attention, Unread, Failed'
    capture 'Keyboard conversations' "$appearance-all-filter-tokens-$zoom"
    "$DRIVER" choose sessionFilter 'All Sessions'
}

if [[ "$LIVE" == --filters-only ]]; then
    for appearance in "${APPEARANCES[@]}"; do
        python3 scripts/fixtures/keyboard-navigation.py "$SUPPORT" "$WORK/project"
        read -r keyboard_alpha keyboard_beta keyboard_gamma < <(
            python3 - "$SUPPORT/keyboard-ids.json" <<'PYTHON_IDS'
import json
import sys
ids = json.load(open(sys.argv[1]))
print(*(ids[name] for name in ("alpha", "beta", "gamma")))
PYTHON_IDS
        )
        launch "$appearance"
        "$DRIVER" window 'Keyboard conversations' 820 600
        "$DRIVER" key command-zero
        for zoom in "${SCALES[@]}"; do
            "$DRIVER" key command-zero
            if [[ "$zoom" == zoom ]]; then
                for _ in 1 2 3; do "$DRIVER" key command-plus; done
            fi
            check wait_visible sessionFilter
            if [[ "$PHASE" == renders ]]; then
                render_session_filter_union
                render_routine_search
                continue
            fi
            check_session_filter_union
            check_routine_search
            "$DRIVER" choose sessionFilter 'Needs Attention'
            focus_session_filter
            "$DRIVER" choose sessionFilter 'Needs Attention' 'All Sessions'
            check wait_value sessionFilter 'All Sessions'
            focus_session_filter
            "$DRIVER" key right
            check wait_value sessionFilter Running
            "$DRIVER" key down
            check wait_value sessionFilter 'Needs Attention'
            "$DRIVER" choose sessionFilter 'All Sessions'
        done
        quit_rota
    done
    pass "session filters: $PHASE, $APPEARANCE, $SCALE"
    exit 0
fi

if [[ "$LIVE" == --calendar-only ]]; then
    for appearance in "${APPEARANCES[@]}"; do
        rm -rf "$SUPPORT"
        python3 scripts/fixtures/schedule-calendar.py "$SUPPORT" "$WORK/project"
        read -r calendar_review_id calendar_once_epoch calendar_skip_id < "$SUPPORT/calendar-ids.txt"
        defaults delete "$DOMAIN" calendarShowPaused >/dev/null 2>&1 || true
        launch "$appearance"
        # The Schedule is a toolbar action, not a sidebar row.
        "$DRIVER" press scheduleButton
        check wait_exists scheduleView
        "$DRIVER" window Schedule 820 600
        for zoom in "${SCALES[@]}"; do
            "$DRIVER" key command-zero
            if [[ "$zoom" == zoom ]]; then
                for _ in 1 2 3; do "$DRIVER" key command-plus; done
            fi
            "$DRIVER" press scheduleToday
            check wait_exists scheduleWeekStrip
            check wait_exists scheduleList
            # Past runs stay in Sessions; only the skipped slot appears here.
            check wait_exists "scheduleEntry-record:$calendar_skip_id"
            if "$DRIVER" exists "scheduleEntry-record:$calendar_review_id"; then
                fail 'finished sessions stay out of the Schedule'
            fi
            capture Schedule "$appearance-schedule-$zoom"

            if [[ "$PHASE" != renders ]]; then
                "$DRIVER" menu 'Show Paused Routines'
                capture Schedule "$appearance-schedule-paused-$zoom"
                "$DRIVER" menu 'Show Paused Routines'

                title="$("$DRIVER" value schedulePeriodTitle)"
                "$DRIVER" press scheduleNext
                [[ "$("$DRIVER" value schedulePeriodTitle)" != "$title" ]] || fail 'Next Week moves the days'
                "$DRIVER" press schedulePrevious
                "$DRIVER" press scheduleToday
                check wait_value schedulePeriodTitle "$title"

                "$DRIVER" reveal "scheduleEntry-slot:calendar-once:$calendar_once_epoch" || true
                "$DRIVER" press "scheduleEntry-slot:calendar-once:$calendar_once_epoch"
                check wait_exists editRoutine

                # The toolbar button and Escape take the Schedule away and return to the routine.
                "$DRIVER" press scheduleButton
                check wait_exists scheduleView
                "$DRIVER" key escape
                check wait_exists editRoutine
                "$DRIVER" menu 'Show Schedule'
                check wait_exists scheduleView
                "$DRIVER" press scheduleButton
                check wait_exists editRoutine
                "$DRIVER" press scheduleButton
                check wait_exists scheduleView
            fi
        done
        quit_rota
    done
    pass "schedule: $PHASE, $APPEARANCE, $SCALE"
    exit 0
fi

if [[ "$LIVE" == --keyboard-only ]]; then
    for appearance in light dark; do
        python3 scripts/fixtures/keyboard-navigation.py "$SUPPORT" "$WORK/project"
        read -r keyboard_alpha keyboard_beta keyboard_gamma keyboard_delta keyboard_epsilon keyboard_oldest \
            keyboard_long < <(
            python3 - "$SUPPORT/keyboard-ids.json" <<'PYTHON'
import json
import sys
ids = json.load(open(sys.argv[1]))
print(*(ids[name] for name in ("alpha", "beta", "gamma", "delta", "epsilon", "oldest", "long")))
PYTHON
        )
        launch "$appearance"
        "$DRIVER" window 'Keyboard conversations' 820 600
        "$DRIVER" key command-zero
        for zoom in normal zoom; do
            if [[ "$zoom" == zoom ]]; then
                for _ in 1 2 3; do "$DRIVER" key command-plus; done
            fi
            check_session_filter_union
            "$DRIVER" choose sessionFilter Running
            capture Rota "$appearance-filter-menu-empty-$zoom"
            "$DRIVER" key down
            check wait_value sessionFilter Running
            "$DRIVER" choose sessionFilter 'All Sessions'
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
            "$DRIVER" select-in routineSidebar "sidebarPreview-$keyboard_alpha"
            "$DRIVER" set composer $'First line\nLast Z'
            "$DRIVER" focus composer
            "$DRIVER" key command-down
            "$DRIVER" key shift-left
            [[ "$("$DRIVER" selected-text composer)" == Z ]] || fail 'composer arrows select text'
            for direction in left right up down; do "$DRIVER" key "$direction"; done
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
            "$DRIVER" focus routineSidebar
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_gamma"
            check "$DRIVER" visible "sidebarPreview-$keyboard_gamma"
            "$DRIVER" key up
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
            "$DRIVER" key up
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
            check wait_value composer $'First line\nLast Z'
            "$DRIVER" key up
            check "$DRIVER" selected-in routineSidebar 'routineHarness-keyboard-running'
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
            capture 'Keyboard conversations' "$appearance-keyboard-all-$zoom"
            # Sessions and the day titles are list rows; they still start on the Routines header's edge.
            # At 150% the list can start scrolled past Routines, which then leaves the AX tree.
            "$DRIVER" scroll-wheel routineSidebar 3000 pixel
            check "$DRIVER" leading Routines Sessions
            check "$DRIVER" leading Routines Today
            # Shift-Tab returns to the filter; Tab returns to the list.
            "$DRIVER" key shift-tab
            "$DRIVER" key right
            check wait_value sessionFilter Running
            check wait_exists resetSessionFilter
            capture Rota "$appearance-keyboard-empty-$zoom"
            "$DRIVER" key down
            check wait_value sessionFilter 'Needs Attention'
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_beta"
            if "$DRIVER" exists "sidebarPreview-$keyboard_alpha"; then fail 'filter hides nonmatching sessions'; fi
            capture 'Keyboard conversations' "$appearance-keyboard-attention-$zoom"
            check wait_exists clearSessionFilter-needsAttention
            "$DRIVER" press clearSessionFilter-needsAttention
            check wait_value sessionFilter 'All Sessions'
            "$DRIVER" choose sessionFilter 'Needs Attention'
            focus_session_filter
            "$DRIVER" choose sessionFilter 'Needs Attention' 'All Sessions'
            check wait_value sessionFilter 'All Sessions'
            "$DRIVER" choose sessionFilter 'Needs Attention'
            capture 'Keyboard conversations' "$appearance-filter-menu-repeat-$zoom"
            focus_session_filter
            "$DRIVER" key down
            check wait_value sessionFilter Unread
            if [[ "$zoom" == normal ]]; then
                check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_delta"
                sleep 2
                check wait_value sessionFilter Unread
                check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_delta"
                "$DRIVER" key tab
                "$DRIVER" key down
                check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_epsilon"
                sleep 2
                "$DRIVER" key command-comma
                check wait_exists settingsSidebar
                "$DRIVER" press settingsBack
                check wait_value sessionFilter Unread
                check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_epsilon"
                focus_session_filter
            else
                check wait_exists resetSessionFilter
            fi
            "$DRIVER" key down
            check wait_value sessionFilter Failed
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_gamma"
            "$DRIVER" key down
            check wait_value sessionFilter Completed
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
            "$DRIVER" key right
            check wait_value sessionFilter Completed
            "$DRIVER" key tab
            "$DRIVER" key up
            check "$DRIVER" selected-in routineSidebar 'routineHarness-keyboard-running'
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_alpha"
            "$DRIVER" key down
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_delta"
            "$DRIVER" choose sessionFilter 'All Sessions'
            "$DRIVER" focus routineSidebar
            for _ in {1..30}; do "$DRIVER" key down; done
            check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_oldest"
            check wait_visible "sidebarPreview-$keyboard_oldest"
            if "$DRIVER" visible sessionFilter; then fail 'history scrolls filter out of view'; fi
            "$DRIVER" key shift-tab
            check wait_visible sessionFilter
            capture 'Keyboard conversations' "$appearance-keyboard-history-$zoom"
            "$DRIVER" key right
            check wait_value sessionFilter Running
        done
        check_keyboard_session_keys
        "$DRIVER" choose sessionFilter Running
        "$APP/Contents/Helpers/rota" run keyboard-running >/dev/null
        for _ in {1..40}; do
            [[ "$(session_value keyboard-running running)" == True* ]] && break
            sleep 0.2
        done
        keyboard_running="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[0]["id"])' \
            "$SUPPORT/runs/keyboard-running.json")"
        check wait_exists "sidebarPreview-$keyboard_running"
        focus_session_filter
        "$DRIVER" key left
        "$DRIVER" key right
        check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_running"
        "$APP/Contents/Helpers/rota" stop keyboard-running >/dev/null
        for _ in {1..40}; do
            [[ "$(session_value keyboard-running cancelled)" == True* ]] && break
            sleep 0.2
        done
        check wait_value sessionFilter Running
        check "$DRIVER" selected-in routineSidebar "sidebarPreview-$keyboard_running"
        "$DRIVER" choose sessionFilter 'All Sessions'
        "$DRIVER" key command-zero
        quit_rota
        check_keyboard_panel "$appearance"
    done
    pass 'session and filter keyboard navigation in both appearances and zoom levels'
    exit 0
fi

if [[ "$LIVE" == --paint-only ]]; then
    swiftc -O scripts/check-transcript-paint.swift -o "$WORK/check-paint"
    for appearance in light dark; do
        python3 scripts/fixtures/transcript-paint.py "$SUPPORT" "$WORK/project"
        # Restore the minimum frame before launch, so no AX resize can materialize missing rows.
        defaults write "$DOMAIN" 'NSWindow Frame RotaMain' -string '0 0 820 600 0 0 1470 956 '
        open_rota --env "ROTA_APPEARANCE=$appearance"
        app_pid=""
        for _ in {1..40}; do
            app_pid="$(pgrep -f "^$APP/Contents/MacOS/Rota$" || true)"
            [[ -n "$app_pid" ]] && break
            sleep 0.1
        done
        [[ -n "$app_pid" ]] || fail "paint check app did not launch"
        # Reopen the accessory app to show its main window; no AX queries before check-paint.
        open_rota
        "$WORK/check-paint" "$app_pid" "$OUT/$appearance-transcript-first-paint.png"
        pass "transcript painted before AX or scroll input in $appearance"
        capture 'Transcript paint check' "$appearance-transcript-layout"
        quit_rota
    done
    exit 0
fi

if [[ "$LIVE" == --switch-only ]]; then
    swiftc -O scripts/check-transcript-paint.swift -o "$WORK/check-paint"
    for appearance in light dark; do
        for geometry in '1.1 1470 834' '1.0 820 600'; do
            read -r scale width height <<< "$geometry"
            python3 scripts/fixtures/transcript-switch.py "$SUPPORT" "$WORK/project"
            defaults write "$DOMAIN" interfaceScale -float "$scale"
            defaults write "$DOMAIN" 'NSWindow Frame RotaMain' -string "0 89 $width $height 0 0 1470 956 "
            launch "$appearance"
            app_pid="$(pgrep -f "^$APP/Contents/MacOS/Rota$")"
            # Restrict AX to the sidebar. Neither transcript may be queried,
            # resized or scrolled before the destination's painted check.
            for ((cycle = 0; cycle < 12; cycle++)); do
                for session in beta gamma alpha; do
                    open "$APP"
                    "$DRIVER" select-in routineSidebar "Paint marker $session"
                    "$WORK/check-paint" "$app_pid" \
                        "$OUT/$appearance-switch-$scale-$cycle-$session.png" \
                        "Paint marker $session" "Paint $session" "Synthetic paragraph text"
                done
            done
            pass "36 session switches painted at scale $scale in $appearance"
            capture 'Paint alpha' "$appearance-switch-layout-$scale"
            quit_rota
            cp "$LOGS/Diagnostics/current.jsonl" "$OUT/$appearance-switch-performance-$scale.jsonl"
        done
    done
    exit 0
fi

if [[ "$LIVE" == --parallel-only ]]; then
    cp scripts/fixtures/question-stream.py "$WORK/question-stream"
    chmod 700 "$WORK/question-stream"
    defaults write "$DOMAIN" executables -dict claude "$WORK/question-stream"
    defaults write "$DOMAIN" claudeInteractive -bool false
    running_count() {
        "$APP/Contents/Helpers/rota" sessions transcript-paint --json \
            | python3 -c 'import json,sys; print(sum(row["running"] for row in json.load(sys.stdin)))'
    }
    wait_running_count() {
        local attempt
        for attempt in {1..40}; do
            [[ "$(running_count)" == "$1" ]] && return 0
            sleep 0.2
        done
        fail "expected $1 independently running sessions"
    }
    for appearance in light dark; do
        python3 scripts/fixtures/transcript-paint.py "$SUPPORT" "$WORK/project"
        old_session="$(python3 - "$SUPPORT" <<'PYTHON'
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
file = root / "routines.json"
routines = json.loads(file.read_text())
routines[0]["harness"] = "claude"
file.write_text(json.dumps(routines))
file = root / "runs/transcript-paint.json"
records = json.loads(file.read_text())
records[0]["harness"] = "claude"
file.write_text(json.dumps(records))
print(records[0]["id"].upper())
PYTHON
)"
        launch "$appearance"
        "$DRIVER" menu 'Run Now'
        wait_running_count 1
        newer_session="$("$APP/Contents/Helpers/rota" sessions transcript-paint --json \
            | python3 -c 'import json,sys; print(next(row["session"] for row in json.load(sys.stdin) if row["running"]))')"
        "$DRIVER" select "sidebarPreview-$old_session"
        wait_exists composer
        "$DRIVER" set composer 'Older conversation follow-up'
        check "$DRIVER" enabled send
        "$DRIVER" press send
        wait_text 'Received: Older conversation follow-up'
        wait_running_count 2
        old_y="$("$DRIVER" bounds "sidebarPreview-$old_session" | awk '{print $2}')"
        new_y="$("$DRIVER" bounds "sidebarPreview-$newer_session" | awk '{print $2}')"
        python3 - "$old_y" "$new_y" <<'PYORDER' || fail 'continued session must lead the sidebar'
import sys
assert float(sys.argv[1]) < float(sys.argv[2]), sys.argv[1:]
PYORDER
        capture 'Transcript paint check' "$appearance-parallel-sessions"
        "$DRIVER" press composerStop
        wait_running_count 1
        "$DRIVER" select "sidebarPreview-$newer_session"
        "$DRIVER" set composer 'Newer conversation follow-up'
        "$DRIVER" press send
        wait_text 'Received: Newer conversation follow-up'
        "$APP/Contents/Helpers/rota" stop transcript-paint >/dev/null
        wait_running_count 0
        quit_rota
    done
    pass 'parallel continuation and individual stop in both appearances'
    exit 0
fi

if [[ "$LIVE" == --settings-only ]]; then
    for appearance in light dark; do
        rm -rf "$SUPPORT"
        check_settings "$appearance"
        quit_rota
    done
    pass "Settings in both appearances"
    exit 0
fi

# Restart and discussion fixtures: one disabled routine with one finished session, and a
# synthetic Antigravity that answers at once.
seed_restart_source() {
    python3 - "$SUPPORT" "$WORK/project" "$@" <<'PYTHON'
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import sys
import uuid
root, folder, routine, name, harness, exit_code, text, extra = sys.argv[1:]
runs = Path(root) / "runs"
runs.mkdir(parents=True, exist_ok=True)
for old in runs.glob("*.json"):
    old.unlink()
log = Path(root) / "Logs" / routine / "source.log"
log.parent.mkdir(parents=True, exist_ok=True)
log.write_text(text)
now = datetime.now(timezone.utc)
stamp = lambda value: value.isoformat(timespec="seconds").replace("+00:00", "Z")
(Path(root) / "routines.json").write_text(json.dumps([{
    "id": routine, "name": name, "harness": harness, "enabled": False, "schedule": "0 15 * * *",
    "workingDirectory": folder, "prompt": "Routine task", **json.loads(extra)}]))
(runs / (routine + ".json")).write_text(json.dumps([{
    "id": str(uuid.uuid4()).upper(), "routineID": routine, "trigger": "scheduled", "harness": harness,
    "startedAt": stamp(now - timedelta(seconds=20)), "endedAt": stamp(now),
    "outcome": {"failed": {"exitCode": int(exit_code)}}, "logPath": str(log)}]))
PYTHON
}
antigravity_session_id() {
    python3 - "$SUPPORT/runs/$1.json" <<'PYTHON'
import json
import sys
from pathlib import Path
rows = json.loads(Path(sys.argv[1]).read_text()) if Path(sys.argv[1]).exists() else []
# Empty until the session is saved, so a polling caller does not trip the ERR trap.
print(next((row["id"] for row in rows if row["harness"] == "antigravity"), ""))
PYTHON
}
write_synthetic_agent() {
    cat > "$WORK/agy-restart" <<'AGENT'
#!/bin/bash
if [[ "${1:-}" == --version ]]; then echo 'agy restart fixture'; exit 0; fi
IFS= read -r request
printf '%s\n' '{"event":"init","conversation_id":"rota-ui-restart","init":{}}'
printf '%s\n' '{"event":"result","result":{"status":"SUCCESS","response":"Continued the synthetic task."}}'
AGENT
    chmod +x "$WORK/agy-restart"
    only_antigravity "$WORK/agy-restart"
}
# Every agent unavailable except Antigravity at the given path.
only_antigravity() {
    defaults write "$DOMAIN" executables -dict claude /unavailable/claude codex /unavailable/codex \
        grok /unavailable/grok antigravity "$1" pi /unavailable/pi
}

# A finished Shell session's field asks an agent about the run: the picker, the message,
# keyboard entry, the opened discussion, the link back and the state without any agent.
# Opens the menus on the path to `item`, pressing each button in turn. A press can be lost (a system
# banner over a fresh guest takes it, a capture that fits the window closes the menu), and pressing
# the button of an open menu closes it: until `item` shows, close every menu and walk the path
# again, at most three times.
open_menu() {
    local item="$1" attempt poll index
    shift
    local path=("$@" "$item")
    for attempt in 1 2 3; do
        "$DRIVER" exists "$item" && return 0
        if (( attempt > 1 )); then "$DRIVER" key escape; "$DRIVER" key escape; sleep 0.3; fi
        # A button whose next step already shows is open: pressing it again would close it.
        for ((index = 0; index < $#; index++)); do
            "$DRIVER" exists "${path[index + 1]}" && continue
            for poll in {1..15}; do "$DRIVER" exists "${path[index]}" && break; sleep 0.2; done
            "$DRIVER" press "${path[index]}" || true
        done
        for poll in {1..15}; do "$DRIVER" exists "$item" && return 0; sleep 0.2; done
    done
    fail "menu item did not appear: $item"
}

# Polls the synthetic discussion's record until `condition`, a Python expression over `new` (the
# record) and `marks` (its configurations), holds; fails with `message` after `tries` reads.
discussion_holds() {
    local tries="$1" condition="$2" message="$3" attempt
    for ((attempt = 0; attempt < tries; attempt++)); do
        python3 - "$SUPPORT/runs/discuss-check.json" "$condition" <<'PYTHON' >/dev/null 2>&1 && return 0
import json
import sys
new = next(row for row in json.load(open(sys.argv[1])) if row["harness"] == "antigravity")
marks = new.get("configurations") or []
assert eval("(" + sys.argv[2] + ")")
PYTHON
        sleep 0.3
    done
    fail "$message"
}

check_discussion() {
    local appearance="$1" discussion_id pid key
    # Each appearance starts from the agents' defaults; the choices persist by design.
    for key in discussionAgent discussionModels discussionEfforts; do
        defaults delete "$DOMAIN" "$key" >/dev/null 2>&1 || true
    done
    write_synthetic_agent
    # The synthetic agent lists the shared catalog fixture's models: Model A (Low, High; the
    # default) and Fixed, whose effort cannot be set.
    cp scripts/fixtures/antigravity-catalog.sh "$WORK/agy-catalog"
    chmod +x "$WORK/agy-catalog"
    cat > "$WORK/agy-discuss" <<AGENT
#!/bin/bash
[[ "\${1:-}" == models || ( "\${1:-}" == -p && "\${2:-}" == /* ) ]] && exec "$WORK/agy-catalog" "\$@"
exec "$WORK/agy-restart" "\$@"
AGENT
    chmod +x "$WORK/agy-discuss"
    only_antigravity "$WORK/agy-discuss"
    seed_restart_source discuss-check "Nightly backup" shell 3 \
        $'[you] ./synthetic-backup.sh\ncopied 12 files\ndisk full\n[result: failed with exit code 3 after 4 s]\n' \
        '{"prompt": "./synthetic-backup.sh"}'
    launch "$appearance"
    "$DRIVER" key command-zero
    check wait_exists discussionAgent
    if "$DRIVER" exists restartSession; then fail "a Shell session offered Restart with"; fi
    capture "Nightly backup" "$appearance-discussion-empty"
    open_menu discussWith-antigravity discussionAgent
    check "$DRIVER" exists discussionAgentSettings
    capture "Nightly backup" "$appearance-discussion-agents"
    "$DRIVER" press discussWith-antigravity
    # Model and effort are pickers of their own: Fixed has no effort to choose, Model A offers Low
    # and High. The catalog loads in the background after agent discovery, so allow it a minute.
    check wait_value discussionModel 'Model A' 300
    open_menu discussionModel-fixed discussionModel
    capture "Nightly backup" "$appearance-discussion-models"
    open_menu discussionModel-fixed discussionModel
    "$DRIVER" press discussionModel-fixed
    check wait_value discussionModel 'Fixed'
    check wait_value discussionAgent 'Antigravity'
    for _ in {1..20}; do "$DRIVER" exists discussionEffort || break; sleep 0.2; done
    if "$DRIVER" exists discussionEffort; then fail "a fixed-effort model offers an effort picker"; fi
    open_menu discussionModel-model-a discussionModel
    "$DRIVER" press discussionModel-model-a
    check wait_value discussionModel 'Model A'
    # Choosing the effort leaves the model as it is.
    open_menu discussionEffort-low discussionEffort
    capture "Nightly backup" "$appearance-discussion-efforts"
    open_menu discussionEffort-low discussionEffort
    "$DRIVER" press discussionEffort-low
    check wait_value discussionEffort 'Low'
    check wait_value discussionModel 'Model A'
    # The Session menu's keyboard route to the picker.
    "$DRIVER" menu "Ask Agent About Run"
    "$DRIVER" key escape
    # Return in the session list writes into the field; Escape returns to the list.
    "$DRIVER" select-in routineSidebar "copied 12 files"
    "$DRIVER" focus routineSidebar
    "$DRIVER" key return
    "$DRIVER" key z
    check wait_value composer z
    "$DRIVER" key escape
    check wait_focused routineSidebar
    "$DRIVER" set composer 'Why is the disk full? Fix the script if it needs it.'
    "$DRIVER" focus composer
    capture "Nightly backup" "$appearance-discussion-typed"
    for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done
    capture "Nightly backup" "$appearance-discussion-typed-zoom"
    "$DRIVER" key command-zero
    "$DRIVER" focus composer
    "$DRIVER" key return
    discussion_id=""
    for _ in {1..50}; do
        discussion_id="$(antigravity_session_id discuss-check)"
        [[ -n "$discussion_id" ]] && break
        sleep 0.2
    done
    [[ -n "$discussion_id" ]] || fail "Return started a discussion"
    check wait_value "sidebarPreview-$discussion_id" 'Continued the synthetic task.'
    discussion_holds 1 'new.get("model") == "model-a" and new.get("effort") == "low"' \
        "the discussion runs on the chosen model and effort"
    check wait_exists discussedSession
    check wait_exists attachment-run-context.md
    capture "Nightly backup" "$appearance-discussion-session"
    for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done
    capture "Nightly backup" "$appearance-discussion-session-zoom"
    "$DRIVER" key command-zero
    # Between runs the footer picks the next message's model; each answer keeps its own label.
    open_menu composerModel-fixed composerModel
    capture "Nightly backup" "$appearance-session-models"
    open_menu composerModel-fixed composerModel
    "$DRIVER" press composerModel-fixed
    "$DRIVER" set composer 'And on the fixed model?'
    "$DRIVER" focus composer
    "$DRIVER" key return
    discussion_holds 100 '"succeeded" in new["outcome"] and new.get("model") == "fixed" and len(marks) == 2
        and marks[1]["model"].startswith("fixed") and not marks[0]["model"].startswith("fixed")' \
        "the continued run's model is kept beside the first one's"
    capture "Nightly backup" "$appearance-session-switched"
    # The discussion leads back to its Shell run.
    "$DRIVER" press discussedSession
    check wait_exists "shellDiscussion-$discussion_id"
    check wait_value composer ''
    capture "Nightly backup" "$appearance-discussion-linked"
    pid="$(pgrep -f "^$APP/Contents/MacOS/Rota$" | head -1)"
    uv run -q "$AUDIT" geometry --pid "$pid" --state "$appearance-discussion-linked" \
        > "$OUT/$appearance-discussion-linked.json" || true
    "$DRIVER" press "shellDiscussion-$discussion_id"
    check wait_value "sidebarPreview-$discussion_id" 'Continued the synthetic task.'
    quit_rota
    only_antigravity /unavailable/agy
    # The newest session, the discussion, opens at launch.
    launch "$appearance"
    "$DRIVER" select "copied 12 files"
    check wait_exists discussionAgent
    capture "Nightly backup" "$appearance-discussion-no-agent"
    quit_rota
}

if [[ "$LIVE" == --discussion-only ]]; then
    for appearance in "${APPEARANCES[@]}"; do check_discussion "$appearance"; done
    pass "Shell discussion in both appearances"
    exit 0
fi

if [[ "$LIVE" == --restart-only ]]; then
    write_synthetic_agent
    for appearance in "${APPEARANCES[@]}"; do
        quit_rota
        seed_restart_source restart-check "Session restart check" claude 1 \
            $'[you] Complete the synthetic task.\nStep one is finished.\n[error] You\'ve hit your weekly limit · resets 10pm (America/Los_Angeles)\n' \
            '{"model": "source-only-model", "effort": "high"}'
        launch "$appearance"
        "$DRIVER" key command-zero
        check wait_exists sessionUsageLimit
        check "$DRIVER" exists restartSession
        check "$DRIVER" exists restartSessionAfterLimit
        capture "Session restart check" "$appearance-restart-limit"
        "$DRIVER" press restartSession
        check wait_exists Antigravity
        # The session's own agent is a choice too.
        check "$DRIVER" exists restartWith-claude
        capture "Session restart check" "$appearance-restart-menu"
        "$DRIVER" key escape
        "$DRIVER" press restartSessionAfterLimit
        check wait_exists Antigravity
        "$DRIVER" press Antigravity
        check wait_exists composer
        restarted_id="$(antigravity_session_id restart-check)"
        check wait_value "sidebarPreview-$restarted_id" 'Continued the synthetic task.'
        if "$DRIVER" exists sessionUsageLimit; then fail "old usage limit leaked into the new session"; fi
        python3 - "$SUPPORT" <<'PYTHON'
import json
from pathlib import Path
import sys
root = Path(sys.argv[1])
routine = json.loads((root / "routines.json").read_text())[0]
assert routine["harness"] == "claude" and routine["model"] == "source-only-model"
assert routine["effort"] == "high" and not routine["enabled"]
records = json.loads((root / "runs" / "restart-check.json").read_text())
assert len(records) == 2
new = next(row for row in records if row["harness"] == "antigravity")
assert new["trigger"] == "manual" and new.get("model") is None and new.get("effort") is None
assert "succeeded" in new["outcome"] and new["originalRequest"] == "Complete the synthetic task."
text = Path(new["logPath"]).read_text()
assert "Complete the synthetic task." in text and "Step one is finished." in text
assert any(row["harness"] == "claude" and "failed" in row["outcome"] for row in records)
PYTHON
        capture "Session restart check" "$appearance-restarted-session"
        # The fallback header must still fit at the maximum interface scale.
        for _ in 1 2 3; do "$DRIVER" key command-plus; done
        capture "Session restart check" "$appearance-restarted-session-zoom"
        "$DRIVER" key command-zero
        quit_rota
    done
    pass "cross-harness restart in both appearances"
    exit 0
fi

if [[ "$LIVE" == --harnesses-only ]]; then
    # No installed agents are needed to render this protocol-neutral presentation contract.
    defaults write "$DOMAIN" executables -dict claude /unavailable/claude codex /unavailable/codex \
        grok /unavailable/grok antigravity /unavailable/agy pi /unavailable/pi
    python3 - "$SUPPORT" "$WORK/project" <<'PYTHON'
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import sys
import uuid
root = Path(sys.argv[1])
routine = "harness-presentation"
log = root / "Logs" / routine / "synthetic.log"
log.parent.mkdir(parents=True, exist_ok=True)
reasoning = "Checked the available inputs and kept the answer separate.\n\n```text\n" + "\n".join(
    f"Inspection step {index}: preserve the disclosure header while reading the details."
    for index in range(100)) + "\n```"
answer = "The harness completed its task."
# A synthetic screenshot, created without accessing the user's files.
import struct
import zlib
image = log.with_name("tool-screenshot.png")
def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
pixels = b"".join(b"\0" + bytes((48, 128, 184) if y < 80 else (228, 236, 242)) * 400 for y in range(160))
image.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 400, 160, 8, 2, 0, 0, 0))
                  + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))
tool_output = "[Rota tool output v1]\n" + json.dumps({"parts": [
    {"kind": "image", "text": image.as_uri(), "path": "Tool screenshot"},
    {"kind": "diff", "text": "\n".join(f"+Added line {index}" for index in range(80)), "path": "example.txt"}]})
body = "[reasoning] " + reasoning + "\n" + answer + "\n"
log.write_text(body)
size = len(body.encode())
entries = [{"version": 1, "type": "header", "logSize": 0},
           {"version": 1, "type": "item", "id": 0, "kind": "reasoning", "text": reasoning, "logSize": size},
           {"version": 1, "type": "item", "id": 1, "kind": "reasoning", "text": "", "logSize": size},
           {"version": 1, "type": "item", "id": 2, "kind": "reasoning", "text": " \n\t", "logSize": size},
           {"version": 1, "type": "item", "id": 3, "kind": "tool", "text": "Inspect example.txt", "logSize": size},
           {"version": 1, "type": "item", "id": 4, "kind": "output",
            "text": tool_output, "logSize": size},
           {"version": 1, "type": "item", "id": 5, "kind": "output",
            "text": "Couldn't display tool content (audio).\naudio/wav", "logSize": size},
           {"version": 1, "type": "item", "id": 6, "kind": "output",
            "text": "Report\nreport.txt\ntext/plain\nhttps://example.com/report", "logSize": size},
           {"version": 1, "type": "item", "id": 7, "kind": "status",
            "text": "Codex requires Trusted Access for Cyber verification for this turn.",
            "nativeID": "codex/thread/turn/verification/trustedAccessForCyber", "logSize": size},
           {"version": 1, "type": "item", "id": 8, "kind": "agent", "text": answer, "logSize": size}]
log.with_name(log.name + ".chat.jsonl").write_text("".join(json.dumps(row) + "\n" for row in entries))
now = datetime.now(timezone.utc)
stamp = lambda value: value.isoformat(timespec="seconds").replace("+00:00", "Z")
(root / "routines.json").write_text(json.dumps([{
    "id": routine, "name": "Harness compatibility check", "harness": "codex", "enabled": False,
    "schedule": "0 9 * * *", "workingDirectory": sys.argv[2], "prompt": "Synthetic task"}]))
(root / "runs").mkdir(exist_ok=True)
(root / "runs" / (routine + ".json")).write_text(json.dumps([{
    "id": str(uuid.uuid4()).upper(), "routineID": routine, "trigger": "manual", "harness": "codex",
    "startedAt": stamp(now - timedelta(seconds=2)), "endedAt": stamp(now), "outcome": {"succeeded": {}},
    "logPath": str(log), "cliVersion": "fixture 1.0.0", "serverVersion": "fixture 1.0.1"}]))
legacy = "legacy-presentation"
legacy_log = log.with_name("legacy.log")
legacy_reasoning = "Preserve the reasoning header while inspecting details. " * 140
legacy_log.write_text("[you] Inspect the synthetic result.\n[reasoning] " + legacy_reasoning
                      + "\n-> Inspect example.txt\n[output] Synthetic output.\nThe legacy answer is complete.\n")
routines = json.loads((root / "routines.json").read_text())
routines.append({"id": legacy, "name": "Legacy disclosure check", "harness": "codex", "enabled": False,
                 "schedule": "0 9 * * *", "workingDirectory": sys.argv[2], "prompt": "Synthetic task"})
(root / "routines.json").write_text(json.dumps(routines))
(root / "runs" / (legacy + ".json")).write_text(json.dumps([{
    "id": "44444444-4444-4444-8444-444444444444", "routineID": legacy, "trigger": "manual", "harness": "codex",
    "startedAt": stamp(now - timedelta(days=1, seconds=2)), "endedAt": stamp(now - timedelta(days=1)),
    "outcome": {"succeeded": {}}, "logPath": str(legacy_log)}]))
PYTHON
    check_reasoning_position() {
        local before after
        before="$("$DRIVER" bounds reasoningDetails)"
        "$DRIVER" disclose reasoningDetails Expanded
        sleep 1
        after="$("$DRIVER" bounds reasoningDetails)"
        python3 - "$before" "$after" <<'PYTHON'
import sys
before, after = (list(map(float, value.split())) for value in sys.argv[1:])
assert abs(before[1] - after[1]) <= 1, f"Disclosure moved its header: {before[1]} -> {after[1]}"
PYTHON
    }
    for appearance in light dark; do
        launch "$appearance"
        "$DRIVER" key command-zero
        check wait_exists harnessCompatibilityNotice
        check wait_visible 'Codex requires Trusted Access for Cyber verification for this turn.'
        check "$DRIVER" exists Reasoning
        "$DRIVER" tree > "$WORK/reasoning-tree.txt"
        [[ "$(grep -c ' | reasoningDetails$' "$WORK/reasoning-tree.txt")" == 1 ]] || fail "empty reasoning is hidden"
        capture "Harness compatibility check" "$appearance-harness-reasoning-collapsed"
        check_reasoning_position
        check wait_visible "Checked the available inputs and kept the answer separate."
        capture "Harness compatibility check" "$appearance-harness-reasoning-expanded"
        "$DRIVER" disclose reasoningDetails Collapsed
        "$DRIVER" disclose toolCalls-3 Expanded
        "$DRIVER" reveal toolCall-4
        check wait_visible toolCall-4
        check wait_visible markdownImage
        check "$DRIVER" exists toolDiff-4-1
        capture "Harness compatibility check" "$appearance-harness-tool-output"
        "$DRIVER" reveal toolCall-5
        check wait_visible $'Couldn\'t display tool content (audio).\naudio/wav'
        "$DRIVER" reveal toolCall-6
        check wait_visible $'Report\nreport.txt\ntext/plain\nhttps://example.com/report'
        capture "Harness compatibility check" "$appearance-harness-tool-fallback"
        "$DRIVER" disclose toolDiff-4-1 Expanded
        "$DRIVER" reveal toolDiff-4-1-body
        check wait_visible toolDiff-4-1-body
        capture "Harness compatibility check" "$appearance-harness-tool-diff"
        "$DRIVER" disclose toolDiff-4-1 Collapsed
        "$DRIVER" select sidebarPreview-44444444-4444-4444-8444-444444444444
        wait_exists workToggle
        "$DRIVER" press workToggle
        wait_exists reasoningDetails
        "$DRIVER" press scrollToLatest
        check_reasoning_position
        capture "Legacy disclosure check" "$appearance-legacy-reasoning-expanded"
        "$DRIVER" disclose reasoningDetails Collapsed
        quit_rota
    done
    pass "harness presentation in both appearances"
    exit 0
fi

if [[ "$LIVE" == --questions-only || "$LIVE" == --scroll-only ]]; then
    for appearance in "${APPEARANCES[@]}"; do
        rm -rf "$SUPPORT"
        check_question_forms "$appearance" "ui-shell-$appearance"
        if [[ "$LIVE" == --questions-only ]]; then
            check_question_forms "$appearance" "ui-shell-$appearance" verification
            check_mixed_questions "$appearance" "ui-shell-$appearance"
        fi
        quit_rota
    done
    pass "question forms: $PHASE, $APPEARANCE"
    exit 0
fi

# Light must pass completely before dark is exercised. Any failed check stops the run.
for appearance in light dark; do
    # Each pass starts from no routines, so the window opens by itself as on a first launch.
    rm -rf "$SUPPORT" "$LOGS"
    # The light pass opens sessions in Terminal, the dark one in iTerm2 when it is
    # installed; the default, which follows macOS, is not covered here.
    if [[ "$appearance" == dark && "$TERMINAL_MODE" == auto && -n "$ITERM" ]]; then
        defaults write "$DOMAIN" terminalApp "$ITERM"; expected=iTerm
    else
        defaults write "$DOMAIN" terminalApp /System/Applications/Utilities/Terminal.app; expected=Terminal
    fi
    cp scripts/fixtures/antigravity-catalog.sh "$WORK/agy"
    chmod 700 "$WORK/agy"
    defaults write "$DOMAIN" executables -dict antigravity "$WORK/agy"
    launch "$appearance"
    check "$DRIVER" exists newRoutine
    check "$DRIVER" in-toolbar toggleSidebar
    check "$DRIVER" in-toolbar newRoutine
    # Zoom the existing window and measure the complete title-bar composition.
    "$DRIVER" key command-zero
    sleep 0.5
    normal_bar="$("$DRIVER" bounds mainToolbar)"
    normal_circle="$("$DRIVER" bounds toggleSidebar)"
    normal_actions="$("$DRIVER" bounds toolbarActions)"
    normal_title="$("$DRIVER" bounds mainWindowTitle)"
    normal_sidebar="$("$DRIVER" bounds routineSidebar)"
    for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done
    sleep 0.5
    large_bar="$("$DRIVER" bounds mainToolbar)"
    large_circle="$("$DRIVER" bounds toggleSidebar)"
    large_actions="$("$DRIVER" bounds toolbarActions)"
    large_title="$("$DRIVER" bounds mainWindowTitle)"
    large_sidebar="$("$DRIVER" bounds routineSidebar)"
    if python3 - "$normal_bar" "$normal_circle" "$normal_actions" "$normal_title" "$normal_sidebar" \
        "$large_bar" "$large_circle" "$large_actions" "$large_title" "$large_sidebar" <<'PYTHON'
import sys
rects = [list(map(float, value.split())) for value in sys.argv[1:]]
for factor, (bar, circle, actions, title, sidebar) in zip((1, 1.5), (rects[:5], rects[5:]), strict=True):
    assert abs(bar[3] - 52 * factor) <= 0.5, ("bar height", bar)
    assert abs(circle[2] - 36 * factor) <= 0.5, ("circle width", circle)
    assert abs(circle[3] - circle[2]) <= 0.5, ("circle aspect", circle)
    # Schedule, Import and New Routine at 28 pt each, plus 4 pt padding on each side.
    assert abs(actions[2] - 92 * factor) <= 0.5, ("capsule width", actions)
    assert abs(actions[3] - 36 * factor) <= 0.5, ("capsule height", actions)
    for item in (circle, actions, title):
        assert abs(item[1] + item[3] / 2 - bar[1] - bar[3] / 2) <= 0.75, ("vertical center", item)
    gap = circle[0] - (sidebar[0] + sidebar[2])
    assert 12 * factor <= gap <= 20 * factor, ("sidebar to toolbar gap", gap, circle, sidebar)
    assert abs(bar[0] + bar[2] - actions[0] - actions[2] - 12 * factor) <= 0.5, ("trailing margin", actions)
assert abs(rects[8][3] - rects[3][3] * 1.5) <= 1.5, "title height follows zoom"
assert abs(rects[5][1] - rects[0][1]) <= 0.5, "bar stays at the window top"
PYTHON
    then pass "toolbar proportions, alignment and original placement follow zoom"
    else fail "toolbar zoom geometry"
    fi
    [[ "$("$DRIVER" text-count Rota)" == 1 ]] && pass "one visible toolbar title" || fail "duplicate toolbar title"
    capture "Rota" "$appearance-toolbar-zoom"
    "$DRIVER" key command-zero
    sleep 0.5
    capture "Rota" "$appearance-empty"

    # The import sheet reads Claude Desktop and Codex as they are on this Mac; Cancel leaves both untouched.
    "$DRIVER" press import; sleep 4
    check "$DRIVER" exists Cancel
    capture "Rota" "$appearance-import"
    "$DRIVER" press Cancel; sleep 1

    # A routine made the way a person makes one: the New Routine sheet.
    "$DRIVER" press newRoutine; sleep 1.5
    # Add stays off with the reason beside it, by the rule the rota command and MCP refuse with,
    # worded for the field: an agent routine's id is the skill it runs.
    [[ "$("$DRIVER" value sheetProblem)" == "Enter the project skill"* ]] && pass "new sheet says what is missing" \
        || fail "new sheet says what is missing: $("$DRIVER" value sheetProblem)"
    "$DRIVER" set routineSkill "Bad Id"; sleep 0.5
    [[ "$("$DRIVER" value sheetProblem)" == *lowercase* ]] && pass "new sheet refuses a bad id" \
        || fail "new sheet refuses a bad id: $("$DRIVER" value sheetProblem)"
    "$DRIVER" set routineSkill "ui-shell-$appearance"
    "$DRIVER" set routineName "UI check $appearance"
    "$DRIVER" set routineFolder "$WORK/project"
    "$DRIVER" reveal routineRepeat
    "$DRIVER" choose routineRepeat Custom
    "$DRIVER" set routineSchedule "0 9 * * 1"
    check wait_exists routinePrompt
    "$DRIVER" set routinePrompt "echo hello from rota; while [[ ! -f finish-shell-$appearance ]]; do sleep 1; done; echo done"
    # An agent shows the model and effort its CLI lists; the list loads in the background.
    "$DRIVER" choose routineHarness Codex; sleep 4
    check "$DRIVER" exists routineModel
    check "$DRIVER" exists routineEffort
    capture "Rota" "$appearance-new"
    "$DRIVER" choose routineHarness Antigravity
    check wait_value routineModel 'Default (Model A)'
    "$DRIVER" choose routineModel 'Model A'
    "$DRIVER" choose routineEffort High
    [[ "$("$DRIVER" enabled routineEffort)" == true ]] || fail "adjustable effort is disabled"
    capture "Rota" "$appearance-new-antigravity"
    "$DRIVER" choose routineModel Fixed
    check wait_value routineEffort 'Not supported'
    [[ "$("$DRIVER" enabled routineEffort)" == false ]] || fail "fixed effort is enabled"
    capture "Rota" "$appearance-antigravity-fixed"
    "$DRIVER" choose routineModel 'Model A'
    "$DRIVER" choose routineEffort Low
    "$DRIVER" choose routineHarness Shell
    "$DRIVER" choose routineHarness Antigravity
    check wait_value routineModel 'Default (Model A)'
    "$DRIVER" reveal routineTimeLimit
    [[ "$("$DRIVER" value routineTimeLimit)" == 0 ]] || fail "new routine starts without a time limit"
    "$DRIVER" press routineTimeLimit
    wait_value routineTimeLimit 1 && pass "time limit switch enables" || fail "time limit switch enables"
    check "$DRIVER" exists routineTimeLimitValue
    "$DRIVER" reveal routineTimeLimitValue
    check "$DRIVER" aligned "Stop a run after" routineTimeLimitValue
    "$DRIVER" press routineTimeLimit
    wait_value routineTimeLimit 0 && pass "time limit switch disables" || fail "time limit switch disables"
    "$DRIVER" reveal routineHarness
    "$DRIVER" choose routineHarness Shell
    check "$DRIVER" choose routineHarness Shell
    "$DRIVER" exists sheetProblem && fail "a complete routine can be added" || pass "a complete routine can be added"
    # A save the core refuses says so in the sheet, which stays open for another try.
    chmod u-w "$SUPPORT"
    "$DRIVER" press addRoutine
    wait_exists sheetProblem
    save_problem="$("$DRIVER" value sheetProblem)"
    capture "Rota" "$appearance-save-failed"
    chmod u+w "$SUPPORT"
    [[ "$save_problem" == "Couldn't save routines"* ]] && pass "new sheet says why saving failed" \
        || fail "new sheet says why saving failed: $save_problem"
    "$DRIVER" press addRoutine; sleep 1
    grep -q '"harness": "shell"' "$SUPPORT/routines.json" && pass "saved as a shell routine" || fail "saved as a shell routine"
    check "$DRIVER" exists runNow

    "$DRIVER" press runNow; sleep 3
    check "$DRIVER" exists stopSession
    check "$DRIVER" exists openTerminal
    session="$(session_value "ui-shell-$appearance" running | cut -d' ' -f2)"
    [[ "$session" == rota-* ]] || fail "running shell session was not recorded"
    "$DRIVER" press openTerminal
    attach=""
    for _ in 1 2 3 4 5 6 7 8; do
        sleep 1
        "$DRIVER" confirm-iterm "$(basename "$WORK")/data/terminal-scripts/" >/dev/null || true
        attach="$(pgrep -f "screen -r $session" | tail -1 || true)"; [[ -n "$attach" ]] && break
    done
    [[ -n "$attach" && "$(terminal_of "$attach")" == "$expected" ]] && pass "opens in $expected" \
        || fail "opens in $expected: [$(terminal_of "${attach:-0}")]"
    capture "UI check $appearance" "$appearance-running"
    touch "$WORK/project/finish-shell-$appearance"
    for _ in $(seq 1 20); do
        sleep 1
        read -r succeeded session <<<"$(session_value "ui-shell-$appearance" succeeded)"
        [[ "$succeeded" == True ]] && break
    done
    [[ "$succeeded" == True ]] && pass "shell run succeeded" || fail "shell run succeeded"
    [[ "$session" == rota-* ]] && pass "screen session recorded" || fail "screen session recorded"
    grep -q "hello from rota" "$LOGS/ui-shell-$appearance/"*.log && pass "output in log" || fail "output in log"
    capture "UI check $appearance" "$appearance-finished"

    # Open the owning routine page and return to its session.
    check "$DRIVER" exists showSessionRoutine
    check "$DRIVER" press showSessionRoutine
    check "$DRIVER" exists editRoutine
    check "$DRIVER" select "UI check $appearance" 2
    check "$DRIVER" exists showSessionRoutine
    check "$DRIVER" exists deleteSession

    # A session that asks for a reply shows it until it is answered or dismissed.
    "$APP/Contents/Helpers/rota" notify --session "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))[0]["id"])' "$SUPPORT/runs/ui-shell-$appearance.json")" \
        --needs-reply "Approve the weekly report?" >/dev/null && pass "notify needs reply" || fail "notify needs reply"
    sleep 1.5
    # A command takes no reply, so the banner asks for a look and a Done.
    [[ "$("$DRIVER" value attentionBanner)" == "Needs your attention" ]] && pass "shell banner asks for attention" \
        || fail "shell banner asks for attention: $("$DRIVER" value attentionBanner)"
    capture "UI check $appearance" "$appearance-needs-reply"
    "$DRIVER" press dismissAttention; sleep 1
    "$DRIVER" exists attentionBanner && fail "dismiss clears the mark" || pass "dismiss clears the mark"

    # The sidebar folds away and comes back, and the choice is kept.
    check "$DRIVER" exists toggleSidebar
    "$DRIVER" press toggleSidebar; sleep 1
    "$DRIVER" exists Routines && fail "sidebar hides" || pass "sidebar hides"
    [[ "$(defaults read "$DOMAIN" sidebarVisible 2>/dev/null)" == 0 ]] && pass "hidden sidebar is kept" \
        || fail "hidden sidebar is kept"
    capture "UI check $appearance" "$appearance-sidebar-hidden"
    "$DRIVER" press toggleSidebar; sleep 1
    check "$DRIVER" exists Routines

    # The routine view and its settings sheet.
    "$DRIVER" select "UI check $appearance" 1; sleep 1
    check "$DRIVER" exists editRoutine
    capture "UI check $appearance" "$appearance-routine"
    "$DRIVER" press editRoutine; sleep 1
    check "$DRIVER" exists saveRoutine
    capture "UI check $appearance" "$appearance-edit"
    # No time limit by default; turning it on shows its length.
    [[ "$("$DRIVER" value routineTimeLimit)" == 0 ]] && pass "no time limit by default" || fail "no time limit by default"
    "$DRIVER" press routineTimeLimit; sleep 1
    [[ "$("$DRIVER" value routineTimeLimit)" == 1 ]] && pass "time limit turns on" || fail "time limit turns on"
    capture "UI check $appearance" "$appearance-edit-limit"
    "$DRIVER" press Cancel; sleep 0.5
    # A long title must truncate at minimum width instead of expanding the window.
    "$DRIVER" key command-zero
    for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done
    "$DRIVER" window "UI check $appearance" 820 600
    long_title="Example project: Scheduled report with a longer title"
    "$DRIVER" press editRoutine; sleep 0.5
    "$DRIVER" set routineName "$long_title"
    "$DRIVER" press saveRoutine; sleep 0.75
    wait_value mainWindowTitle "$long_title" || fail "renamed title reaches toolbar"
    actual_width="$("$DRIVER" bounds mainToolbar | awk '{print $3}')"
    awk -v width="$actual_width" 'BEGIN { exit !(width >= 819.5 && width <= 820.5) }' \
        && pass "long title keeps the 820 pt window" || fail "long title expanded window to $actual_width"
    check "$DRIVER" visible newRoutine
    capture "$long_title" "$appearance-long-toolbar-title"
    "$DRIVER" press editRoutine; sleep 0.5
    "$DRIVER" set routineName "UI check $appearance"
    "$DRIVER" press saveRoutine; sleep 0.5
    "$DRIVER" key command-zero
    quit_rota

    # The menu bar panel: each routine is a button that opens its latest session.
    open_rota --env "ROTA_APPEARANCE=$appearance" --env ROTA_OPEN_PANEL=1
    # The panel closes when another app takes focus, so poll for it as soon as it opens
    # (`|| true` stops a miss from tripping the ERR trap, which `set -E` passes into the subshell).
    for _ in {1..40}; do
        panel_id="$("$DRIVER" wid "" 2>/dev/null || true)"; [[ -n "$panel_id" ]] && break
        sleep 0.25
    done
    [[ -n "$panel_id" ]] && screencapture -x -o -l "$panel_id" "$OUT/$appearance-panel.png" \
        && pass "captured $appearance-panel" || fail "captured $appearance-panel"
    "$DRIVER" tree > "$OUT/$appearance-panel-tree.txt"
    grep -q "AXButton  UI check $appearance | Shell" "$OUT/$appearance-panel-tree.txt" \
        && pass "panel row is a button" || fail "panel row is a button"
    # The press closes the panel, which can take the row away before it answers; the title proves it.
    "$DRIVER" press "UI check $appearance" || true
    wait_value mainWindowTitle "UI check $appearance" || fail "panel session title appears"
    "$DRIVER" tree > "$OUT/$appearance-panel-session-tree.txt"
    grep -q "AXWindow  UI check $appearance" "$OUT/$appearance-panel-session-tree.txt" \
        && pass "panel row opens its session" || fail "panel row opens its session"
    quit_rota

    # Render a synthetic normalized agent response without launching an agent.
    python3 - "$SUPPORT" "ui-shell-$appearance" <<'PYTHON'
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import sys
import uuid
root, routine = Path(sys.argv[1]), sys.argv[2]
log = root / "Logs" / routine / "table-fixture.log"
log.write_text("""[reasoning] Synthetic provider reasoning remains separate from the answer.
## Итог

Абзац с **полужирным**, `кодом` и [ссылкой](https://example.com).
- Пункт списка достаточно длинный, чтобы перенестись на вторую строку и показать висячий отступ под текстом, а не под маркером.
  - Вложенный пункт

Таблица с разным количеством текста.

| # | Пункт | Результат |
| ---: | :--- | :--- |
| 1 | Настройки | **Готово** |
| 2 | Проверка длинного описания и переноса текста внутри колонки | Проверены основные поля, дополнительные параметры и расположение элементов. Правая колонка содержит больше текста и получает больше места, сохраняя читаемые строки и форматирование `field_name`. |
| 3 | Статус | Проверено |

Текст после таблицы.
""", encoding="utf-8")
body = log.read_text(encoding="utf-8")
reasoning, answer = body.split("\n", 1)
size = len(body.encode("utf-8"))
entries = [{"version": 1, "type": "header", "logSize": 0},
           {"version": 1, "type": "item", "id": 0, "kind": "reasoning",
            "text": reasoning.removeprefix("[reasoning] "), "logSize": size},
           {"version": 1, "type": "item", "id": 1, "kind": "agent", "text": answer, "logSize": size}]
log.with_name(log.name + ".chat.jsonl").write_text("".join(json.dumps(row) + "\n" for row in entries))
now = datetime.now(timezone.utc)
stamp = lambda value: value.isoformat(timespec="seconds").replace("+00:00", "Z")
history = root / "runs" / f"{routine}.json"
records = json.loads(history.read_text())
records.insert(0, {"id": str(uuid.uuid4()).upper(), "routineID": routine, "trigger": "manual",
                   "harness": "claude", "startedAt": stamp(now - timedelta(seconds=2)), "endedAt": stamp(now),
                   "outcome": {"succeeded": {}}, "logPath": str(log),
                   "cliVersion": "fixture 1.0.0", "serverVersion": "fixture 1.0.1"})
history.write_text(json.dumps(records))
PYTHON
    launch "$appearance"
    check "$DRIVER" exists markdownTable
    check "$DRIVER" exists harnessCompatibilityNotice
    check "$DRIVER" exists Reasoning
    "$DRIVER" reveal Reasoning
    capture "UI check $appearance" "$appearance-harness-reasoning-collapsed"
    "$DRIVER" disclose reasoningDetails Expanded
    capture "UI check $appearance" "$appearance-harness-reasoning-expanded"
    capture "UI check $appearance" "$appearance-table"
    for _ in 1 2 3; do "$DRIVER" key command-plus; sleep 0.2; done
    "$DRIVER" window "UI check $appearance" 820 600
    sleep 0.5
    "$DRIVER" reveal markdownTable
    "$DRIVER" scroll-horizontal markdownTable
    sleep 0.5
    table_rect="$("$DRIVER" bounds markdownTable)"
    result_rect="$("$DRIVER" bounds Результат)"
    python3 - "$table_rect" "$result_rect" <<'PYTHON'
import sys
table, result = (list(map(float, value.split())) for value in sys.argv[1:])
assert result[0] >= table[0] - 0.5 and result[0] + result[2] <= table[0] + table[2] + 0.5
PYTHON
    capture "UI check $appearance" "$appearance-table-zoom"
    "$DRIVER" key command-zero
    quit_rota

    check_question_forms "$appearance" "ui-shell-$appearance"

    check_settings "$appearance"
    quit_rota
done

if [[ "$LIVE" == --live ]]; then
    launch light
    "$DRIVER" press newRoutine; sleep 1.5
    "$DRIVER" set routineSkill ui-codex
    "$DRIVER" set routineName "UI check codex"
    "$DRIVER" set routineFolder "$WORK/project"
    "$DRIVER" set routinePrompt 'Run the shell command `sleep 15; echo first`. Then reply with exactly the phrase a later message gives you, or done if none.'
    "$DRIVER" choose routineHarness Codex
    "$DRIVER" press addRoutine; sleep 1
    "$DRIVER" press runNow; sleep 6
    # Option-Return starts a new line and sends nothing.
    "$DRIVER" set composer "first line"
    "$DRIVER" focus composer; sleep 0.5
    "$DRIVER" key option-return; sleep 1
    # The trailing dot keeps the newline that command substitution would strip.
    [[ "$("$DRIVER" value composer; printf .)" == $'first line\n\n.' ]] && pass "option-return adds a line" \
        || fail "option-return adds a line: [$("$DRIVER" value composer | od -c | head -1)]"
    grep -q "\[you\] first line" "$LOGS/ui-codex/"*.log && fail "option-return sent the message" || pass "option-return sends nothing"
    # Return sends: the field empties and the message reaches the session.
    "$DRIVER" set composer "Reply with exactly: purple otter"
    check "$DRIVER" exists composerStop
    capture "UI check codex" codex-running
    "$DRIVER" focus composer; sleep 0.5
    "$DRIVER" key return; sleep 2
    [[ -z "$("$DRIVER" value composer)" ]] && pass "return empties the field" || fail "return empties the field"
    grep -q "\[you\] Reply with exactly: purple otter" "$LOGS/ui-codex/"*.log && pass "return sends the message" \
        || fail "return sends the message"
    for _ in $(seq 1 30); do
        sleep 3
        read -r succeeded _ <<<"$(session_value ui-codex succeeded)"
        [[ "$succeeded" == True ]] && break
    done
    [[ "$succeeded" == True ]] && pass "codex run succeeded" || fail "codex run succeeded"
    grep -qi "purple otter" "$LOGS/ui-codex/"*.log && pass "codex took the message" || fail "codex took the message"
    capture "UI check codex" codex-finished
    session="$(session_value ui-codex succeeded | cut -d' ' -f2)"
    echo "note: delete Codex thread $session when done (thread/delete on the app-server)"
fi

echo "screenshots in $OUT"
echo "all checks passed"
