use super::*;
use serde_json::json;
use std::io::Write;

/// A credential URL the secrets filter redacts, built from pieces so this
/// file itself holds no secret-shaped literal.
fn secret_url() -> String {
    ["postgres:", "//u:", "hunter2pw", "@db/x"].concat()
}

fn write_lines(path: &Path, lines: &[Value]) {
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for l in lines {
        writeln!(f, "{l}").unwrap();
    }
}

fn claude_fixture() -> Vec<Value> {
    vec![
        json!({"type": "file-history-snapshot", "messageId": "m0"}),
        json!({"type": "user", "uuid": "u1", "timestamp": "2027-01-01T10:00:00Z",
               "message": {"role": "user", "content": "fix the build"}}),
        json!({"type": "user", "uuid": "meta1", "isMeta": true,
               "message": {"role": "user", "content": "Caveat: internal"}}),
        json!({"type": "assistant", "uuid": "a1", "timestamp": "2027-01-01T10:00:01Z",
        "message": {"role": "assistant", "content": [
            {"type": "thinking", "thinking": "secret plans"},
            {"type": "text", "text": "Looking at it."},
            {"type": "tool_use", "id": "t1", "name": "Bash",
             "input": {"command": "cargo build\n--release", "description": "build"}},
            {"type": "tool_use", "id": "t2", "name": "Read",
             "input": {"file_path": "/p/src/main.rs"}}
        ]}}),
        json!({"type": "user", "uuid": "r1", "timestamp": "2027-01-01T10:00:02Z",
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "is_error": true,
             "content": "error[E0425]: not found\nmore"},
            {"type": "tool_result", "tool_use_id": "t2",
             "content": [{"type": "text", "text": "fn main() {}"}]}
        ]}}),
        json!({"type": "assistant", "uuid": "side", "isSidechain": true,
               "message": {"role": "assistant", "content": "subagent chatter"}}),
        json!({"type": "system", "uuid": "s1", "subtype": "permission_request",
               "content": "Claude needs your permission to use Bash"}),
        json!({"type": "summary", "summary": "x"}),
    ]
}

fn codex_fixture() -> Vec<Value> {
    let ts = "2027-01-01T11:00:00Z";
    vec![
        json!({"timestamp": ts, "type": "session_meta", "payload": {"id": "abc"}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "message",
               "role": "user", "content": [{"type": "input_text",
               "text": "<environment_context>cwd</environment_context>"}]}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "message",
               "role": "developer", "content": [{"type": "input_text", "text": "rules"}]}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "message",
               "role": "user", "content": [{"type": "input_text", "text": "add a test"}]}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "reasoning",
               "summary": [{"type": "summary_text", "text": "hmm"}]}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "function_call",
               "name": "shell", "call_id": "c1",
               "arguments": json!({"command": ["bash", "-lc", "cargo test\necho done"]}).to_string()}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "function_call_output",
               "call_id": "c1",
               "output": json!({"output": "test result: FAILED", "metadata": {"exit_code": 101}}).to_string()}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "custom_tool_call",
               "name": "apply_patch", "call_id": "c2",
               "input": "*** Begin Patch\n*** Update File: src/lib.rs\n@@\n-a\n+b\n*** End Patch"}}),
        json!({"timestamp": ts, "type": "event_msg", "payload": {"type": "exec_approval_request",
               "command": ["bash", "-lc", "rm -rf build"], "reason": "outside sandbox"}}),
        json!({"timestamp": ts, "type": "event_msg", "payload": {"type": "agent_message",
               "message": "duplicate echo"}}),
        json!({"timestamp": ts, "type": "response_item", "payload": {"type": "message",
               "role": "assistant", "content": [{"type": "output_text", "text": "Done."}]}}),
    ]
}

