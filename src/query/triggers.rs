//! Plane A Safe Deterministic Trigger `WHEN` Guard AST & Row Diff Engine.
//!
//! Strictly Plane A: zero Plane B / AI / skills / MCP imports (Gate 1.1).
//!
//! Supports PostgreSQL-style trigger `WHEN` predicates such as:
//! - `NEW.status = 'overdue'`
//! - `OLD.status != NEW.status AND NEW.amount > 1000`
//! - `amount >= 500 AND note IS NOT NULL`
//! - `NEW.region IN ('us', 'eu')`
//!
//! Rejects subqueries, UDF/function calls, and arbitrary code deterministically.

use std::collections::BTreeSet;

use serde_json::{json, Map as JsonMap, Value as JsonValue};

use crate::contracts::{MutationOp, RowMap, TesseraError, TesseraResult};
use crate::schema::json_values_equal;

/// Operand in a trigger `WHEN` predicate.
#[derive(Debug, Clone, PartialEq)]
pub enum WhenOperand {
    NewCol(String),
    OldCol(String),
    /// Unqualified column resolves to `NEW.col` if present (INSERT/UPDATE), else `OLD.col` (DELETE).
    AutoCol(String),
    Literal(JsonValue),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhenCmpOp {
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
}

/// Safe declarative AST for trigger `WHEN` expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum WhenExpr {
    And(Box<WhenExpr>, Box<WhenExpr>),
    Or(Box<WhenExpr>, Box<WhenExpr>),
    Not(Box<WhenExpr>),
    Cmp {
        lhs: WhenOperand,
        op: WhenCmpOp,
        rhs: WhenOperand,
    },
    IsNull(WhenOperand),
    IsNotNull(WhenOperand),
    InList {
        lhs: WhenOperand,
        values: Vec<JsonValue>,
        negated: bool,
    },
    BoolLit(bool),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    LParen,
    RParen,
    Comma,
    Dot,
    Eq,
    Neq,
    Lt,
    Lte,
    Gt,
    Gte,
    Ident(String),
    Str(String),
    Num(String),
}

