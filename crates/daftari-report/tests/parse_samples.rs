//! Every sample query in `fixtures/queries/` parses to a pinned, hand-built
//! golden AST — a change in parsing behavior that alters the tree shape for
//! a real-looking query is caught here, not just in unit tests of individual
//! grammar productions.

use daftari_core::Date;
use daftari_report::{parse_query, tokenize, BinaryOp, Expr, Literal, Query, UnaryOp};

fn parse(source: &str) -> Query {
    let tokens = tokenize(source).unwrap();
    parse_query(&tokens).unwrap()
}

fn field(path: &[&str]) -> Expr {
    Expr::Field(path.iter().map(|s| s.to_string()).collect())
}

fn str_lit(s: &str) -> Expr {
    Expr::Literal(Literal::Str(s.to_string()))
}

fn d(month: u8, day: u8) -> Expr {
    Expr::Literal(Literal::Date(Date::new(2024, month, day).unwrap()))
}

#[test]
fn simple_where_matches_its_golden_ast() {
    let got = parse(include_str!("../../../fixtures/queries/simple_where.txt"));
    let expected = Query {
        aggregate: Expr::Call {
            name: "sum".into(),
            args: vec![field(&["balance"])],
        },
        predicate: Some(Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(field(&["account", "type"])),
            rhs: Box::new(str_lit("expense")),
        }),
        group_by: None,
    };
    assert_eq!(got, expected);
}

#[test]
fn group_by_matches_its_golden_ast() {
    let got = parse(include_str!("../../../fixtures/queries/group_by.txt"));
    let expected = Query {
        aggregate: Expr::Call {
            name: "sum".into(),
            args: vec![field(&["balance"])],
        },
        predicate: Some(Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(field(&["account", "type"])),
            rhs: Box::new(str_lit("expense")),
        }),
        group_by: Some(vec!["account".to_string(), "parent".to_string()]),
    };
    assert_eq!(got, expected);
}

#[test]
fn date_range_matches_its_golden_ast() {
    let got = parse(include_str!("../../../fixtures/queries/date_range.txt"));
    let expected = Query {
        aggregate: Expr::Call {
            name: "sum".into(),
            args: vec![field(&["balance"])],
        },
        predicate: Some(Expr::Binary {
            op: BinaryOp::And,
            lhs: Box::new(Expr::Binary {
                op: BinaryOp::GtEq,
                lhs: Box::new(field(&["date"])),
                rhs: Box::new(d(6, 1)),
            }),
            rhs: Box::new(Expr::Binary {
                op: BinaryOp::LtEq,
                lhs: Box::new(field(&["date"])),
                rhs: Box::new(d(6, 30)),
            }),
        }),
        group_by: None,
    };
    assert_eq!(got, expected);
}

#[test]
fn in_list_matches_its_golden_ast() {
    let got = parse(include_str!("../../../fixtures/queries/in_list.txt"));
    let expected = Query {
        aggregate: Expr::Call {
            name: "count".into(),
            args: vec![field(&["entry"])],
        },
        predicate: Some(Expr::Binary {
            op: BinaryOp::In,
            lhs: Box::new(field(&["account", "code"])),
            rhs: Box::new(Expr::Range(vec![
                Expr::Literal(Literal::Int(1000)),
                Expr::Literal(Literal::Int(1010)),
                Expr::Literal(Literal::Int(1020)),
            ])),
        }),
        group_by: None,
    };
    assert_eq!(got, expected);
}

#[test]
fn boolean_logic_matches_its_golden_ast() {
    let got = parse(include_str!("../../../fixtures/queries/boolean_logic.txt"));
    let expected = Query {
        aggregate: Expr::Call {
            name: "sum".into(),
            args: vec![field(&["balance"])],
        },
        predicate: Some(Expr::Binary {
            op: BinaryOp::And,
            lhs: Box::new(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(Expr::Group(Box::new(Expr::Binary {
                    op: BinaryOp::Eq,
                    lhs: Box::new(field(&["account", "type"])),
                    rhs: Box::new(str_lit("asset")),
                }))),
            }),
            rhs: Box::new(Expr::Binary {
                op: BinaryOp::Eq,
                lhs: Box::new(field(&["account", "currency"])),
                rhs: Box::new(str_lit("KES")),
            }),
        }),
        group_by: None,
    };
    assert_eq!(got, expected);
}
