//! Form/JSON mutation payload parser and schema-guided value coercion.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use serde_json::Value;

use crate::contracts::{
    ColumnDef, DataType, MutationOp, MutationRequest, RowMap, TableSchema, TesseraError,
    TesseraResult,
};

/// Parses a `MutationOp` string (defaults to `Insert` if absent/empty).
pub fn parse_mutation_op(raw: Option<&str>) -> TesseraResult<MutationOp> {
    match raw.map(|s| s.trim().to_ascii_uppercase()).as_deref() {
        None | Some("") | Some("INSERT") => Ok(MutationOp::Insert),
        Some("UPDATE") => Ok(MutationOp::Update),
        Some("DELETE") => Ok(MutationOp::Delete),
        Some(other) => Err(TesseraError::InvalidInput(format!(
            "Unsupported mutation operation '{}'; expected INSERT, UPDATE, or DELETE",
            other
        ))),
    }
}

/// Coerces an HTML form string value into the appropriate `serde_json::Value` using `ColumnDef`.
pub fn coerce_form_value(raw: &str, col: Option<&ColumnDef>) -> Value {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        if let Some(c) = col {
            if c.nullable {
                return Value::Null;
            }
            // For non-nullable numeric/bool columns, leave empty string or null so Plane A
            // schema validator emits the exact NotNull/SchemaViolation error.
            if matches!(
                c.data_type,
                DataType::Integer | DataType::Real | DataType::Boolean
            ) {
                return Value::Null;
            }
        }
        return Value::String(String::new());
    }

    let Some(col) = col else {
        return Value::String(raw.to_string());
    };

    match col.data_type {
        DataType::Integer => {
            if let Ok(i) = trimmed.parse::<i64>() {
                Value::from(i)
            } else {
                Value::String(trimmed.to_string())
            }
        }
        DataType::Real => {
            if let Ok(f) = trimmed.parse::<f64>() {
                serde_json::Number::from_f64(f)
                    .map(Value::Number)
                    .unwrap_or_else(|| Value::String(trimmed.to_string()))
            } else {
                Value::String(trimmed.to_string())
            }
        }
        DataType::Boolean => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Value::Bool(true),
            "false" | "0" | "no" | "off" => Value::Bool(false),
            _ => Value::String(trimmed.to_string()),
        },
        DataType::Json => serde_json::from_str::<Value>(trimmed)
            .unwrap_or_else(|_| Value::String(raw.to_string())),
        DataType::Text | DataType::Timestamp | DataType::Blob => Value::String(raw.to_string()),
    }
}

/// Coerces a `primary_key` string using the table's primary key `ColumnDef` if present.
pub fn coerce_pk_value(raw: &str, table: Option<&TableSchema>) -> Value {
    let pk_col = table.and_then(|t| t.columns.iter().find(|c| c.primary_key));
    coerce_form_value(raw, pk_col)
}

/// Parses a `POST /mutate/{table}` body (either JSON or `application/x-www-form-urlencoded`)
/// into a `MutationRequest`, coercing form strings according to `TableSchema`.
pub fn parse_mutation_payload(
    table_name: &str,
    content_type: Option<&str>,
    body: &[u8],
    table_schema: Option<&TableSchema>,
) -> TesseraResult<MutationRequest> {
    let is_json = content_type
        .map(|ct| ct.to_ascii_lowercase().contains("application/json"))
        .unwrap_or(false)
        || body
            .iter()
            .copied()
            .find(|b| !b.is_ascii_whitespace())
            .map(|b| b == b'{')
            .unwrap_or(false);

    if is_json {
        let raw_val: Value = serde_json::from_slice(body)
            .map_err(|e| TesseraError::InvalidInput(format!("Invalid JSON payload: {e}")))?;
        let obj = raw_val
            .as_object()
            .ok_or_else(|| TesseraError::InvalidInput("JSON payload must be an object".into()))?;

        let op = parse_mutation_op(obj.get("op").and_then(|v| v.as_str()))?;
        let primary_key = obj.get("primary_key").cloned().filter(|v| !v.is_null());

        let row: RowMap = if let Some(row_obj) = obj.get("row").and_then(|v| v.as_object()) {
            row_obj
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        } else {
            // Flat JSON object: treat every key except meta keys (`op`, `primary_key`) as columns.
            obj.iter()
                .filter(|(k, _)| k.as_str() != "op" && k.as_str() != "primary_key")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };

        return Ok(MutationRequest {
            table: table_name.to_string(),
            op,
            row,
            primary_key,
        });
    }

    // Parse application/x-www-form-urlencoded
    let form_str = std::str::from_utf8(body)
        .map_err(|e| TesseraError::InvalidInput(format!("Invalid UTF-8 form body: {e}")))?;

    let mut op_raw: Option<String> = None;
    let mut pk_raw: Option<String> = None;
    let mut row = BTreeMap::new();

    for pair in form_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        let mut parts = pair.splitn(2, '=');
        let raw_k = parts.next().unwrap_or("");
        let raw_v = parts.next().unwrap_or("");
        let k = urlencoding::decode(&raw_k.replace('+', " "))
            .map_err(|e| TesseraError::InvalidInput(format!("Invalid form key encoding: {e}")))?
            .into_owned();
        let v = urlencoding::decode(&raw_v.replace('+', " "))
            .map_err(|e| TesseraError::InvalidInput(format!("Invalid form value encoding: {e}")))?
            .into_owned();

        match k.as_str() {
            "op" | "_op" => op_raw = Some(v),
            "primary_key" | "_pk" => {
                if !v.trim().is_empty() {
                    pk_raw = Some(v);
                }
            }
            _ => {
                let col_def = table_schema
                    .and_then(|t| t.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&k)));
                let coerced = coerce_form_value(&v, col_def);
                row.insert(k, coerced);
            }
        }
    }

    let op = parse_mutation_op(op_raw.as_deref())?;
    let primary_key = pk_raw.map(|raw| coerce_pk_value(&raw, table_schema));

    Ok(MutationRequest {
        table: table_name.to_string(),
        op,
        row,
        primary_key,
    })
}

/// Maps `TesseraError` variants to appropriate HTTP status codes.
pub fn error_status_code(err: &TesseraError) -> StatusCode {
    match err {
        TesseraError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
        TesseraError::Forbidden(_) | TesseraError::RlsDenied { .. } => StatusCode::FORBIDDEN,
        TesseraError::NotFound(_) => StatusCode::NOT_FOUND,
        TesseraError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        TesseraError::SchemaViolation { .. }
        | TesseraError::ForeignKeyViolation { .. }
        | TesseraError::CheckViolation { .. }
        | TesseraError::NotNullViolation { .. }
        | TesseraError::UniqueViolation { .. }
        | TesseraError::QueryError(_)
        | TesseraError::TemplateValidation(_)
        | TesseraError::ImportExport(_) => StatusCode::UNPROCESSABLE_ENTITY,
        TesseraError::InferenceError(_) => StatusCode::BAD_GATEWAY,
        TesseraError::Storage(_) | TesseraError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}