fn pi_fixture() -> Vec<Value> {
    let ts = "2027-01-01T12:00:00.000Z";
    vec![
        json!({"type": "session", "version": 3, "id": "01a2-b3", "timestamp": ts, "cwd": "/p"}),
        json!({"type": "model_change", "id": "m1", "parentId": null, "timestamp": ts,
               "provider": "x", "modelId": "y"}),
        json!({"type": "message", "id": "sys1", "timestamp": ts,
               "message": {"role": "system", "content": "", "sections": {"preamble": "big prompt"}}}),
        json!({"type": "custom_message", "id": "c1", "timestamp": ts, "customType": "jonggrang",
               "content": "[jonggrang] you are worker-1"}),
        json!({"type": "message", "id": "u1", "timestamp": ts, "message": {"role": "user",
               "content": [{"type": "text", "text": "add a test"},
                           {"type": "image", "data": "AAAA", "mimeType": "image/png"}]}}),
        json!({"type": "message", "id": "a1", "timestamp": ts, "message": {"role": "assistant",
        "content": [
            {"type": "thinking", "thinking": "private musing"},
            {"type": "text", "text": "Running the tests."},
            {"type": "toolCall", "id": "call-1", "name": "bash",
             "arguments": {"command": "cargo test\necho done"}},
            {"type": "toolCall", "id": "call-2", "name": "read",
             "arguments": {"path": "src/lib.rs"}}
        ]}}),
        json!({"type": "message", "id": "r1", "timestamp": ts, "message": {"role": "toolResult",
               "toolCallId": "call-1", "toolName": "bash", "isError": true,
               "content": [{"type": "text", "text": "test result: FAILED\nmore"}]}}),
        json!({"type": "message", "id": "r2", "timestamp": ts, "message": {"role": "toolResult",
               "toolCallId": "call-2", "toolName": "read", "isError": false, "content": []}}),
        json!({"type": "message", "id": "b1", "timestamp": ts, "message": {"role": "bashExecution",
               "command": "git status", "output": "clean", "exitCode": 0, "cancelled": false}}),
        json!({"type": "message", "id": "e1", "timestamp": ts, "message": {"role": "assistant",
               "content": [], "stopReason": "error", "errorMessage": "rate limited"}}),
        json!({"type": "compaction", "id": "k1", "timestamp": ts, "summary": "old summary"}),
        json!({"type": "message", "id": "cs1", "timestamp": ts,
               "message": {"role": "compactionSummary", "summary": "old summary"}}),
        json!({"type": "thinking_level_change", "id": "t1", "timestamp": ts, "thinkingLevel": "low"}),
    ]
}

fn file(dir: &Path, name: &str, format: Format, lines: &[Value]) -> TranscriptFile {
    let path = dir.join(name);
    write_lines(&path, lines);
    TranscriptFile { path, format }
}

fn kinds(p: &Page) -> Vec<&str> {
    p.events
        .iter()
        .map(|e| match &e.kind {
            EventKind::User => "user",
            EventKind::Assistant => "assistant",
            EventKind::ToolUse { .. } => "tool_use",
            EventKind::ToolResult { .. } => "tool_result",
            EventKind::PermissionRequest { .. } => "permission_request",
            EventKind::System => "system",
        })
        .collect()
}

#[test]
fn transcript_claude_events() {
    let d = tempfile::tempdir().unwrap();
    let f = file(d.path(), "s.jsonl", Format::Claude, &claude_fixture());
    let p = read(&f, None, 100).unwrap();
    assert_eq!(
        kinds(&p),
        [
            "user",
            "assistant",
            "tool_use",
            "tool_use",
            "tool_result",
            "tool_result",
            "permission_request"
        ]
    );
    assert!(!p.more);
    let e = &p.events;
    assert_eq!(e[0].id, "u1#0");
    assert_eq!(e[0].ts.as_deref(), Some("2027-01-01T10:00:00Z"));
    assert_eq!(e[1].id, "a1#0");
    assert_eq!(
        e[2].kind,
        EventKind::ToolUse {
            name: "Bash".into(),
            input_summary: "cargo build".into()
        }
    );
    assert_eq!(e[3].id, "a1#2");
    assert_eq!(
        e[4].kind,
        EventKind::ToolResult {
            ok: false,
            summary: "error[E0425]: not found".into()
        }
    );
    assert_eq!(e[5].text, "fn main() {}");
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("secret plans"), "thinking is skipped");
    assert!(!all.contains("Caveat"), "meta lines are skipped");
    assert!(!all.contains("subagent"), "sidechain lines are skipped");
}

