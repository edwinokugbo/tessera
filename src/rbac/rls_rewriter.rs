use std::sync::Arc;

use datafusion::arrow::datatypes::DataType as ArrowDataType;
use datafusion::common::tree_node::Transformed;
use datafusion::common::{Column, DFSchema, DataFusionError, ScalarValue};
use datafusion::logical_expr::{col, lit, Expr, Filter, LogicalPlan};
use serde_json::Value as JsonValue;

use crate::contracts::{
    is_system_table, PolicyExpr, PolicyOp, RlsPolicy, RlsRewriter, RowMap, SessionClaims,
    TesseraError, TesseraResult,
};
use crate::schema::json_values_equal;

// ============================================================================
// Restricted v0.1 RLS Policy Expression Parser (Zero Subqueries / Zero UDFs)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    Claim(String),
    StringLit(String),
    NumberLit(String),
    Eq,
    NotEq,
    LParen,
    RParen,
    Comma,
}

fn tokenize_policy(input: &str) -> TesseraResult<Vec<Token>> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '=' => {
                tokens.push(Token::Eq);
                i += 1;
            }
            '!' => {
                if i + 1 < chars.len() && chars[i + 1] == '=' {
                    tokens.push(Token::NotEq);
                    i += 2;
                } else {
                    return Err(TesseraError::InvalidInput(
                        "Unexpected '!' in RLS policy expression".into(),
                    ));
                }
            }
            '<' => {
                if i + 1 < chars.len() && chars[i + 1] == '>' {
                    tokens.push(Token::NotEq);
                    i += 2;
                } else {
                    return Err(TesseraError::InvalidInput(
                        "Unsupported operator '<' in v0.1 RLS policy expression".into(),
                    ));
                }
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            ',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            '\'' => {
                i += 1;
                let mut buf = String::new();
                let mut closed = false;
                while i < chars.len() {
                    if chars[i] == '\'' {
                        if i + 1 < chars.len() && chars[i + 1] == '\'' {
                            buf.push('\'');
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        buf.push(chars[i]);
                        i += 1;
                    }
                }
                if !closed {
                    return Err(TesseraError::InvalidInput(
                        "Unterminated string literal in RLS policy expression".into(),
                    ));
                }
                tokens.push(Token::StringLit(buf));
            }
            ':' => {
                i += 1;
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let raw: String = chars[start..i].iter().collect();
                if raw.is_empty() || !raw.starts_with("auth_") {
                    return Err(TesseraError::InvalidInput(format!(
                        "Invalid session claim ':{}' in RLS policy (must start with ':auth_')",
                        raw
                    )));
                }
                let claim_key = match raw.as_str() {
                    "auth_uid" => "auth_uid".to_string(),
                    "auth_role" => "auth_role".to_string(),
                    other => other.trim_start_matches("auth_").to_string(),
                };
                if claim_key.is_empty() {
                    return Err(TesseraError::InvalidInput(
                        "Empty custom session claim name ':auth_' in RLS policy".into(),
                    ));
                }
                tokens.push(Token::Claim(claim_key));
            }
            c if c.is_ascii_digit()
                || (c == '-' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) =>
            {
                let start = i;
                if c == '-' {
                    i += 1;
                }
                let mut seen_dot = false;
                while i < chars.len()
                    && (chars[i].is_ascii_digit() || (chars[i] == '.' && !seen_dot))
                {
                    if chars[i] == '.' {
                        seen_dot = true;
                    }
                    i += 1;
                }
                let num: String = chars[start..i].iter().collect();
                tokens.push(Token::NumberLit(num));
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                tokens.push(Token::Ident(word));
            }
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Disallowed character '{other}' in v0.1 RLS policy expression"
                )));
            }
        }
    }

    Ok(tokens)
}