fn tokenize(input: &str) -> TesseraResult<Vec<Tok>> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '.' => {
                out.push(Tok::Dot);
                i += 1;
            }
            '=' => {
                out.push(Tok::Eq);
                i += 1;
            }
            '!' if i + 1 < chars.len() && chars[i + 1] == '=' => {
                out.push(Tok::Neq);
                i += 2;
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '>' {
                    out.push(Tok::Neq);
                    i += 2;
                } else if i + 1 < chars.len() && chars[i + 1] == '=' {
                    out.push(Tok::Lte);
                    i += 2;
                } else {
                    out.push(Tok::Lt);
                    i += 1;
                }
            }
            '>' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    out.push(Tok::Gte);
                    i += 2;
                } else {
                    out.push(Tok::Gt);
                    i += 1;
                }
            }
            '\'' => {
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '\'' {
                        if i + 1 < chars.len() && chars[i + 1] == '\'' {
                            s.push('\'');
                            i += 2;
                            continue;
                        }
                        closed = true;
                        i += 1;
                        break;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                if !closed {
                    return Err(TesseraError::InvalidInput(
                        "Unterminated string literal in trigger WHEN expression".into(),
                    ));
                }
                out.push(Tok::Str(s));
            }
            '-' if i + 1 < chars.len() && chars[i + 1].is_ascii_digit() => {
                let start = i;
                i += 1;
                let mut dot_seen = false;
                while i < chars.len()
                    && (chars[i].is_ascii_digit() || (!dot_seen && chars[i] == '.'))
                {
                    if chars[i] == '.' {
                        dot_seen = true;
                    }
                    i += 1;
                }
                out.push(Tok::Num(chars[start..i].iter().collect()));
            }
            ch if ch.is_ascii_digit() => {
                let start = i;
                let mut dot_seen = false;
                while i < chars.len()
                    && (chars[i].is_ascii_digit() || (!dot_seen && chars[i] == '.'))
                {
                    if chars[i] == '.' {
                        dot_seen = true;
                    }
                    i += 1;
                }
                out.push(Tok::Num(chars[start..i].iter().collect()));
            }
            ch if ch.is_ascii_alphabetic() || ch == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                out.push(Tok::Ident(chars[start..i].iter().collect()));
            }
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Unexpected character '{other}' in trigger WHEN expression"
                )));
            }
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        if self.pos < self.tokens.len() {
            let t = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn peek_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(s)) if s.eq_ignore_ascii_case(kw))
    }

    fn parse_or(&mut self) -> TesseraResult<WhenExpr> {
        let mut left = self.parse_and()?;
        while self.peek_kw("OR") {
            self.next();
            let right = self.parse_and()?;
            left = WhenExpr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> TesseraResult<WhenExpr> {
        let mut left = self.parse_not()?;
        while self.peek_kw("AND") {
            self.next();
            let right = self.parse_not()?;
            left = WhenExpr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn parse_not(&mut self) -> TesseraResult<WhenExpr> {
        if self.peek_kw("NOT") {
            self.next();
            let inner = self.parse_not()?;
            return Ok(WhenExpr::Not(Box::new(inner)));
        }
        self.parse_atom()
    }

    fn parse_atom(&mut self) -> TesseraResult<WhenExpr> {
        if matches!(self.peek(), Some(Tok::LParen)) {
            self.next();
            if self.peek_kw("SELECT") {
                return Err(TesseraError::InvalidInput(
                    "Subqueries are disallowed in trigger WHEN expressions".into(),
                ));
            }
            let inner = self.parse_or()?;
            if !matches!(self.next(), Some(Tok::RParen)) {
                return Err(TesseraError::InvalidInput(
                    "Expected ')' in trigger WHEN expression".into(),
                ));
            }
            return Ok(inner);
        }

        if self.peek_kw("TRUE") {
            self.next();
            return Ok(WhenExpr::BoolLit(true));
        }
        if self.peek_kw("FALSE") {
            self.next();
            return Ok(WhenExpr::BoolLit(false));
        }

        let lhs = self.parse_operand()?;

        // IS [NOT] NULL
        if self.peek_kw("IS") {
            self.next();
            let negated = if self.peek_kw("NOT") {
                self.next();
                true
            } else {
                false
            };
            if !self.peek_kw("NULL") {
                return Err(TesseraError::InvalidInput(
                    "Expected NULL after IS [NOT] in trigger WHEN expression".into(),
                ));
            }
            self.next();
            return Ok(if negated {
                WhenExpr::IsNotNull(lhs)
            } else {
                WhenExpr::IsNull(lhs)
            });
        }

        // [NOT] IN (...)
        let not_in = if self.peek_kw("NOT") {
            self.next();
            if !self.peek_kw("IN") {
                return Err(TesseraError::InvalidInput(
                    "Expected IN after NOT in trigger WHEN expression".into(),
                ));
            }
            true
        } else {
            false
        };

        if self.peek_kw("IN") {
            self.next();
            if !matches!(self.next(), Some(Tok::LParen)) {
                return Err(TesseraError::InvalidInput(
                    "Expected '(' after IN in trigger WHEN expression".into(),
                ));
            }
            if self.peek_kw("SELECT") {
                return Err(TesseraError::InvalidInput(
                    "Subqueries inside IN (...) are disallowed in trigger WHEN expressions".into(),
                ));
            }
            let mut values = Vec::new();
            loop {
                if matches!(self.peek(), Some(Tok::RParen)) {
                    self.next();
                    break;
                }
                values.push(self.parse_literal()?);
                match self.peek() {
                    Some(Tok::Comma) => {
                        self.next();
                    }
                    Some(Tok::RParen) => {
                        self.next();
                        break;
                    }
                    other => {
                        return Err(TesseraError::InvalidInput(format!(
                            "Expected ',' or ')' in IN list, found {other:?}"
                        )));
                    }
                }
            }
            return Ok(WhenExpr::InList {
                lhs,
                values,
                negated: not_in,
            });
        }

        let op = match self.next() {
            Some(Tok::Eq) => WhenCmpOp::Eq,
            Some(Tok::Neq) => WhenCmpOp::Neq,
            Some(Tok::Lt) => WhenCmpOp::Lt,
            Some(Tok::Lte) => WhenCmpOp::Lte,
            Some(Tok::Gt) => WhenCmpOp::Gt,
            Some(Tok::Gte) => WhenCmpOp::Gte,
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Expected comparison operator (=, !=, <, <=, >, >=, IN, IS NULL), found {other:?}"
                )));
            }
        };
        let rhs = self.parse_operand()?;
        Ok(WhenExpr::Cmp { lhs, op, rhs })
    }

    fn parse_operand(&mut self) -> TesseraResult<WhenOperand> {
        match self.peek().cloned() {
            Some(Tok::Str(_)) | Some(Tok::Num(_)) => {
                Ok(WhenOperand::Literal(self.parse_literal()?))
            }
            Some(Tok::Ident(ref s))
                if s.eq_ignore_ascii_case("TRUE")
                    || s.eq_ignore_ascii_case("FALSE")
                    || s.eq_ignore_ascii_case("NULL") =>
            {
                Ok(WhenOperand::Literal(self.parse_literal()?))
            }
            Some(Tok::Ident(ident)) => {
                self.next();
                if matches!(self.peek(), Some(Tok::LParen)) {
                    return Err(TesseraError::InvalidInput(format!(
                        "Function/UDF calls like '{ident}(...)' are disallowed in trigger WHEN expressions"
                    )));
                }
                if matches!(self.peek(), Some(Tok::Dot)) {
                    self.next();
                    let col = match self.next() {
                        Some(Tok::Ident(c)) => c,
                        other => {
                            return Err(TesseraError::InvalidInput(format!(
                                "Expected column name after '{ident}.', found {other:?}"
                            )));
                        }
                    };
                    if matches!(self.peek(), Some(Tok::LParen)) {
                        return Err(TesseraError::InvalidInput(
                            "Function/UDF calls are disallowed in trigger WHEN expressions".into(),
                        ));
                    }
                    if ident.eq_ignore_ascii_case("NEW") {
                        return Ok(WhenOperand::NewCol(col));
                    }
                    if ident.eq_ignore_ascii_case("OLD") {
                        return Ok(WhenOperand::OldCol(col));
                    }
                    return Err(TesseraError::InvalidInput(format!(
                        "Unknown qualifier '{ident}.'; only NEW.<col> and OLD.<col> are supported"
                    )));
                }
                Ok(WhenOperand::AutoCol(ident))
            }
            other => Err(TesseraError::InvalidInput(format!(
                "Expected column reference or literal in trigger WHEN expression, found {other:?}"
            ))),
        }
    }

    fn parse_literal(&mut self) -> TesseraResult<JsonValue> {
        match self.next() {
            Some(Tok::Str(s)) => Ok(JsonValue::String(s)),
            Some(Tok::Num(n)) => {
                if let Ok(i) = n.parse::<i64>() {
                    Ok(JsonValue::from(i))
                } else if let Ok(f) = n.parse::<f64>() {
                    serde_json::Number::from_f64(f)
                        .map(JsonValue::Number)
                        .ok_or_else(|| {
                            TesseraError::InvalidInput(format!("Invalid float literal '{n}'"))
                        })
                } else {
                    Err(TesseraError::InvalidInput(format!(
                        "Invalid numeric literal '{n}'"
                    )))
                }
            }
            Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("TRUE") => Ok(JsonValue::Bool(true)),
            Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("FALSE") => Ok(JsonValue::Bool(false)),
            Some(Tok::Ident(s)) if s.eq_ignore_ascii_case("NULL") => Ok(JsonValue::Null),
            other => Err(TesseraError::InvalidInput(format!(
                "Expected literal in trigger WHEN expression, found {other:?}"
            ))),
        }
    }
}

