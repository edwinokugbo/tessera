use datafusion::sql::sqlparser::ast::{
    BinaryOperator, Expr, FunctionArguments, UnaryOperator, Value,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;

use crate::contracts::{RowMap, TesseraError, TesseraResult};

/// Evaluates a SQL `CHECK` constraint expression against `row`.
///
/// Follows SQL three-valued logic: returns `Ok(true)` when the expression evaluates to
/// `TRUE` or `UNKNOWN` (`NULL`), and `Ok(false)` only when it evaluates to `FALSE`.
pub fn evaluate_check_expr(expression: &str, row: &RowMap) -> TesseraResult<bool> {
    let dialect = PostgreSqlDialect {};
    let mut parser = Parser::new(&dialect)
        .try_with_sql(expression)
        .map_err(|e| {
            TesseraError::InvalidInput(format!("Invalid CHECK expression '{expression}': {e}"))
        })?;
    let expr = parser.parse_expr().map_err(|e| {
        TesseraError::InvalidInput(format!(
            "Failed to parse CHECK expression '{expression}': {e}"
        ))
    })?;

    match eval_expr(&expr, row)? {
        EvalVal::Bool(false) => Ok(false),
        EvalVal::Bool(true) | EvalVal::Null => Ok(true),
        other => Err(TesseraError::InvalidInput(format!(
            "CHECK expression '{expression}' did not evaluate to boolean (got {other:?})"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum EvalVal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

impl EvalVal {
    fn from_json(val: &serde_json::Value) -> Self {
        match val {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(b) => Self::Bool(*b),
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Self::Int(i)
                } else if let Some(f) = n.as_f64() {
                    Self::Float(f)
                } else {
                    Self::Str(n.to_string())
                }
            }
            serde_json::Value::String(s) => Self::Str(s.clone()),
            other => Self::Str(other.to_string()),
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            Self::Str(s) => s.trim().parse::<f64>().ok(),
            _ => None,
        }
    }
}

fn eval_expr(expr: &Expr, row: &RowMap) -> TesseraResult<EvalVal> {
    match expr {
        Expr::Nested(inner) => eval_expr(inner, row),
        Expr::Identifier(ident) => {
            let col = &ident.value;
            let val = row.get(col).or_else(|| {
                row.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(col))
                    .map(|(_, v)| v)
            });
            Ok(match val {
                Some(v) => EvalVal::from_json(v),
                None => EvalVal::Null,
            })
        }
        Expr::CompoundIdentifier(idents) => {
            let col = idents.last().map(|i| i.value.as_str()).unwrap_or_default();
            let val = row.get(col).or_else(|| {
                row.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(col))
                    .map(|(_, v)| v)
            });
            Ok(match val {
                Some(v) => EvalVal::from_json(v),
                None => EvalVal::Null,
            })
        }
        Expr::Value(val) => eval_sql_value(val),
        Expr::IsNull(inner) => {
            let v = eval_expr(inner, row)?;
            Ok(EvalVal::Bool(matches!(v, EvalVal::Null)))
        }
        Expr::IsNotNull(inner) => {
            let v = eval_expr(inner, row)?;
            Ok(EvalVal::Bool(!matches!(v, EvalVal::Null)))
        }
        Expr::UnaryOp { op, expr: inner } => {
            let v = eval_expr(inner, row)?;
            match op {
                UnaryOperator::Not => match v {
                    EvalVal::Null => Ok(EvalVal::Null),
                    EvalVal::Bool(b) => Ok(EvalVal::Bool(!b)),
                    _ => Err(TesseraError::InvalidInput(
                        "NOT requires boolean operand in CHECK".into(),
                    )),
                },
                UnaryOperator::Minus => match v {
                    EvalVal::Null => Ok(EvalVal::Null),
                    EvalVal::Int(i) => Ok(EvalVal::Int(-i)),
                    EvalVal::Float(f) => Ok(EvalVal::Float(-f)),
                    _ => Err(TesseraError::InvalidInput(
                        "Unary minus requires numeric operand in CHECK".into(),
                    )),
                },
                UnaryOperator::Plus => Ok(v),
                other => Err(TesseraError::InvalidInput(format!(
                    "Unsupported unary operator '{other}' in CHECK"
                ))),
            }
        }
        Expr::BinaryOp { left, op, right } => {
            let l = eval_expr(left, row)?;
            let r = eval_expr(right, row)?;
            eval_binary(op, l, r)
        }
        Expr::InList {
            expr: target,
            list,
            negated,
        } => {
            let lhs = eval_expr(target, row)?;
            if matches!(lhs, EvalVal::Null) {
                return Ok(EvalVal::Null);
            }
            let mut has_null = false;
            for item in list {
                let rhs = eval_expr(item, row)?;
                if matches!(rhs, EvalVal::Null) {
                    has_null = true;
                    continue;
                }
                if compare_eq(&lhs, &rhs) {
                    return Ok(EvalVal::Bool(!*negated));
                }
            }
            if has_null {
                Ok(EvalVal::Null)
            } else {
                Ok(EvalVal::Bool(*negated))
            }
        }
        Expr::Between {
            expr: target,
            negated,
            low,
            high,
        } => {
            let val = eval_expr(target, row)?;
            let lo = eval_expr(low, row)?;
            let hi = eval_expr(high, row)?;
            if matches!(val, EvalVal::Null)
                || matches!(lo, EvalVal::Null)
                || matches!(hi, EvalVal::Null)
            {
                return Ok(EvalVal::Null);
            }
            let ge_lo = compare_ord(&val, &lo)?.map(|o| o.is_ge()).unwrap_or(false);
            let le_hi = compare_ord(&val, &hi)?.map(|o| o.is_le()).unwrap_or(false);
            let in_range = ge_lo && le_hi;
            Ok(EvalVal::Bool(if *negated { !in_range } else { in_range }))
        }
        Expr::Function(func) => {
            let name = func.name.to_string().to_ascii_lowercase();
            let args = match &func.args {
                FunctionArguments::List(list) => &list.args,
                _ => {
                    return Err(TesseraError::InvalidInput(format!(
                        "Unsupported function arguments in CHECK: {name}"
                    )))
                }
            };
            if matches!(name.as_str(), "length" | "char_length" | "character_length")
                && args.len() == 1
            {
                if let datafusion::sql::sqlparser::ast::FunctionArg::Unnamed(
                    datafusion::sql::sqlparser::ast::FunctionArgExpr::Expr(arg_expr),
                ) = &args[0]
                {
                    let v = eval_expr(arg_expr, row)?;
                    return match v {
                        EvalVal::Null => Ok(EvalVal::Null),
                        EvalVal::Str(s) => Ok(EvalVal::Int(s.chars().count() as i64)),
                        _ => Err(TesseraError::InvalidInput(
                            "length() expects a text column in CHECK".into(),
                        )),
                    };
                }
            }
            Err(TesseraError::InvalidInput(format!(
                "Unsupported function '{name}' in CHECK constraint"
            )))
        }
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported CHECK expression construct: {other}"
        ))),
    }
}

