//! Every sample query in `fixtures/queries/` must tokenise without error, and
//! each one's token count is pinned as a golden value — a change in lexing
//! behavior that alters how many tokens a real-looking query produces should
//! be caught here, not just in unit tests of individual token kinds.

use daftari_report::tokenize;

fn assert_tokenizes_to(source: &str, expected_count: usize) {
    let tokens = tokenize(source).unwrap_or_else(|e| panic!("failed to tokenize {source:?}: {e}"));
    assert_eq!(
        tokens.len(),
        expected_count,
        "token count mismatch for {source:?}: got {}, expected {}",
        tokens.len(),
        expected_count
    );
}

#[test]
fn simple_where_tokenises() {
    assert_tokenizes_to(
        include_str!("../../../fixtures/queries/simple_where.txt"),
        11,
    );
}

#[test]
fn group_by_tokenises() {
    assert_tokenizes_to(include_str!("../../../fixtures/queries/group_by.txt"), 16);
}

#[test]
fn date_range_tokenises() {
    assert_tokenizes_to(include_str!("../../../fixtures/queries/date_range.txt"), 13);
}

#[test]
fn in_list_tokenises() {
    assert_tokenizes_to(include_str!("../../../fixtures/queries/in_list.txt"), 17);
}

#[test]
fn boolean_logic_tokenises() {
    assert_tokenizes_to(
        include_str!("../../../fixtures/queries/boolean_logic.txt"),
        20,
    );
}