/// Parses and validates a deterministic trigger `WHEN` expression into a safe AST.
pub fn parse_when_expr(raw: &str) -> TesseraResult<WhenExpr> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(WhenExpr::BoolLit(true));
    }
    let tokens = tokenize(trimmed)?;
    if tokens.is_empty() {
        return Ok(WhenExpr::BoolLit(true));
    }
    let mut parser = Parser { tokens, pos: 0 };
    let ast = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(TesseraError::InvalidInput(format!(
            "Unexpected trailing token in trigger WHEN expression: {:?}",
            parser.tokens[parser.pos]
        )));
    }
    Ok(ast)
}

fn lookup_col(row: Option<&RowMap>, col: &str) -> JsonValue {
    let Some(r) = row else {
        return JsonValue::Null;
    };
    if let Some(v) = r.get(col) {
        return v.clone();
    }
    r.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(col))
        .map(|(_, v)| v.clone())
        .unwrap_or(JsonValue::Null)
}

fn eval_operand(op: &WhenOperand, old_row: Option<&RowMap>, new_row: Option<&RowMap>) -> JsonValue {
    match op {
        WhenOperand::NewCol(c) => lookup_col(new_row, c),
        WhenOperand::OldCol(c) => lookup_col(old_row, c),
        WhenOperand::AutoCol(c) => {
            if new_row.is_some() {
                lookup_col(new_row, c)
            } else {
                lookup_col(old_row, c)
            }
        }
        WhenOperand::Literal(v) => v.clone(),
    }
}

