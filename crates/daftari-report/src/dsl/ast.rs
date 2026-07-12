use daftari_core::Date;

/// A literal value in DSL source: an integer, a date, or a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal {
    /// An integer literal.
    Int(i128),
    /// A date literal.
    Date(Date),
    /// A string literal, escapes already resolved.
    Str(String),
}

/// A binary comparison or boolean-combining operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// `==`
    Eq,
    /// `!=`
    NotEq,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `<=`
    LtEq,
    /// `>=`
    GtEq,
    /// `and`
    And,
    /// `or`
    Or,
    /// `in`, membership or inclusive range depending on the RHS `Range`
    /// node's arity (see [`crate::dsl::Expr::Range`]).
    In,
}

/// A unary operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// `not`
    Not,
}

/// A parsed DSL expression.
///
/// `Range` represents the bracketed list following `in` (`in [a, b, ...]`),
/// whatever its arity — a two-element `in [low, high]` and a many-element
/// `in [a, b, c]` share this same node. The two-element case is evaluated as
/// an inclusive range and any other arity as set membership; the parser does
/// not disambiguate that itself, since it depends on the evaluated type of
/// the elements, not their syntax. Inclusivity for the range case is a fixed
/// grammar convention — there is no exclusive-range syntax — matching the
/// inclusive-both-ends convention used everywhere else in this codebase
/// (dates, periods, balance windows), so it needs no field of its own to
/// record something the grammar never varies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    /// A literal value.
    Literal(Literal),
    /// A dotted field path, e.g. `account.type` is `["account", "type"]`.
    Field(Vec<String>),
    /// A binary operation.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// The left operand.
        lhs: Box<Expr>,
        /// The right operand.
        rhs: Box<Expr>,
    },
    /// A unary operation.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// The operand.
        expr: Box<Expr>,
    },
    /// A function call, e.g. `sum(balance)`.
    Call {
        /// The function name.
        name: String,
        /// The call's arguments, in source order.
        args: Vec<Expr>,
    },
    /// The bracketed list following `in`. See the [`Expr`] doc for how arity
    /// determines its evaluated meaning.
    Range(Vec<Expr>),
    /// A parenthesized subexpression, kept as its own node rather than
    /// flattened away so the AST reflects the source's own grouping.
    Group(Box<Expr>),
}

/// A full report query: `<aggregate> [where <predicate>] [group by <field>]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// The aggregate call, e.g. `sum(balance)` or `count(entry)`.
    pub aggregate: Expr,
    /// The `where` clause's predicate, if present.
    pub predicate: Option<Expr>,
    /// The dotted field path after `group by`, if present.
    pub group_by: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_node_can_be_constructed() {
        let expr = Expr::Literal(Literal::Int(42));
        assert_eq!(expr, Expr::Literal(Literal::Int(42)));
    }

    #[test]
    fn a_field_node_holds_a_dotted_path() {
        let expr = Expr::Field(vec!["account".into(), "type".into()]);
        assert_eq!(
            expr,
            Expr::Field(vec!["account".to_string(), "type".to_string()])
        );
    }

    #[test]
    fn a_binary_node_can_be_constructed() {
        let expr = Expr::Binary {
            op: BinaryOp::Eq,
            lhs: Box::new(Expr::Field(vec!["account".into(), "type".into()])),
            rhs: Box::new(Expr::Literal(Literal::Str("expense".into()))),
        };
        assert!(matches!(
            expr,
            Expr::Binary {
                op: BinaryOp::Eq,
                ..
            }
        ));
    }

    #[test]
    fn a_unary_node_can_be_constructed() {
        let expr = Expr::Unary {
            op: UnaryOp::Not,
            expr: Box::new(Expr::Literal(Literal::Int(1))),
        };
        assert!(matches!(
            expr,
            Expr::Unary {
                op: UnaryOp::Not,
                ..
            }
        ));
    }

    #[test]
    fn a_call_node_holds_a_name_and_args() {
        let expr = Expr::Call {
            name: "sum".into(),
            args: vec![Expr::Field(vec!["balance".into()])],
        };
        assert!(
            matches!(expr, Expr::Call { ref name, ref args } if name == "sum" && args.len() == 1)
        );
    }

    #[test]
    fn a_range_node_holds_its_bounds() {
        let expr = Expr::Range(vec![
            Expr::Literal(Literal::Int(1000)),
            Expr::Literal(Literal::Int(1010)),
        ]);
        assert!(matches!(expr, Expr::Range(bounds) if bounds.len() == 2));
    }

    #[test]
    fn a_group_node_wraps_a_subexpression_without_flattening() {
        let expr = Expr::Group(Box::new(Expr::Literal(Literal::Int(1))));
        assert_eq!(expr, Expr::Group(Box::new(Expr::Literal(Literal::Int(1)))));
    }
}