fn eval_sql_value(val: &Value) -> TesseraResult<EvalVal> {
    match val {
        Value::Null => Ok(EvalVal::Null),
        Value::Boolean(b) => Ok(EvalVal::Bool(*b)),
        Value::SingleQuotedString(s) | Value::DoubleQuotedString(s) => Ok(EvalVal::Str(s.clone())),
        Value::Number(n, _) => {
            if let Ok(i) = n.parse::<i64>() {
                Ok(EvalVal::Int(i))
            } else if let Ok(f) = n.parse::<f64>() {
                Ok(EvalVal::Float(f))
            } else {
                Err(TesseraError::InvalidInput(format!(
                    "Invalid numeric literal '{n}' in CHECK"
                )))
            }
        }
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported literal '{other}' in CHECK"
        ))),
    }
}

fn eval_binary(op: &BinaryOperator, l: EvalVal, r: EvalVal) -> TesseraResult<EvalVal> {
    match op {
        BinaryOperator::And => match (l, r) {
            (EvalVal::Bool(false), _) | (_, EvalVal::Bool(false)) => Ok(EvalVal::Bool(false)),
            (EvalVal::Bool(true), EvalVal::Bool(true)) => Ok(EvalVal::Bool(true)),
            (EvalVal::Null, _) | (_, EvalVal::Null) => Ok(EvalVal::Null),
            _ => Err(TesseraError::InvalidInput(
                "AND requires boolean operands in CHECK".into(),
            )),
        },
        BinaryOperator::Or => match (l, r) {
            (EvalVal::Bool(true), _) | (_, EvalVal::Bool(true)) => Ok(EvalVal::Bool(true)),
            (EvalVal::Bool(false), EvalVal::Bool(false)) => Ok(EvalVal::Bool(false)),
            (EvalVal::Null, _) | (_, EvalVal::Null) => Ok(EvalVal::Null),
            _ => Err(TesseraError::InvalidInput(
                "OR requires boolean operands in CHECK".into(),
            )),
        },
        BinaryOperator::Eq => {
            if matches!(l, EvalVal::Null) || matches!(r, EvalVal::Null) {
                Ok(EvalVal::Null)
            } else {
                Ok(EvalVal::Bool(compare_eq(&l, &r)))
            }
        }
        BinaryOperator::NotEq => {
            if matches!(l, EvalVal::Null) || matches!(r, EvalVal::Null) {
                Ok(EvalVal::Null)
            } else {
                Ok(EvalVal::Bool(!compare_eq(&l, &r)))
            }
        }
        BinaryOperator::Gt | BinaryOperator::GtEq | BinaryOperator::Lt | BinaryOperator::LtEq => {
            if matches!(l, EvalVal::Null) || matches!(r, EvalVal::Null) {
                return Ok(EvalVal::Null);
            }
            let Some(ord) = compare_ord(&l, &r)? else {
                return Ok(EvalVal::Null);
            };
            let res = match op {
                BinaryOperator::Gt => ord.is_gt(),
                BinaryOperator::GtEq => ord.is_ge(),
                BinaryOperator::Lt => ord.is_lt(),
                BinaryOperator::LtEq => ord.is_le(),
                _ => unreachable!(),
            };
            Ok(EvalVal::Bool(res))
        }
        BinaryOperator::Plus
        | BinaryOperator::Minus
        | BinaryOperator::Multiply
        | BinaryOperator::Divide => {
            if matches!(l, EvalVal::Null) || matches!(r, EvalVal::Null) {
                return Ok(EvalVal::Null);
            }
            let (Some(lf), Some(rf)) = (l.as_f64(), r.as_f64()) else {
                return Err(TesseraError::InvalidInput(
                    "Arithmetic operator requires numeric operands in CHECK".into(),
                ));
            };
            let out = match op {
                BinaryOperator::Plus => lf + rf,
                BinaryOperator::Minus => lf - rf,
                BinaryOperator::Multiply => lf * rf,
                BinaryOperator::Divide => {
                    if rf == 0.0 {
                        return Err(TesseraError::InvalidInput(
                            "Division by zero in CHECK constraint".into(),
                        ));
                    }
                    lf / rf
                }
                _ => unreachable!(),
            };
            Ok(EvalVal::Float(out))
        }
        other => Err(TesseraError::InvalidInput(format!(
            "Unsupported operator '{other}' in CHECK constraint"
        ))),
    }
}