#[test]
fn transcript_codex_events() {
    let d = tempfile::tempdir().unwrap();
    let f = file(d.path(), "r.jsonl", Format::Codex, &codex_fixture());
    let p = read(&f, None, 100).unwrap();
    assert_eq!(
        kinds(&p),
        [
            "user",
            "tool_use",
            "tool_result",
            "tool_use",
            "permission_request",
            "assistant"
        ]
    );
    let e = &p.events;
    assert_eq!(e[0].text, "add a test");
    assert!(e[0].id.starts_with('@') && e[0].id.ends_with("#0"));
    assert_eq!(
        e[1].kind,
        EventKind::ToolUse {
            name: "shell".into(),
            input_summary: "cargo test".into()
        }
    );
    assert_eq!(
        e[2].kind,
        EventKind::ToolResult {
            ok: false,
            summary: "test result: FAILED".into()
        }
    );
    assert_eq!(
        e[3].kind,
        EventKind::ToolUse {
            name: "apply_patch".into(),
            input_summary: "src/lib.rs".into()
        }
    );
    assert_eq!(e[4].text, "rm -rf build (outside sandbox)");
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("hmm") && !all.contains("duplicate echo") && !all.contains("rules"));
}

#[test]
fn transcript_pi_events() {
    let d = tempfile::tempdir().unwrap();
    let f = file(d.path(), "s.jsonl", Format::Pi, &pi_fixture());
    let p = read(&f, None, 100).unwrap();
    assert_eq!(
        kinds(&p),
        [
            "system",
            "user",
            "assistant",
            "tool_use",
            "tool_use",
            "tool_result",
            "tool_result",
            "tool_use",
            "tool_result",
            "system"
        ]
    );
    let e = &p.events;
    assert_eq!(e[0].text, "[jonggrang] you are worker-1");
    assert_eq!(
        (e[1].id.as_str(), e[1].text.as_str()),
        ("u1#0", "add a test")
    );
    assert_eq!(e[1].ts.as_deref(), Some("2027-01-01T12:00:00.000Z"));
    assert_eq!(e[2].id, "a1#0");
    assert_eq!(
        e[3].kind,
        EventKind::ToolUse {
            name: "bash".into(),
            input_summary: "cargo test".into()
        }
    );
    assert_eq!(e[4].id, "a1#2");
    assert_eq!(
        e[5].kind,
        EventKind::ToolResult {
            ok: false,
            summary: "test result: FAILED".into()
        }
    );
    assert_eq!(e[6].text, "(no output)");
    assert_eq!(e[7].text, "bash: git status");
    assert_eq!(
        e[8].kind,
        EventKind::ToolResult {
            ok: true,
            summary: "clean".into()
        }
    );
    assert_eq!(e[9].text, "rate limited");
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("private musing") && !all.contains("big prompt"));
    assert!(!all.contains("old summary") && !all.contains("AAAA"));
}

#[test]
fn transcript_pi_redacts_and_pages() {
    let d = tempfile::tempdir().unwrap();
    let s = secret_url();
    let f = file(
        d.path(),
        "s.jsonl",
        Format::Pi,
        &[
            json!({"type": "message", "id": "u", "message": {"role": "user", "content": format!("use {s}")}}),
            json!({"type": "message", "id": "a", "message": {"role": "assistant", "content": [
                {"type": "toolCall", "name": "bash", "arguments": {"command": format!("psql {s}")}}]}}),
            json!({"type": "message", "id": "r", "message": {"role": "toolResult",
                "content": [{"type": "text", "text": format!("{s} ok")}]}}),
        ],
    );
    let p = read(&f, None, 2).unwrap();
    assert_eq!(p.events.len(), 2);
    assert!(p.more);
    let rest = read(&f, Some(&p.cursor), 100).unwrap();
    assert_eq!(rest.events.len(), 1);
    assert_eq!(rest.events[0].id, "r#0");
    let all = serde_json::to_string(&(p, rest)).unwrap();
    assert!(!all.contains("hunter2pw"), "{all}");
    assert!(all.contains("<REDACTED>"));
}

#[test]
fn transcript_redacts_every_text() {
    let d = tempfile::tempdir().unwrap();
    let s = secret_url();
    let f = file(
        d.path(),
        "s.jsonl",
        Format::Claude,
        &[
            json!({"type": "user", "uuid": "u", "message": {"content": format!("use {s}")}}),
            json!({"type": "assistant", "uuid": "a", "message": {"content": [
                {"type": "tool_use", "name": "Bash", "input": {"command": format!("psql {s}")}}]}}),
            json!({"type": "user", "uuid": "r", "message": {"content": [
                {"type": "tool_result", "content": format!("{s} ok")}]}}),
        ],
    );
    let p = read(&f, None, 100).unwrap();
    assert_eq!(p.events.len(), 3);
    let all = serde_json::to_string(&p).unwrap();
    assert!(!all.contains("hunter2pw"), "{all}");
    assert!(all.contains("<REDACTED>"));
}

