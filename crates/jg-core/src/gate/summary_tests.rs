use super::*;

fn fixture(name: &str) -> Vec<u8> {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/gate/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn sum(name: &str) -> String {
    summarize(
        "cargo test -p jg-core",
        Exit::Code(101),
        &fixture(name),
        Some(".jonggrang/gates/t1-1.log"),
    )
}

fn assert_short(s: &str) {
    let n = s.lines().count();
    assert!(n <= MAX_LINES + 5, "{n} lines:\n{s}");
}

#[test]
fn cargo_test_lists_failures_and_panics_not_ok_lines() {
    let s = sum("cargo_test.txt");
    assert_short(&s);
    assert!(
        s.starts_with("$ cargo test -p jg-core\nexit code 101,"),
        "{s}"
    );
    assert!(s.contains("Full output: .jonggrang/gates/t1-1.log"), "{s}");
    assert!(s.contains("Recognised: cargo test"), "{s}");
    assert!(
        s.contains("  test gate::tests::summary_keeps_panics"),
        "{s}"
    );
    assert!(s.contains("  test lease::tests::park_twice"), "{s}");
    assert!(s.contains("error: test failed, to rerun pass `-p jg-core --lib`"));
    assert!(
        s.contains("panicked at crates/jg-core/src/gate.rs:41:9"),
        "{s}"
    );
    assert!(s.contains("called `Result::unwrap()` on an `Err` value: Busy"));
    // `..._error_path ... ok` lines are neither errors nor tail.
    assert!(!s.contains("_error_path ... ok"), "{s}");
    assert!(s.contains("passing-test lines left out"), "{s}");
}

#[test]
fn clippy_and_rustc_errors_keep_their_context() {
    let s = sum("clippy.txt");
    assert_short(&s);
    assert!(s.contains("rustc/clippy"), "{s}");
    assert!(s.contains("error: this `if` has identical blocks"));
    assert!(s.contains("--> crates/jg-core/src/gate/summary.rs:120:9"));
    assert!(s.contains("error[E0308]: mismatched types"));
    assert!(s.contains("error: could not compile `jg-core`"), "{s}");
}

#[test]
fn fmt_check_names_the_files() {
    let s = sum("fmt.txt");
    assert!(s.contains("Recognised: cargo fmt"), "{s}");
    assert!(s.contains("  fmt: /w/crates/jg-core/src/gate.rs\n"), "{s}");
    assert!(s.contains("  fmt: /w/crates/jg-mcp/src/lib.rs\n"), "{s}");
}

#[test]
fn pytest_failures() {
    let s = sum("pytest.txt");
    assert!(s.contains("Recognised: pytest"), "{s}");
    assert!(s.contains("  FAILED tests/test_store.py::test_delete - AssertionError"));
}

#[test]
fn jest_failures() {
    let s = sum("jest.txt");
    assert!(s.contains("Recognised: jest/vitest"), "{s}");
    assert!(s.contains("  FAIL  src/store.test.js"), "{s}");
    assert!(s.contains("  ✕ deletes (2 ms)"), "{s}");
    assert!(s.contains("  ● store › deletes"), "{s}");
    assert!(!s.contains("  PASS  src/util.test.js\n  "), "{s}");
}

#[test]
fn go_test_failures() {
    let s = sum("gotest.txt");
    assert!(s.contains("Recognised: go test"), "{s}");
    assert!(s.contains("  --- FAIL: TestDelete (0.00s)"), "{s}");
    assert!(s.contains("  FAIL\texample.com/todo/store\t0.004s"), "{s}");
}

#[test]
fn generic_fallback_shows_error_lines_with_context() {
    let mut out = String::new();
    for i in 0..500 {
        out.push_str(&format!("step {i}\n"));
        if i == 100 {
            out.push_str("Traceback (most recent call last):\n  File \"x.py\"\nKeyError: 'a'\n");
        }
    }
    let s = summarize("./check.sh", Exit::Code(1), out.as_bytes(), None);
    assert_short(&s);
    assert!(!s.contains("Recognised:"), "{s}");
    assert!(s.contains("Full output: not saved."));
    assert!(s.contains("Traceback (most recent call last):"), "{s}");
    assert!(s.contains("step 99"), "context before: {s}");
    assert!(s.contains("Last 40 lines:\nstep 460\n"), "{s}");
    assert!(s.ends_with("step 499"), "{s}");
    assert!(!s.contains("step 300"), "{s}");
    let g = summarize("x", Exit::Code(1), &fixture("generic.txt"), None);
    assert!(
        g.contains("ERROR: 1 broken link") && g.contains("Output:"),
        "{g}"
    );
}

#[test]
fn many_errors_stay_under_the_cap() {
    let mut out = String::new();
    for i in 0..2000 {
        out.push_str(&format!(
            "test t{i} ... FAILED\nerror: bad thing {i}\n  --> a.rs:{i}:1\n\n"
        ));
    }
    let s = summarize("cargo test", Exit::Code(101), out.as_bytes(), None);
    assert_short(&s);
    assert!(s.contains("… 1975 more"), "{s}");
    assert!(s.contains("more error block(s) in the full output"), "{s}");
}

#[test]
fn long_lines_ansi_and_timeouts() {
    let long = format!("\x1b[31merror\x1b[0m: {}\n", "x".repeat(5000));
    let s = summarize("sleep 9", Exit::TimedOut(600), long.as_bytes(), None);
    assert!(s.contains("timed out after 600s"), "{s}");
    assert!(!s.contains('\x1b'), "{s}");
    assert!(
        s.lines().all(|l| l.chars().count() <= LINE_CHARS + 10),
        "{s}"
    );
}

#[test]
fn save_log_numbers_runs_per_task() {
    let d = tempfile::tempdir().unwrap();
    let a = save_log(d.path(), "gate-output", "# h\n", b"one").unwrap();
    let b = save_log(d.path(), "gate-output", "# h\n", b"two").unwrap();
    let c = save_log(d.path(), "../evil", "", b"x").unwrap();
    assert_eq!(a, ".jonggrang/gates/gate-output-1.log");
    assert_eq!(b, ".jonggrang/gates/gate-output-2.log");
    assert_eq!(c, ".jonggrang/gates/.._evil-1.log");
    assert_eq!(
        std::fs::read_to_string(d.path().join(&b)).unwrap(),
        "# h\ntwo"
    );
}

#[test]
fn run_task_gate_saves_the_log_on_failure_only() {
    let d = tempfile::tempdir().unwrap();
    let cmd = "for i in $(seq 1 3000); do echo \"test t$i ... ok\"; done; \
               echo 'test boom ... FAILED'; exit 101";
    let r = super::super::run_task_gate(
        d.path(),
        d.path(),
        "t9",
        "shared",
        cmd,
        super::super::GATE_TIMEOUT,
        &[],
    )
    .unwrap();
    assert!(!r.passed);
    assert!(r.output.contains("exit code 101"), "{}", r.output);
    assert!(r.output.contains("  test boom"), "{}", r.output);
    assert!(r.output.contains(".jonggrang/gates/t9-1.log"));
    let log = std::fs::read_to_string(d.path().join(".jonggrang/gates/t9-1.log")).unwrap();
    assert!(
        log.starts_with("# jonggrang gate of task t9 (shared run"),
        "{log}"
    );
    assert!(log.contains("test t1 ... ok\n") && log.contains("test t3000 ... ok"));
    let ok = super::super::run_task_gate(
        d.path(),
        d.path(),
        "t9",
        "shared",
        "echo fine",
        super::super::GATE_TIMEOUT,
        &[],
    )
    .unwrap();
    assert!(ok.passed && ok.output.trim() == "fine");
    assert!(!d.path().join(".jonggrang/gates/t9-2.log").exists());
}

#[test]
fn tail_log_reads_the_newest_log_and_cuts_at_a_line() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(latest_log(d.path(), "t1"), None);
    assert!(tail_log(d.path(), "t1", 100).is_none());
    save_log(d.path(), "t1", "", b"old\n").unwrap();
    save_log(d.path(), "t1-x", "", b"other\n").unwrap();
    save_log(d.path(), "t1", "# h\n", b"line one\nline two\nline three\n").unwrap();
    assert_eq!(
        latest_log(d.path(), "t1").as_deref(),
        Some(".jonggrang/gates/t1-2.log")
    );
    let all = tail_log(d.path(), "t1", 1 << 20).unwrap();
    assert!(!all.truncated);
    assert_eq!(all.text, "# h\nline one\nline two\nline three\n");
    assert_eq!(all.bytes, all.text.len() as u64);
    let cut = tail_log(d.path(), "t1", 15).unwrap();
    assert!(cut.truncated);
    assert_eq!(cut.text, "line three\n");
}