struct PolicyParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl PolicyParser {
    fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn peek_keyword(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(Token::Ident(s)) if s.eq_ignore_ascii_case(kw))
    }

    fn parse_or(&mut self) -> TesseraResult<PolicyExpr> {
        let mut lhs = self.parse_and()?;
        while self.peek_keyword("OR") {
            self.next();
            let rhs = self.parse_and()?;
            lhs = PolicyExpr::Or(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> TesseraResult<PolicyExpr> {
        let mut lhs = self.parse_primary()?;
        while self.peek_keyword("AND") {
            self.next();
            let rhs = self.parse_primary()?;
            lhs = PolicyExpr::And(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_primary(&mut self) -> TesseraResult<PolicyExpr> {
        if matches!(self.peek(), Some(Token::LParen)) {
            self.next();
            let inner = self.parse_or()?;
            match self.next() {
                Some(Token::RParen) => return Ok(inner),
                _ => {
                    return Err(TesseraError::InvalidInput(
                        "Missing closing ')' in RLS policy expression".into(),
                    ))
                }
            }
        }

        if self.peek_keyword("FALSE") {
            self.next();
            return Ok(PolicyExpr::AlwaysFalse);
        }

        // Reject forbidden SQL keywords (subqueries, EXISTS, etc.)
        if let Some(Token::Ident(kw)) = self.peek() {
            let upper = kw.to_ascii_uppercase();
            if matches!(
                upper.as_str(),
                "SELECT" | "EXISTS" | "NOT" | "FROM" | "WHERE" | "UNION"
            ) {
                return Err(TesseraError::InvalidInput(format!(
                    "Disallowed construct '{kw}' in v0.1 RLS policy expression (subqueries and UDFs are forbidden)"
                )));
            }
        }

        // Allow claim on LHS (e.g., :auth_uid = owner_id)
        if let Some(Token::Claim(claim_key)) = self.peek().cloned() {
            self.next();
            let op = self.next().ok_or_else(|| {
                TesseraError::InvalidInput("Expected '=' or '!=' after claim in RLS policy".into())
            })?;
            let col = match self.next() {
                Some(Token::Ident(c)) => c,
                _ => {
                    return Err(TesseraError::InvalidInput(
                        "Expected column name on right-hand side of RLS policy comparison".into(),
                    ))
                }
            };
            return match op {
                Token::Eq => Ok(PolicyExpr::EqClaim {
                    column: col,
                    claim_key,
                }),
                Token::NotEq => Ok(PolicyExpr::NeqClaim {
                    column: col,
                    claim_key,
                }),
                _ => Err(TesseraError::InvalidInput(
                    "Only '=' and '!=' are supported when claim is on the left-hand side".into(),
                )),
            };
        }

        let column = match self.next() {
            Some(Token::Ident(col_name)) => col_name,
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Expected column name in RLS policy expression, found {other:?}"
                )))
            }
        };

        // Reject UDF calls like `lower(owner_id)`
        if matches!(self.peek(), Some(Token::LParen)) {
            return Err(TesseraError::InvalidInput(format!(
                "Function/UDF calls such as '{column}(...)' are disallowed in v0.1 RLS policies"
            )));
        }

        // IS NULL / IS NOT NULL
        if self.peek_keyword("IS") {
            self.next();
            if self.peek_keyword("NOT") {
                self.next();
                if self.peek_keyword("NULL") {
                    self.next();
                    return Ok(PolicyExpr::IsNotNull { column });
                }
                return Err(TesseraError::InvalidInput(
                    "Expected NULL after IS NOT in RLS policy".into(),
                ));
            } else if self.peek_keyword("NULL") {
                self.next();
                return Ok(PolicyExpr::IsNull { column });
            } else {
                return Err(TesseraError::InvalidInput(
                    "Expected NULL or NOT NULL after IS in RLS policy".into(),
                ));
            }
        }

        // IN (:auth_claim) or IN ('a', 'b', ...)
        if self.peek_keyword("IN") {
            self.next();
            // Support `col IN :auth_list` as shorthand as well as `col IN (:auth_list)`
            if let Some(Token::Claim(claim_key)) = self.peek().cloned() {
                self.next();
                return Ok(PolicyExpr::InClaimList { column, claim_key });
            }
            if !matches!(self.next(), Some(Token::LParen)) {
                return Err(TesseraError::InvalidInput(
                    "Expected '(' after IN in RLS policy expression".into(),
                ));
            }
            if self.peek_keyword("SELECT") {
                return Err(TesseraError::InvalidInput(
                    "Subqueries inside IN (...) are disallowed in v0.1 RLS policies".into(),
                ));
            }
            if let Some(Token::Claim(claim_key)) = self.peek().cloned() {
                self.next();
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err(TesseraError::InvalidInput(
                        "Expected ')' after claim in IN (:auth_...)".into(),
                    ));
                }
                return Ok(PolicyExpr::InClaimList { column, claim_key });
            }

            let mut literals = Vec::new();
            loop {
                if matches!(self.peek(), Some(Token::RParen)) {
                    self.next();
                    break;
                }
                let lit_val = self.parse_literal()?;
                literals.push(lit_val);
                match self.peek() {
                    Some(Token::Comma) => {
                        self.next();
                    }
                    Some(Token::RParen) => {
                        self.next();
                        break;
                    }
                    other => {
                        return Err(TesseraError::InvalidInput(format!(
                            "Expected ',' or ')' in IN list, found {other:?}"
                        )))
                    }
                }
            }

            let mut combined: Option<PolicyExpr> = None;
            for v in literals {
                let eq = PolicyExpr::EqLiteral {
                    column: column.clone(),
                    value: v,
                };
                combined = Some(match combined {
                    Some(prev) => PolicyExpr::Or(Box::new(prev), Box::new(eq)),
                    None => eq,
                });
            }
            return Ok(combined.unwrap_or(PolicyExpr::AlwaysFalse));
        }

        // = or !=
        let is_eq = match self.next() {
            Some(Token::Eq) => true,
            Some(Token::NotEq) => false,
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Expected '=', '!=', 'IN', or 'IS [NOT] NULL' after column '{column}', found {other:?}"
                )))
            }
        };

        if let Some(Token::Claim(claim_key)) = self.peek().cloned() {
            self.next();
            return Ok(if is_eq {
                PolicyExpr::EqClaim { column, claim_key }
            } else {
                PolicyExpr::NeqClaim { column, claim_key }
            });
        }

        let value = self.parse_literal()?;
        Ok(if is_eq {
            PolicyExpr::EqLiteral { column, value }
        } else {
            PolicyExpr::NeqLiteral { column, value }
        })
    }

    fn parse_literal(&mut self) -> TesseraResult<JsonValue> {
        match self.next() {
            Some(Token::StringLit(s)) => Ok(JsonValue::String(s)),
            Some(Token::NumberLit(n)) => {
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
                        "Invalid number literal '{n}'"
                    )))
                }
            }
            Some(Token::Ident(ident)) if ident.eq_ignore_ascii_case("true") => {
                Ok(JsonValue::Bool(true))
            }
            Some(Token::Ident(ident)) if ident.eq_ignore_ascii_case("false") => {
                Ok(JsonValue::Bool(false))
            }
            other => Err(TesseraError::InvalidInput(format!(
                "Expected literal value or ':auth_*' claim in RLS policy, found {other:?}"
            ))),
        }
    }
}