#[test]
fn transcript_caps_long_text() {
    let d = tempfile::tempdir().unwrap();
    let long = "é".repeat(TEXT_CAP); // 2 bytes each: twice the cap
    let cmd = format!("echo {}", "x".repeat(1000));
    let f = file(
        d.path(),
        "s.jsonl",
        Format::Claude,
        &[
            json!({"type": "user", "uuid": "u", "message": {"content": long}}),
            json!({"type": "assistant", "uuid": "a", "message": {"content": [
                {"type": "tool_use", "name": "Bash", "input": {"command": cmd}}]}}),
            json!({"type": "assistant", "uuid": "b", "message": {"content": "short"}}),
        ],
    );
    let p = read(&f, None, 100).unwrap();
    assert!(p.events[0].truncated);
    assert!(p.events[0].text.len() <= TEXT_CAP);
    assert!(p.events[0].text.ends_with('…'));
    match &p.events[1].kind {
        EventKind::ToolUse { input_summary, .. } => assert!(input_summary.len() <= SUMMARY_CAP),
        k => panic!("{k:?}"),
    }
    assert!(!p.events[2].truncated);
    assert!(!serde_json::to_string(&p.events[2])
        .unwrap()
        .contains("truncated"));
}

#[test]
fn transcript_cursor_resumes_and_pages() {
    let d = tempfile::tempdir().unwrap();
    let f = file(d.path(), "s.jsonl", Format::Claude, &claude_fixture());
    let all = read(&f, None, 100).unwrap();
    // page by 3: the assistant line holds 3 events, so pages split inside lines
    let mut got = Vec::new();
    let mut cur: Option<Cursor> = None;
    for _ in 0..10 {
        let p = read(&f, cur.as_ref(), 3).unwrap();
        got.extend(p.events.clone());
        // the token form round-trips
        let c = Cursor::parse(&p.cursor.token()).unwrap();
        assert_eq!((c.offset, c.skip), (p.cursor.offset, p.cursor.skip));
        cur = Some(p.cursor);
        if !p.more {
            break;
        }
    }
    assert_eq!(got, all.events);
    assert_eq!(cur.as_ref().unwrap().id.as_deref(), Some("s1#0"));
    // nothing new: an empty page, same offset
    let again = read(&f, cur.as_ref(), 10).unwrap();
    assert!(again.events.is_empty());
    assert_eq!(again.cursor.offset, cur.as_ref().unwrap().offset);
    // appended lines: only those are returned
    write_lines(
        &f.path,
        &[json!({"type": "assistant", "uuid": "a9", "message": {"content": "later"}})],
    );
    let next = read(&f, cur.as_ref(), 10).unwrap();
    assert_eq!(next.events.len(), 1);
    assert_eq!(next.events[0].id, "a9#0");
    assert_eq!(
        next.cursor.offset,
        std::fs::metadata(&f.path).unwrap().len()
    );
}

#[test]
fn transcript_partial_last_line_waits() {
    let d = tempfile::tempdir().unwrap();
    let f = file(
        d.path(),
        "s.jsonl",
        Format::Codex,
        &[codex_fixture()[3].clone()],
    );
    let whole = std::fs::metadata(&f.path).unwrap().len();
    let tail = json!({"timestamp": "t", "type": "response_item", "payload": {"type": "message",
        "role": "assistant", "content": [{"type": "output_text", "text": "half written"}]}})
    .to_string();
    let (a, b) = tail.split_at(20);
    let mut h = std::fs::OpenOptions::new()
        .append(true)
        .open(&f.path)
        .unwrap();
    write!(h, "{a}").unwrap();
    let p = read(&f, None, 10).unwrap();
    assert_eq!(p.events.len(), 1);
    assert_eq!(p.cursor.offset, whole, "stops before the partial line");
    writeln!(h, "{b}").unwrap();
    let p2 = read(&f, Some(&p.cursor), 10).unwrap();
    assert_eq!(p2.events.len(), 1);
    assert_eq!(p2.events[0].text, "half written");
}

#[test]
fn transcript_cursor_past_end_resets() {
    let d = tempfile::tempdir().unwrap();
    let f = file(d.path(), "s.jsonl", Format::Claude, &claude_fixture());
    let far = Cursor {
        offset: 1 << 40,
        ..Default::default()
    };
    let p = read(&f, Some(&far), 100).unwrap();
    assert!(p.reset);
    assert_eq!(p.events.len(), 7);
}

