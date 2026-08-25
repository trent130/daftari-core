//! Help text and user-facing error messages are part of the CLI's contract
//! with whoever runs it - this pins that a missing required flag or a bad
//! reference produces a clear, actionable message on stderr with a non-zero
//! exit code, never a panic or a raw debug dump.

use std::io::Write;
use std::process::Command;

fn temp_file(contents: &str) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(contents.as_bytes()).unwrap();
    file
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_daftari"))
        .args(args)
        .output()
        .expect("failed to run daftari binary")
}

#[test]
fn top_level_help_lists_every_command() {
    let output = run(&["--help"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    for command in [
        "load",
        "post",
        "balance",
        "report",
        "close",
        "reconcile",
        "backup",
        "migrate-json",
    ] {
        assert!(text.contains(command), "missing {command} in help text");
    }
}

#[test]
fn a_date_dependent_command_without_as_of_fails_clearly() {
    let chart = temp_file(r#"[{"id": 1, "code": "1010", "name": "Cash", "type": "asset"}]"#);
    let journal = temp_file("[]");
    let state = tempfile::NamedTempFile::new().unwrap();
    run(&[
        "load",
        "--chart",
        chart.path().to_str().unwrap(),
        "--journal",
        journal.path().to_str().unwrap(),
        "--state",
        state.path().to_str().unwrap(),
    ]);

    let output = run(&[
        "balance",
        "--chart",
        chart.path().to_str().unwrap(),
        "--state",
        state.path().to_str().unwrap(),
        "--account",
        "1010",
    ]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("--as-of"));
    // The message is a clear sentence, not a Rust panic/debug dump.
    assert!(!stderr.contains("panicked"));
    assert!(!stderr.contains("unwrap"));
}

#[test]
fn missing_required_flags_produce_a_usage_error_not_a_panic() {
    let output = run(&["load"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("required"));
    assert!(!stderr.contains("panicked"));
}

#[test]
fn an_unknown_account_code_fails_with_the_code_named_in_the_message() {
    let chart = temp_file(r#"[{"id": 1, "code": "1010", "name": "Cash", "type": "asset"}]"#);
    let journal = temp_file("[]");
    let state = tempfile::NamedTempFile::new().unwrap();
    run(&[
        "load",
        "--chart",
        chart.path().to_str().unwrap(),
        "--journal",
        journal.path().to_str().unwrap(),
        "--state",
        state.path().to_str().unwrap(),
    ]);

    let output = run(&[
        "--as-of",
        "2024-06-30",
        "balance",
        "--chart",
        chart.path().to_str().unwrap(),
        "--state",
        state.path().to_str().unwrap(),
        "--account",
        "9999",
    ]);
    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("9999"));
}