/// Parses a declarative v0.1 RLS policy expression string into a restricted `PolicyExpr` AST.
///
/// Supports `=`, `!=`, `<>`, `IN`, `AND`, `OR`, `IS NULL`, `IS NOT NULL` with `:auth_uid`,
/// `:auth_role`, `:auth_<custom>` session claims and scalar literals. Explicitly rejects
/// subqueries (`SELECT`, `EXISTS`) and UDFs.
pub fn parse_policy_expr(expr: &str) -> TesseraResult<PolicyExpr> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(TesseraError::InvalidInput(
            "RLS policy expression cannot be empty".into(),
        ));
    }
    let tokens = tokenize_policy(trimmed)?;
    if tokens.is_empty() {
        return Err(TesseraError::InvalidInput(
            "RLS policy expression cannot be empty".into(),
        ));
    }
    let mut parser = PolicyParser::new(tokens);
    let ast = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(TesseraError::InvalidInput(format!(
            "Unexpected trailing token {:?} in RLS policy expression '{trimmed}'",
            parser.tokens[parser.pos]
        )));
    }
    Ok(ast)
}

// ============================================================================
// Plane A Row-Level Security DataFusion LogicalPlan Rewriter & WITH CHECK
// ============================================================================

/// Deterministic Plane A Row-Level Security rewriter for DataFusion `LogicalPlan`s
/// and `WITH CHECK` mutation evaluator.
#[derive(Debug, Default, Clone, Copy)]
pub struct RlsPlanRewriter;

impl RlsPlanRewriter {
    pub fn new() -> Self {
        Self
    }

    fn resolve_claim_json(claims: &SessionClaims, key: &str) -> Option<JsonValue> {
        match key {
            "auth_uid" | "uid" => Some(JsonValue::String(claims.user_id.clone())),
            "auth_role" | "role" => Some(JsonValue::String(claims.role_id.clone())),
            other => claims
                .custom
                .get(other)
                .or_else(|| {
                    other
                        .strip_prefix("auth_")
                        .and_then(|stripped| claims.custom.get(stripped))
                })
                .or_else(|| claims.custom.get(&format!("auth_{other}")))
                .cloned(),
        }
    }