#[test]
fn transcript_skips_garbage_lines() {
    let evs = parse_line(Format::Claude, b"not json\n", 0);
    assert!(evs.is_empty());
    assert!(parse_line(Format::Codex, b"{\"type\":\"x\"}\n", 0).is_empty());
}

#[test]
fn transcript_locate_per_harness() {
    let d = tempfile::tempdir().unwrap();
    let homes = Homes {
        claude: d.path().join("claude"),
        codex: d.path().join("codex"),
    };
    let sess = |h: &str, k: &str, v: &str| AgentSession {
        harness: h.into(),
        kind: k.into(),
        value: v.into(),
        root: "/home/me/my.proj".into(),
    };
    // claude: projects/<root with non-alphanumerics as '-'>/<id>.jsonl
    assert_eq!(claude_project_dir("/home/me/my.proj"), "-home-me-my-proj");
    let cdir = homes.claude.join("projects/-home-me-my-proj");
    std::fs::create_dir_all(&cdir).unwrap();
    std::fs::write(cdir.join("0b1e-2f.jsonl"), "").unwrap();
    let t = locate(&sess("claude", "id", "0b1e-2f"), &homes).unwrap();
    assert_eq!(t.path, cdir.join("0b1e-2f.jsonl"));
    assert_eq!(t.format, Format::Claude);
    assert!(matches!(
        locate(&sess("claude", "id", "other"), &homes),
        Err(TranscriptError::NotFound(_))
    ));
    // codex: only a rollout ending in exactly -<id>.jsonl
    let day = homes.codex.join("sessions/2027/01/01");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join("rollout-2027-01-01T10-00-00-x019a-77.jsonl"), "").unwrap();
    std::fs::write(day.join("rollout-2027-01-01T11-00-00-019a-77.jsonl"), "").unwrap();
    let t = locate(&sess("codex", "id", "019a-77"), &homes).unwrap();
    assert_eq!(
        t.path,
        day.join("rollout-2027-01-01T11-00-00-019a-77.jsonl")
    );
    // explicit path
    let p = day.join("rollout-2027-01-01T11-00-00-019a-77.jsonl");
    let t = locate(&sess("codex", "path", &p.display().to_string()), &homes).unwrap();
    assert_eq!(t.format, Format::Codex);
    // pi: only its recorded session file
    let pi = d.path().join("pi/sessions/--home-me-my.proj--");
    std::fs::create_dir_all(&pi).unwrap();
    let pf = pi.join("2027-01-01T10-00-00-000Z_01a2-b3.jsonl");
    std::fs::write(&pf, "").unwrap();
    let t = locate(&sess("pi", "path", &pf.display().to_string()), &homes).unwrap();
    assert_eq!((t.path, t.format), (pf, Format::Pi));
    assert!(matches!(
        locate(&sess("pi", "id", "01a2-b3"), &homes),
        Err(TranscriptError::Invalid(_))
    ));
    assert!(matches!(
        locate(&sess("pi", "path", "/x/none.jsonl"), &homes),
        Err(TranscriptError::NotFound(_))
    ));
    // unsupported and unsafe
    assert!(matches!(
        locate(&sess("opencode", "id", "ses_01AB"), &homes),
        Err(TranscriptError::Unsupported(_))
    ));
    assert!(supported("pi") && supported("codex") && !supported("opencode"));
    assert!(matches!(
        locate(&sess("claude", "id", "../../etc"), &homes),
        Err(TranscriptError::Invalid(_))
    ));
    assert!(matches!(
        locate(&sess("claude", "path", "relative.jsonl"), &homes),
        Err(TranscriptError::Invalid(_))
    ));
}

#[test]
fn transcript_watch_reports_growth() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("s.jsonl");
    let mut w = Watch::new(&p);
    assert_eq!(w.poll(), Change::None);
    std::fs::write(&p, "a\n").unwrap();
    assert_eq!(w.poll(), Change::Grew { from: 0, to: 2 });
    assert_eq!(w.poll(), Change::None);
    write_lines(&p, &[json!(1)]);
    assert_eq!(
        w.wait(Duration::from_millis(200), Duration::from_millis(10)),
        Change::Grew { from: 2, to: 4 }
    );
    std::fs::write(&p, "").unwrap();
    assert_eq!(w.poll(), Change::Reset);
    std::fs::remove_file(&p).unwrap();
    assert_eq!(w.poll(), Change::Missing);
    assert_eq!(
        w.wait(Duration::from_millis(30), Duration::from_millis(10)),
        Change::None
    );
}