fn compare_json_values(a: &JsonValue, b: &JsonValue) -> Option<std::cmp::Ordering> {
    match (a, b) {
        (JsonValue::Number(na), JsonValue::Number(nb)) => {
            if let (Some(ia), Some(ib)) = (na.as_i64(), nb.as_i64()) {
                return Some(ia.cmp(&ib));
            }
            na.as_f64()
                .zip(nb.as_f64())
                .and_then(|(fa, fb)| fa.partial_cmp(&fb))
        }
        (JsonValue::String(sa), JsonValue::String(sb)) => Some(sa.cmp(sb)),
        (JsonValue::Bool(ba), JsonValue::Bool(bb)) => Some(ba.cmp(bb)),
        _ => None,
    }
}

/// Evaluates a parsed `WhenExpr` deterministically against `(old_row, new_row)`.
pub fn eval_when_expr(expr: &WhenExpr, old_row: Option<&RowMap>, new_row: Option<&RowMap>) -> bool {
    match expr {
        WhenExpr::BoolLit(b) => *b,
        WhenExpr::And(a, b) => {
            eval_when_expr(a, old_row, new_row) && eval_when_expr(b, old_row, new_row)
        }
        WhenExpr::Or(a, b) => {
            eval_when_expr(a, old_row, new_row) || eval_when_expr(b, old_row, new_row)
        }
        WhenExpr::Not(a) => !eval_when_expr(a, old_row, new_row),
        WhenExpr::IsNull(op) => eval_operand(op, old_row, new_row).is_null(),
        WhenExpr::IsNotNull(op) => !eval_operand(op, old_row, new_row).is_null(),
        WhenExpr::InList {
            lhs,
            values,
            negated,
        } => {
            let lv = eval_operand(lhs, old_row, new_row);
            if lv.is_null() {
                return false;
            }
            let found = values.iter().any(|rv| json_values_equal(&lv, rv));
            if *negated {
                !found
            } else {
                found
            }
        }
        WhenExpr::Cmp { lhs, op, rhs } => {
            let lv = eval_operand(lhs, old_row, new_row);
            let rv = eval_operand(rhs, old_row, new_row);
            if lv.is_null() || rv.is_null() {
                return false;
            }
            match op {
                WhenCmpOp::Eq => json_values_equal(&lv, &rv),
                WhenCmpOp::Neq => !json_values_equal(&lv, &rv),
                WhenCmpOp::Lt => compare_json_values(&lv, &rv).is_some_and(|o| o.is_lt()),
                WhenCmpOp::Lte => compare_json_values(&lv, &rv).is_some_and(|o| o.is_le()),
                WhenCmpOp::Gt => compare_json_values(&lv, &rv).is_some_and(|o| o.is_gt()),
                WhenCmpOp::Gte => compare_json_values(&lv, &rv).is_some_and(|o| o.is_ge()),
            }
        }
    }
}