    fn resolve_column<'a>(
        schema: &'a DFSchema,
        column_name: &str,
        table_name: &str,
        role_id: &str,
    ) -> TesseraResult<(Column, &'a ArrowDataType)> {
        for (qualifier, field) in schema.iter() {
            if field.name().eq_ignore_ascii_case(column_name) {
                let col_ref = Column::from((qualifier, field));
                return Ok((col_ref, field.data_type()));
            }
        }
        Err(TesseraError::RlsDenied {
            table: table_name.to_string(),
            role_id: role_id.to_string(),
            reason: format!(
                "RLS policy references unknown column '{column_name}' on table '{table_name}'"
            ),
        })
    }

    fn json_to_scalar_for_type(val: &JsonValue, target_ty: &ArrowDataType) -> Option<ScalarValue> {
        match target_ty {
            ArrowDataType::Utf8 | ArrowDataType::LargeUtf8 | ArrowDataType::Utf8View => match val {
                JsonValue::String(s) => Some(ScalarValue::Utf8(Some(s.clone()))),
                JsonValue::Number(n) => Some(ScalarValue::Utf8(Some(n.to_string()))),
                JsonValue::Bool(b) => Some(ScalarValue::Utf8(Some(b.to_string()))),
                _ => None,
            },
            ArrowDataType::Int64 => match val {
                JsonValue::Number(n) => n.as_i64().map(|i| ScalarValue::Int64(Some(i))),
                JsonValue::String(s) => s
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .map(|i| ScalarValue::Int64(Some(i))),
                _ => None,
            },
            ArrowDataType::Int32 => match val {
                JsonValue::Number(n) => n
                    .as_i64()
                    .and_then(|i| i32::try_from(i).ok())
                    .map(|i| ScalarValue::Int32(Some(i))),
                JsonValue::String(s) => s
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .map(|i| ScalarValue::Int32(Some(i))),
                _ => None,
            },
            ArrowDataType::Float64 => match val {
                JsonValue::Number(n) => n.as_f64().map(|f| ScalarValue::Float64(Some(f))),
                JsonValue::String(s) => s
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .map(|f| ScalarValue::Float64(Some(f))),
                _ => None,
            },
            ArrowDataType::Boolean => match val {
                JsonValue::Bool(b) => Some(ScalarValue::Boolean(Some(*b))),
                JsonValue::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                    "true" | "1" => Some(ScalarValue::Boolean(Some(true))),
                    "false" | "0" => Some(ScalarValue::Boolean(Some(false))),
                    _ => None,
                },
                _ => None,
            },
            _ => match val {
                JsonValue::String(s) => Some(ScalarValue::Utf8(Some(s.clone()))),
                JsonValue::Number(n) => {
                    if let Some(i) = n.as_i64() {
                        Some(ScalarValue::Int64(Some(i)))
                    } else {
                        n.as_f64().map(|f| ScalarValue::Float64(Some(f)))
                    }
                }
                JsonValue::Bool(b) => Some(ScalarValue::Boolean(Some(*b))),
                _ => None,
            },
        }
    }

    fn compile_expr(
        policy_expr: &PolicyExpr,
        claims: &SessionClaims,
        schema: &DFSchema,
        table_name: &str,
    ) -> TesseraResult<Expr> {
        match policy_expr {
            PolicyExpr::EqClaim { column, claim_key } => {
                let (col_ref, col_ty) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                let Some(claim_val) = Self::resolve_claim_json(claims, claim_key) else {
                    return Ok(lit(false));
                };
                let Some(scalar) = Self::json_to_scalar_for_type(&claim_val, col_ty) else {
                    return Ok(lit(false));
                };
                Ok(col(col_ref).eq(lit(scalar)))
            }
            PolicyExpr::NeqClaim { column, claim_key } => {
                let (col_ref, col_ty) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                let Some(claim_val) = Self::resolve_claim_json(claims, claim_key) else {
                    return Ok(lit(false));
                };
                let Some(scalar) = Self::json_to_scalar_for_type(&claim_val, col_ty) else {
                    return Ok(lit(false));
                };
                Ok(col(col_ref).not_eq(lit(scalar)))
            }
            PolicyExpr::EqLiteral { column, value } => {
                let (col_ref, col_ty) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                let Some(scalar) = Self::json_to_scalar_for_type(value, col_ty) else {
                    return Ok(lit(false));
                };
                Ok(col(col_ref).eq(lit(scalar)))
            }
            PolicyExpr::NeqLiteral { column, value } => {
                let (col_ref, col_ty) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                let Some(scalar) = Self::json_to_scalar_for_type(value, col_ty) else {
                    return Ok(lit(false));
                };
                Ok(col(col_ref).not_eq(lit(scalar)))
            }
            PolicyExpr::InClaimList { column, claim_key } => {
                let (col_ref, col_ty) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                let Some(claim_val) = Self::resolve_claim_json(claims, claim_key) else {
                    return Ok(lit(false));
                };
                let raw_items: Vec<JsonValue> = match claim_val {
                    JsonValue::Array(arr) => arr,
                    JsonValue::String(csv) => csv
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(|s| JsonValue::String(s.to_string()))
                        .collect(),
                    other => vec![other],
                };
                let list_exprs: Vec<Expr> = raw_items
                    .iter()
                    .filter_map(|item| Self::json_to_scalar_for_type(item, col_ty).map(lit))
                    .collect();
                if list_exprs.is_empty() {
                    return Ok(lit(false));
                }
                Ok(col(col_ref).in_list(list_exprs, false))
            }
            PolicyExpr::IsNull { column } => {
                let (col_ref, _) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                Ok(col(col_ref).is_null())
            }
            PolicyExpr::IsNotNull { column } => {
                let (col_ref, _) =
                    Self::resolve_column(schema, column, table_name, &claims.role_id)?;
                Ok(col(col_ref).is_not_null())
            }
            PolicyExpr::And(lhs, rhs) => {
                let l = Self::compile_expr(lhs, claims, schema, table_name)?;
                let r = Self::compile_expr(rhs, claims, schema, table_name)?;
                Ok(l.and(r))
            }
            PolicyExpr::Or(lhs, rhs) => {
                let l = Self::compile_expr(lhs, claims, schema, table_name)?;
                let r = Self::compile_expr(rhs, claims, schema, table_name)?;
                Ok(l.or(r))
            }
            PolicyExpr::AlwaysFalse => Ok(lit(false)),
        }
    }

    fn eval_row_expr(expr: &PolicyExpr, claims: &SessionClaims, row: &RowMap) -> bool {
        let lookup_col = |name: &str| -> Option<&JsonValue> {
            row.get(name).or_else(|| {
                row.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v)
            })
        };

        match expr {
            PolicyExpr::EqClaim { column, claim_key } => {
                let Some(expected) = Self::resolve_claim_json(claims, claim_key) else {
                    return false;
                };
                match lookup_col(column) {
                    Some(actual) if !actual.is_null() => values_match_claim(actual, &expected),
                    _ => false,
                }
            }
            PolicyExpr::NeqClaim { column, claim_key } => {
                let Some(expected) = Self::resolve_claim_json(claims, claim_key) else {
                    return false;
                };
                match lookup_col(column) {
                    Some(actual) if !actual.is_null() => !values_match_claim(actual, &expected),
                    _ => false,
                }
            }
            PolicyExpr::EqLiteral { column, value } => match lookup_col(column) {
                Some(actual) if !actual.is_null() => values_match_claim(actual, value),
                _ => false,
            },
            PolicyExpr::NeqLiteral { column, value } => match lookup_col(column) {
                Some(actual) if !actual.is_null() => !values_match_claim(actual, value),
                _ => false,
            },
            PolicyExpr::InClaimList { column, claim_key } => {
                let Some(actual) = lookup_col(column) else {
                    return false;
                };
                if actual.is_null() {
                    return false;
                }
                let Some(claim_val) = Self::resolve_claim_json(claims, claim_key) else {
                    return false;
                };
                match claim_val {
                    JsonValue::Array(arr) => {
                        arr.iter().any(|item| values_match_claim(actual, item))
                    }
                    JsonValue::String(csv) => csv
                        .split(',')
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .any(|item| values_match_claim(actual, &JsonValue::String(item.into()))),
                    other => values_match_claim(actual, &other),
                }
            }
            PolicyExpr::IsNull { column } => {
                matches!(lookup_col(column), None | Some(JsonValue::Null))
            }
            PolicyExpr::IsNotNull { column } => {
                matches!(lookup_col(column), Some(v) if !v.is_null())
            }
            PolicyExpr::And(l, r) => {
                Self::eval_row_expr(l, claims, row) && Self::eval_row_expr(r, claims, row)
            }
            PolicyExpr::Or(l, r) => {
                Self::eval_row_expr(l, claims, row) || Self::eval_row_expr(r, claims, row)
            }
            PolicyExpr::AlwaysFalse => false,
        }
    }
}

