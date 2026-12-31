use std::collections::HashMap;
use std::io::Cursor;
use std::time::Duration;

use jiff::tz::TimeZone;
use rota_core::ControlError;
use serde_json::{Value, json};

use crate::format::{format_human, format_sorted_pretty_json};
use crate::mcp::McpServer;

#[test]
fn formatting_matches_cli_and_agent_check_contracts() {
    let tz = TimeZone::UTC;
    assert_eq!(format_human(&json!([]), "list", &tz), "No routines.");

    let routine = json!({
        "id": "cli-shell",
        "enabled": true,
        "running": false,
        "scheduleState": "scheduled",
        "harness": "shell",
        "schedule": "0 9 * * 1-5",
        "scheduleText": "Weekdays at 9:00\u{202F}AM",
    });
    assert_eq!(
        format_human(&routine, "add", &tz),
        "cli-shell  on  shell  Weekdays at 9:00\u{202F}AM"
    );

    let session = json!({
        "routine": "cli-shell",
        "outcome": "Running",
        "startedAt": "2026-11-22T17:00:00Z",
        "session": "6F1C2A3B-0001-4C1A-9E1A-52A2D9A4B001",
    });
    let run_out = format_human(&session, "run", &tz);
    assert!(run_out.starts_with("cli-shell  Running  "));
    assert!(run_out.contains("session 6F1C2A3B-0001-4C1A-9E1A-52A2D9A4B001"));

    let sessions_list = json!([{
        "session": "6F1C2A3B-0001-4C1A-9E1A-52A2D9A4B001",
        "startedAt": "2026-11-22T17:00:00Z",
        "outcome": "Succeeded",
        "needsReply": "Approve the invoice?",
    }]);
    let list_out = format_human(&sessions_list, "sessions", &tz);
    assert!(list_out.contains("Succeeded"));
    assert!(!list_out.contains('Z'));

    let pretty = format_sorted_pretty_json(&sessions_list);
    assert!(pretty.contains(r#""needsReply" : "Approve the invoice?""#));
    let reparsed: Value = serde_json::from_str(&pretty).unwrap();
    assert_eq!(reparsed, sessions_list);

    assert_eq!(
        format_human(&json!({"stopping": "cli-shell"}), "stop", &tz),
        "Stopping cli-shell"
    );
    assert_eq!(
        format_human(&json!({"deleted": "cli-shell"}), "remove", &tz),
        "Deleted cli-shell"
    );
}

#[test]
fn mcp_server_ignores_notifications_and_returns_tool_results_and_errors() {
    let mcp_in = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_routine","arguments":{"id":"cli-shell"}}}"#,
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_routine","arguments":{"id":"nope"}}}"#,
    ]
    .join("\n")
        + "\n";

    let mut out_buf = Vec::new();
    let mcp = McpServer::new(
        |method, params| {
            if method == "routines.get" && params.get("id").and_then(Value::as_str) == Some("cli-shell") {
                Ok(json!({"id": "cli-shell", "enabled": true}))
            } else {
                Err(ControlError::new("No routine nope."))
            }
        },
        HashMap::new(),
    );
    mcp.serve(Cursor::new(mcp_in.as_bytes()), &mut out_buf);
    let lines: Vec<&str> = std::str::from_utf8(&out_buf).unwrap().lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].contains("\"create_routine\""));
    assert!(lines[2].contains("cli-shell"));
    assert!(lines[3].contains("\"isError\":true"));
}

#[test]
fn mcp_survives_invalid_utf8_and_unparsable_lines() {
    let mut input = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec();
    input.extend_from_slice(b"\n\xff\xfe not json\n");
    input.extend_from_slice(
        b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\",\"params\":{\"note\":\"\xc3\"}}\n",
    );
    input.extend_from_slice(b"{not json}\n");
    input.extend_from_slice(br#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);

    let mut out_buf = Vec::new();
    let mcp = McpServer::new(|_, _| Ok(json!({})), HashMap::new());
    mcp.serve(Cursor::new(input), &mut out_buf);
    let ids: Vec<Value> = std::str::from_utf8(&out_buf)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].clone())
        .collect();
    assert_eq!(ids, vec![json!(1), json!(2), json!(3)]);
}

#[test]
fn a_refusal_after_starting_rota_is_not_sent_again() {
    let mut calls = 0;
    let result = crate::wait_for_rota(Duration::from_secs(5), || {
        calls += 1;
        Err(if calls == 1 {
            ControlError::not_running()
        } else {
            ControlError::new("The folder does not exist.")
        })
    });
    assert_eq!(result.unwrap_err().message, "The folder does not exist.");
    assert_eq!(calls, 2, "only an unreachable Rota is asked again");
}

#[test]
fn output_to_a_reader_that_left_is_not_an_error() {
    struct Refusing(std::io::ErrorKind);
    impl std::io::Write for Refusing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert!(crate::write_line(&mut Refusing(std::io::ErrorKind::BrokenPipe), "text").is_ok());
    assert!(crate::write_line(&mut Refusing(std::io::ErrorKind::StorageFull), "text").is_err());
}

#[test]
fn the_skill_names_only_options_the_command_has() {
    let skill = include_str!("../../../skills/rota/SKILL.md");
    let options: Vec<&str> = skill
        .split(|c: char| c.is_whitespace() || c == '`')
        .filter(|w| w.starts_with("--") && w.len() > 3)
        .filter(|w| !["--cask", "--check"].contains(w))
        .collect();
    assert!(options.contains(&"--schedule"));
    for option in options {
        assert!(crate::format::USAGE.contains(option), "rota has no {option}");
    }
}