/// Computes an exact field-level before/after diff map for audit logs and outbound webhooks.
///
/// - For `UPDATE`: includes ONLY columns whose value changed (`{ "col": { "old": ..., "new": ... } }`).
/// - For `INSERT`: includes all inserted columns (`{ "col": { "old": null, "new": ... } }`).
/// - For `DELETE`: includes all deleted columns (`{ "col": { "old": ..., "new": null } }`).
pub fn compute_row_diff(
    op: MutationOp,
    old_row: Option<&RowMap>,
    new_row: Option<&RowMap>,
) -> JsonMap<String, JsonValue> {
    let mut diff = JsonMap::new();
    match op {
        MutationOp::Insert => {
            if let Some(nr) = new_row {
                for (k, v) in nr {
                    diff.insert(k.clone(), json!({ "old": JsonValue::Null, "new": v }));
                }
            }
        }
        MutationOp::Delete => {
            if let Some(or) = old_row {
                for (k, v) in or {
                    diff.insert(k.clone(), json!({ "old": v, "new": JsonValue::Null }));
                }
            }
        }
        MutationOp::Update => {
            let mut keys: BTreeSet<String> = BTreeSet::new();
            if let Some(or) = old_row {
                keys.extend(or.keys().cloned());
            }
            if let Some(nr) = new_row {
                keys.extend(nr.keys().cloned());
            }
            for k in keys {
                let ov = old_row
                    .and_then(|m| m.get(&k))
                    .cloned()
                    .unwrap_or(JsonValue::Null);
                let nv = new_row
                    .and_then(|m| m.get(&k))
                    .cloned()
                    .unwrap_or(JsonValue::Null);
                if !json_values_equal(&ov, &nv) {
                    diff.insert(k, json!({ "old": ov, "new": nv }));
                }
            }
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pairs: &[(&str, JsonValue)]) -> RowMap {
        let mut m = RowMap::new();
        for (k, v) in pairs {
            m.insert((*k).to_string(), v.clone());
        }
        m
    }

    #[test]
    fn when_expr_parses_evaluates_new_old_and_rejects_udfs_and_subqueries() {
        let old_r = row(&[
            ("status", json!("pending")),
            ("amount", json!(500)),
            ("note", JsonValue::Null),
        ]);
        let new_r = row(&[
            ("status", json!("overdue")),
            ("amount", json!(1500)),
            ("note", json!("escalated")),
        ]);

        let e1 = parse_when_expr("OLD.status != NEW.status AND NEW.amount > 1000").unwrap();
        assert!(eval_when_expr(&e1, Some(&old_r), Some(&new_r)));

        let e2 = parse_when_expr("amount > 1000 AND status IN ('overdue', 'disputed')").unwrap();
        assert!(eval_when_expr(&e2, Some(&old_r), Some(&new_r)));
        assert!(!eval_when_expr(
            &e2,
            None,
            Some(&row(&[
                ("status", json!("overdue")),
                ("amount", json!(500))
            ]))
        ));

        let e3 = parse_when_expr("OLD.note IS NULL AND NEW.note IS NOT NULL").unwrap();
        assert!(eval_when_expr(&e3, Some(&old_r), Some(&new_r)));

        // Must reject UDFs, subqueries, and unknown qualifiers
        assert!(parse_when_expr("lower(NEW.status) = 'overdue'").is_err());
        assert!(parse_when_expr("NEW.id IN (SELECT id FROM invoices)").is_err());
        assert!(parse_when_expr("FOO.status = 'paid'").is_err());
    }

    #[test]
    fn compute_row_diff_captures_only_changed_columns_on_update() {
        let old_r = row(&[
            ("id", json!("inv-1")),
            ("status", json!("pending")),
            ("amount", json!(100)),
        ]);
        let new_r = row(&[
            ("id", json!("inv-1")),
            ("status", json!("paid")),
            ("amount", json!(100)),
        ]);
        let diff = compute_row_diff(MutationOp::Update, Some(&old_r), Some(&new_r));
        assert_eq!(diff.len(), 1);
        assert_eq!(
            diff.get("status"),
            Some(&json!({ "old": "pending", "new": "paid" }))
        );
    }
}
