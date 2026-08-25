//! With a fixed seed and a fixed `--as-of`, running the same commands twice
//! against the same inputs produces byte-identical output - the whole point
//! of confining real time to `main`'s optional `--as-of` fallback (never
//! exercised here, since every date is supplied explicitly) and never
//! reading it anywhere in the library crates underneath.

use std::io::Write;
use std::process::Command;

use daftari_persistence::LedgerRepository;
use daftari_sqlite::SqliteRepository;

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

fn sample_chart_json() -> &'static str {
    r#"[
        {"id": 1, "code": "1010", "name": "Cash", "type": "asset",
         "currency": {"code": "KES", "exponent": 2}},
        {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
    ]"#
}

fn sample_journal_json() -> &'static str {
    r#"[
        {"id": 1, "value_date": "2024-06-15", "narration": "fee",
         "postings": [
            {"account": 1, "direction": "debit",
             "amount": {"minor_units": 50000, "currency": {"code": "KES", "exponent": 2}},
             "value_date": "2024-06-15"},
            {"account": 2, "direction": "credit",
             "amount": {"minor_units": 50000, "currency": {"code": "KES", "exponent": 2}},
             "value_date": "2024-06-15"}
         ]}
    ]"#
}

#[test]
fn loading_the_same_input_twice_produces_identical_logical_state() {
    let chart = temp_file(sample_chart_json());
    let journal = temp_file(sample_journal_json());
    let state_a = tempfile::NamedTempFile::new().unwrap();
    let state_b = tempfile::NamedTempFile::new().unwrap();

    for state in [&state_a, &state_b] {
        let output = run(&[
            "--seed",
            "1",
            "load",
            "--chart",
            chart.path().to_str().unwrap(),
            "--journal",
            journal.path().to_str().unwrap(),
            "--state",
            state.path().to_str().unwrap(),
        ]);
        assert!(output.status.success(), "{:?}", output);
    }

    let a = SqliteRepository::open(state_a.path())
        .unwrap()
        .load()
        .unwrap();
    let b = SqliteRepository::open(state_b.path())
        .unwrap()
        .load()
        .unwrap();
    assert_eq!(a.revision, b.revision);
    assert_eq!(a.event_log.save(), b.event_log.save());
    assert_eq!(a.locks, b.locks);
}

#[test]
fn reporting_with_a_fixed_as_of_is_byte_identical_across_runs() {
    let chart = temp_file(sample_chart_json());
    let journal = temp_file(sample_journal_json());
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

    let mut outputs = Vec::new();
    for _ in 0..2 {
        let output = run(&[
            "--as-of",
            "2024-06-30",
            "report",
            "--chart",
            chart.path().to_str().unwrap(),
            "--state",
            state.path().to_str().unwrap(),
            "--query",
            r#"sum(balance) where account.code == "1010""#,
        ]);
        assert!(output.status.success(), "{:?}", output);
        outputs.push(String::from_utf8(output.stdout).unwrap());
    }
    assert_eq!(outputs[0], outputs[1]);
}