fn values_match_claim(actual: &JsonValue, expected: &JsonValue) -> bool {
    if json_values_equal(actual, expected) {
        return true;
    }
    // Allow string/number match (e.g., integer owner_id compared against string auth_uid)
    match (actual, expected) {
        (JsonValue::Number(n), JsonValue::String(s))
        | (JsonValue::String(s), JsonValue::Number(n)) => n.to_string() == s.trim(),
        _ => false,
    }
}

impl RlsRewriter for RlsPlanRewriter {
    fn rewrite_logical_plan(
        &self,
        plan: LogicalPlan,
        claims: &SessionClaims,
        policies: &[RlsPolicy],
    ) -> TesseraResult<LogicalPlan> {
        // Root Admin bypasses RLS (QueryEngine logs AuditActionType::AdminRlsBypass).
        if claims.is_admin {
            return Ok(plan);
        }

        let mut captured_err: Option<TesseraError> = None;

        let transformed = plan.transform_up_with_subqueries(|node| match node {
            LogicalPlan::TableScan(scan) => {
                let table_name = scan.table_name.table().to_string();

                // Internal `_ai_*` tables are strictly inaccessible to non-admin queries.
                if is_system_table(&table_name) {
                    captured_err = Some(TesseraError::RlsDenied {
                        table: table_name.clone(),
                        role_id: claims.role_id.clone(),
                        reason: format!("Access to system table '{table_name}' is restricted"),
                    });
                    return Err(DataFusionError::Plan(format!(
                        "ERR_RLS_DENIED: access to system table '{table_name}' is restricted"
                    )));
                }

                let matching: Vec<&RlsPolicy> = policies
                    .iter()
                    .filter(|p| {
                        p.table_name.eq_ignore_ascii_case(&table_name)
                            && p.operation == PolicyOp::Select
                            && (p.role_id == "*" || p.role_id == claims.role_id)
                    })
                    .collect();

                if matching.is_empty() {
                    return Ok(Transformed::no(LogicalPlan::TableScan(scan)));
                }

                // PostgreSQL semantics: multiple permissive policies on the same table are OR'd.
                let mut combined_predicate: Option<Expr> = None;
                for policy in matching {
                    let parsed = match parse_policy_expr(&policy.using_expr) {
                        Ok(ast) => ast,
                        Err(e) => {
                            captured_err = Some(e.clone());
                            return Err(DataFusionError::Plan(e.to_string()));
                        }
                    };
                    let expr = match Self::compile_expr(
                        &parsed,
                        claims,
                        scan.projected_schema.as_ref(),
                        &table_name,
                    ) {
                        Ok(e) => e,
                        Err(e) => {
                            captured_err = Some(e.clone());
                            return Err(DataFusionError::Plan(e.to_string()));
                        }
                    };
                    combined_predicate = Some(match combined_predicate {
                        Some(existing) => existing.or(expr),
                        None => expr,
                    });
                }

                let predicate = combined_predicate.unwrap_or_else(|| lit(false));
                let filtered = LogicalPlan::Filter(Filter::try_new(
                    predicate,
                    Arc::new(LogicalPlan::TableScan(scan)),
                )?);

                Ok(Transformed::yes(filtered))
            }
            other => Ok(Transformed::no(other)),
        });

        match transformed {
            Ok(t) => Ok(t.data),
            Err(df_err) => {
                if let Some(err) = captured_err {
                    Err(err)
                } else {
                    Err(TesseraError::QueryError(df_err.to_string()))
                }
            }
        }
    }