fn compare_eq(l: &EvalVal, r: &EvalVal) -> bool {
    match (l, r) {
        (EvalVal::Int(a), EvalVal::Int(b)) => a == b,
        (EvalVal::Int(a), EvalVal::Float(b)) | (EvalVal::Float(b), EvalVal::Int(a)) => {
            (*a as f64 - *b).abs() < f64::EPSILON
        }
        (EvalVal::Float(a), EvalVal::Float(b)) => (a - b).abs() < f64::EPSILON,
        (EvalVal::Str(a), EvalVal::Str(b)) => a == b,
        (EvalVal::Bool(a), EvalVal::Bool(b)) => a == b,
        _ => false,
    }
}

fn compare_ord(l: &EvalVal, r: &EvalVal) -> TesseraResult<Option<std::cmp::Ordering>> {
    match (l, r) {
        (EvalVal::Int(a), EvalVal::Int(b)) => Ok(Some(a.cmp(b))),
        (EvalVal::Int(a), EvalVal::Float(b)) => Ok((*a as f64).partial_cmp(b)),
        (EvalVal::Float(a), EvalVal::Int(b)) => Ok(a.partial_cmp(&(*b as f64))),
        (EvalVal::Float(a), EvalVal::Float(b)) => Ok(a.partial_cmp(b)),
        (EvalVal::Str(a), EvalVal::Str(b)) => Ok(Some(a.cmp(b))),
        _ => Err(TesseraError::InvalidInput(format!(
            "Incompatible types in CHECK comparison: {l:?} vs {r:?}"
        ))),
    }
}