    fn evaluate_with_check(
        &self,
        claims: &SessionClaims,
        policies: &[RlsPolicy],
        table_name: &str,
        op: PolicyOp,
        existing_row: Option<&RowMap>,
        incoming_row: Option<&RowMap>,
    ) -> TesseraResult<()> {
        if claims.is_admin {
            return Ok(());
        }

        if is_system_table(table_name) {
            return Err(TesseraError::RlsDenied {
                table: table_name.to_string(),
                role_id: claims.role_id.clone(),
                reason: "Mutations on system tables are restricted".into(),
            });
        }

        let matching: Vec<&RlsPolicy> = policies
            .iter()
            .filter(|p| {
                p.table_name.eq_ignore_ascii_case(table_name)
                    && p.operation == op
                    && (p.role_id == "*" || p.role_id == claims.role_id)
            })
            .collect();

        if matching.is_empty() {
            return Ok(());
        }

        let denied_err = || {
            let reason = matching
                .iter()
                .find_map(|p| p.description.clone())
                .unwrap_or_else(|| {
                    format!(
                        "Mutation on '{table_name}' violates row-level security policy for role '{}'",
                        claims.role_id
                    )
                });
            TesseraError::RlsDenied {
                table: table_name.to_string(),
                role_id: claims.role_id.clone(),
                reason,
            }
        };

        let eval_str = |raw: &str, row: &RowMap| -> TesseraResult<bool> {
            let ast = parse_policy_expr(raw)?;
            Ok(Self::eval_row_expr(&ast, claims, row))
        };

        match op {
            PolicyOp::Insert => {
                let Some(row) = incoming_row else {
                    return Err(denied_err());
                };
                let mut passed = false;
                for p in &matching {
                    let expr_str = p.check_expr.as_deref().unwrap_or(&p.using_expr);
                    if eval_str(expr_str, row)? {
                        passed = true;
                        break;
                    }
                }
                if passed {
                    Ok(())
                } else {
                    Err(denied_err())
                }
            }
            PolicyOp::Update => {
                let (Some(old_row), Some(new_row)) = (existing_row, incoming_row) else {
                    return Err(denied_err());
                };
                let mut using_passed = false;
                let mut check_passed = false;
                for p in &matching {
                    if !using_passed && eval_str(&p.using_expr, old_row)? {
                        using_passed = true;
                    }
                    let check_str = p.check_expr.as_deref().unwrap_or(&p.using_expr);
                    if !check_passed && eval_str(check_str, new_row)? {
                        check_passed = true;
                    }
                }
                if using_passed && check_passed {
                    Ok(())
                } else {
                    Err(denied_err())
                }
            }
            PolicyOp::Delete => {
                let Some(old_row) = existing_row else {
                    return Err(denied_err());
                };
                let mut passed = false;
                for p in &matching {
                    if eval_str(&p.using_expr, old_row)? {
                        passed = true;
                        break;
                    }
                }
                if passed {
                    Ok(())
                } else {
                    Err(denied_err())
                }
            }
            PolicyOp::Select => {
                let Some(row) = existing_row.or(incoming_row) else {
                    return Err(denied_err());
                };
                let mut passed = false;
                for p in &matching {
                    if eval_str(&p.using_expr, row)? {
                        passed = true;
                        break;
                    }
                }
                if passed {
                    Ok(())
                } else {
                    Err(denied_err())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use datafusion::arrow::array::{Float64Array, StringArray};
    use datafusion::arrow::datatypes::{Field, Schema};
    use datafusion::arrow::record_batch::RecordBatch;
    use datafusion::datasource::MemTable;
    use datafusion::prelude::SessionContext;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn parse_policy_expr_supports_grammar_and_rejects_subqueries_and_udfs() {
        assert_eq!(
            parse_policy_expr("owner_id = :auth_uid").unwrap(),
            PolicyExpr::EqClaim {
                column: "owner_id".into(),
                claim_key: "auth_uid".into(),
            }
        );

        assert_eq!(
            parse_policy_expr("dept_id IN (:auth_depts) AND status != 'archived'").unwrap(),
            PolicyExpr::And(
                Box::new(PolicyExpr::InClaimList {
                    column: "dept_id".into(),
                    claim_key: "depts".into(),
                }),
                Box::new(PolicyExpr::NeqLiteral {
                    column: "status".into(),
                    value: json!("archived"),
                }),
            )
        );

        assert_eq!(
            parse_policy_expr("deleted_at IS NULL OR role_tag = :auth_role").unwrap(),
            PolicyExpr::Or(
                Box::new(PolicyExpr::IsNull {
                    column: "deleted_at".into(),
                }),
                Box::new(PolicyExpr::EqClaim {
                    column: "role_tag".into(),
                    claim_key: "auth_role".into(),
                }),
            )
        );

        // Reject subqueries and UDFs
        assert!(parse_policy_expr("EXISTS (SELECT 1 FROM users)").is_err());
        assert!(parse_policy_expr("owner_id IN (SELECT id FROM users)").is_err());
        assert!(parse_policy_expr("lower(owner_id) = :auth_uid").is_err());
    }

    #[tokio::test]
    async fn rewrite_logical_plan_preserves_left_join_and_isolates_cte_and_system_tables() {
        let ctx = SessionContext::new();

        let vendors_schema = Arc::new(Schema::new(vec![
            Field::new("id", ArrowDataType::Utf8, false),
            Field::new("name", ArrowDataType::Utf8, false),
        ]));
        let vendors_batch = RecordBatch::try_new(
            vendors_schema.clone(),
            vec![
                Arc::new(StringArray::from(vec!["v1", "v2"])),
                Arc::new(StringArray::from(vec!["Vendor One", "Vendor Two"])),
            ],
        )
        .unwrap();
        ctx.register_table(
            "vendors",
            Arc::new(MemTable::try_new(vendors_schema, vec![vec![vendors_batch]]).unwrap()),
        )
        .unwrap();

        let inv_schema = Arc::new(Schema::new(vec![
            Field::new("id", ArrowDataType::Utf8, false),
            Field::new("vendor_id", ArrowDataType::Utf8, false),
            Field::new("owner_id", ArrowDataType::Utf8, false),
            Field::new("amount", ArrowDataType::Float64, false),
        ]));
        let inv_batch = RecordBatch::try_new(
            inv_schema.clone(),
            vec![
                Arc::new(StringArray::from(vec!["i1", "i2"])),
                Arc::new(StringArray::from(vec!["v1", "v2"])),
                Arc::new(StringArray::from(vec!["user_A", "user_B"])),
                Arc::new(Float64Array::from(vec![100.0, 900.0])),
            ],
        )
        .unwrap();
        ctx.register_table(
            "invoices",
            Arc::new(MemTable::try_new(inv_schema, vec![vec![inv_batch]]).unwrap()),
        )
        .unwrap();

        let sys_schema = Arc::new(Schema::new(vec![Field::new(
            "id",
            ArrowDataType::Utf8,
            false,
        )]));
        ctx.register_table(
            "_ai_users",
            Arc::new(MemTable::try_new(sys_schema, vec![vec![]]).unwrap()),
        )
        .unwrap();

        let claims = SessionClaims {
            user_id: "user_A".into(),
            email: "a@example.com".into(),
            role_id: "sales".into(),
            is_admin: false,
            custom: HashMap::new(),
        };

        let policies = vec![RlsPolicy {
            id: "p1".into(),
            table_name: "invoices".into(),
            role_id: "sales".into(),
            operation: PolicyOp::Select,
            using_expr: "owner_id = :auth_uid".into(),
            check_expr: None,
            description: None,
        }];

        let rewriter = RlsPlanRewriter::new();

        // 1. LEFT JOIN preserves unmatched vendor v2 (with NULL invoice columns)
        let stmt = ctx
            .state()
            .sql_to_statement(
                "SELECT v.id, i.amount FROM vendors v LEFT JOIN invoices i ON v.id = i.vendor_id ORDER BY v.id",
                "PostgreSQL",
            )
            .unwrap();
        let plan = ctx.state().statement_to_plan(stmt).await.unwrap();
        let rewritten = rewriter
            .rewrite_logical_plan(plan, &claims, &policies)
            .unwrap();
        let batches = ctx
            .execute_logical_plan(rewritten)
            .await
            .unwrap()
            .collect()
            .await
            .unwrap();
        let total_rows: usize = batches.iter().map(|b| b.num_rows()).sum();
        assert_eq!(
            total_rows, 2,
            "LEFT JOIN must keep v2 even though v2's invoice belongs to user_B"
        );

        // 2. CTE aggregation isolation
        let cte_stmt = ctx
            .state()
            .sql_to_statement(
                "WITH all_inv AS (SELECT * FROM invoices) SELECT COUNT(*) AS cnt, SUM(amount) AS total FROM all_inv",
                "PostgreSQL",
            )
            .unwrap();
        let cte_plan = ctx.state().statement_to_plan(cte_stmt).await.unwrap();
        let cte_rewritten = rewriter
            .rewrite_logical_plan(cte_plan, &claims, &policies)
            .unwrap();
        let cte_batches = ctx
            .execute_logical_plan(cte_rewritten)
            .await
            .unwrap()
            .collect()
            .await
            .unwrap();
        let cnt_col = cte_batches[0]
            .column(0)
            .as_any()
            .downcast_ref::<datafusion::arrow::array::Int64Array>()
            .unwrap();
        let sum_col = cte_batches[0]
            .column(1)
            .as_any()
            .downcast_ref::<Float64Array>()
            .unwrap();
        assert_eq!(cnt_col.value(0), 1);
        assert!((sum_col.value(0) - 100.0).abs() < 1e-6);

        // 3. System table `_ai_users` blocked for non-admin
        let sys_stmt = ctx
            .state()
            .sql_to_statement("SELECT * FROM _ai_users", "PostgreSQL")
            .unwrap();
        let sys_plan = ctx.state().statement_to_plan(sys_stmt).await.unwrap();
        let err = rewriter
            .rewrite_logical_plan(sys_plan, &claims, &policies)
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_RLS_DENIED");

        // 4. ScalarSubquery isolation: MAX(amount) in subquery must only see user_A's 100.0 (not user_B's 900.0)
        let subq_stmt = ctx
            .state()
            .sql_to_statement(
                "SELECT id FROM invoices WHERE amount >= (SELECT MAX(amount) FROM invoices)",
                "PostgreSQL",
            )
            .unwrap();
        let subq_plan = ctx.state().statement_to_plan(subq_stmt).await.unwrap();
        let subq_rewritten = rewriter
            .rewrite_logical_plan(subq_plan, &claims, &policies)
            .unwrap();
        let subq_batches = ctx
            .execute_logical_plan(subq_rewritten)
            .await
            .unwrap()
            .collect()
            .await
            .unwrap();
        let subq_rows: usize = subq_batches.iter().map(|b| b.num_rows()).sum();
        assert_eq!(
            subq_rows, 1,
            "ScalarSubquery must be RLS-scoped to user_A so i1 matches MAX=100"
        );

        // 5. EXISTS against system table `_ai_users` inside WHERE clause is blocked
        let exists_sys_stmt = ctx
            .state()
            .sql_to_statement(
                "SELECT id FROM invoices WHERE EXISTS (SELECT 1 FROM _ai_users)",
                "PostgreSQL",
            )
            .unwrap();
        let exists_sys_plan = ctx
            .state()
            .statement_to_plan(exists_sys_stmt)
            .await
            .unwrap();
        let err_exists = rewriter
            .rewrite_logical_plan(exists_sys_plan, &claims, &policies)
            .unwrap_err();
        assert_eq!(err_exists.error_code(), "ERR_RLS_DENIED");
    }

    #[test]
    fn evaluate_with_check_blocks_forged_owner_and_sanitizes_error() {
        let rewriter = RlsPlanRewriter::new();
        let claims = SessionClaims {
            user_id: "user_A".into(),
            email: "a@example.com".into(),
            role_id: "sales".into(),
            is_admin: false,
            custom: HashMap::new(),
        };
        let policies = vec![
            RlsPolicy {
                id: "p_ins".into(),
                table_name: "invoices".into(),
                role_id: "sales".into(),
                operation: PolicyOp::Insert,
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: Some("owner_id = :auth_uid".into()),
                description: Some("You may only create invoices assigned to yourself.".into()),
            },
            RlsPolicy {
                id: "p_upd".into(),
                table_name: "invoices".into(),
                role_id: "sales".into(),
                operation: PolicyOp::Update,
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: Some("owner_id = :auth_uid".into()),
                description: None,
            },
        ];

        let mut forged = RowMap::new();
        forged.insert("owner_id".into(), json!("user_B"));
        forged.insert("secret_note".into(), json!("TOP_SECRET_ROW_DATA"));

        let err = rewriter
            .evaluate_with_check(
                &claims,
                &policies,
                "invoices",
                PolicyOp::Insert,
                None,
                Some(&forged),
            )
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_RLS_DENIED");
        assert!(!err.to_string().contains("TOP_SECRET_ROW_DATA"));
        assert!(!err.to_string().contains("user_B"));

        let mut valid = RowMap::new();
        valid.insert("owner_id".into(), json!("user_A"));
        rewriter
            .evaluate_with_check(
                &claims,
                &policies,
                "invoices",
                PolicyOp::Insert,
                None,
                Some(&valid),
            )
            .unwrap();

        // Update cannot transfer ownership to user_B
        let err_upd = rewriter
            .evaluate_with_check(
                &claims,
                &policies,
                "invoices",
                PolicyOp::Update,
                Some(&valid),
                Some(&forged),
            )
            .unwrap_err();
        assert_eq!(err_upd.error_code(), "ERR_RLS_DENIED");
    }
}
