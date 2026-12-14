# Tessera — Plane A Row-Level Security (RLS) Rewriter Design

This document defines the exact Rust query-rewriting architecture used in **Plane A** to enforce PostgreSQL-style Row-Level Security (`USING` and `WITH CHECK`) deterministically—without breaking `LEFT JOIN`s, Common Table Expressions (CTEs), subqueries, aliases, or aggregations.

---

## 1. Why Rewrite at the DataFusion `LogicalPlan` Layer (Not Raw SQL Strings)?

Naively appending `WHERE owner_id = '...'` to a SQL string breaks real-world queries immediately:

1. **`LEFT JOIN` Corruption:** Adding a right-table predicate to the outer `WHERE` clause silently converts a `LEFT JOIN` into an `INNER JOIN`, dropping unmatched left rows.
2. **CTE & Subquery Leaks:** An outer `WHERE` cannot see inside a `WITH cte AS (SELECT * FROM invoices)` block; unauthorized rows get aggregated into `COUNT(*)` or `SUM(amount)` inside the CTE before the outer filter runs.
3. **Alias Collisions:** If a query writes `SELECT i.total FROM invoices AS i`, injecting `invoices.owner_id = ...` fails to resolve.

**The Solution:** Because Tessera uses **Apache DataFusion**, we parse the SQL into a `LogicalPlan` first, then run a single bottom-up tree pass (`TreeNode::transform_up`) that intercepts every **`LogicalPlan::TableScan`** leaf node and wraps it in a **`LogicalPlan::Filter`**.

```text
BEFORE RLS REWRITE:
  Aggregate (COUNT(*))
    └── LeftJoin (vendors.id = invoices.vendor_id)
          ├── TableScan: vendors
          └── TableScan: invoices

AFTER RLS REWRITE (Plane A):
  Aggregate (COUNT(*))
    └── LeftJoin (vendors.id = invoices.vendor_id)
          ├── Filter (vendors.region = 'accra')       <-- Injected on leaf
          │     └── TableScan: vendors
          └── Filter (invoices.owner_id = 'user_42')  <-- Injected on leaf
                └── TableScan: invoices
```

Because the filter sits directly on top of each `TableScan` leaf:

* **`LEFT JOIN`s stay `LEFT JOIN`s** (the right table is filtered *before* the join).
* **CTEs and subqueries are automatically protected** (DataFusion resolves CTEs into subplans whose leaves are still `TableScan` nodes).
* **Aggregations (`COUNT`, `SUM`, `AVG`)** only ever see authorized rows.
* **Aliases are preserved** because the filter is applied *underneath* any `SubqueryAlias` node.

---

## 2. v0.1 Policy Grammar & Fast-Path Safety

To guarantee `<5ms` p99 fast-path latency, v0.1 `using_expr` and `check_expr` policies are parsed into a strict, non-subquery boolean expression tree bound to authenticated `SessionClaims`:

* **Supported Session Claims:** `:auth_uid`, `:auth_role`, and any custom claim key in `_ai_users.claims_json` (e.g., `:auth_dept_id`, `:auth_branch_id`).
* **Supported Operators:** `=`, `!=`, `IN`, `AND`, `OR`, `IS NULL`, `IS NOT NULL`.
* **Disallowed in v0.1:** Subqueries (`EXISTS (SELECT ...)`), UDFs, and cross-table references inside policy expressions.

---

## 3. Complete Rust Implementation (`src/rbac/rls_rewriter.rs`)

```rust
use std::collections::HashMap;
use std::sync::Arc;

use datafusion::common::tree_node::{Transformed, TreeNode};
use datafusion::common::{Column, DFSchema, DataFusionError, Result, ScalarValue};
use datafusion::logical_expr::{col, lit, Expr, Filter, LogicalPlan};

/// Authenticated user context attached to every HTTP/MCP request.
#[derive(Debug, Clone)]
pub struct SessionClaims {
    pub user_id: String,
    pub role_id: String,
    pub is_admin: bool,
    /// Arbitrary claims from `_ai_users.claims_json` (e.g., "dept_id" -> "finance")
    pub custom: HashMap<String, ScalarValue>,
}

/// Declarative RLS policy loaded from `_ai_policies`.
#[derive(Debug, Clone)]
pub struct RlsPolicy {
    pub id: String,
    pub table_name: String,
    pub role_id: String,       // "*" applies to all non-admin roles
    pub operation: PolicyOp,
    pub using_expr: PolicyExpr,
    pub check_expr: Option<PolicyExpr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyOp {
    Select,
    Insert,
    Update,
    Delete,
}

/// Restricted, fast-path-safe AST for v0.1 RLS expressions (no subqueries).
#[derive(Debug, Clone)]
pub enum PolicyExpr {
    EqClaim { column: String, claim_key: String },
    EqLiteral { column: String, value: ScalarValue },
    InClaimList { column: String, claim_key: String },
    And(Box<PolicyExpr>, Box<PolicyExpr>),
    Or(Box<PolicyExpr>, Box<PolicyExpr>),
    AlwaysFalse, // Default-deny fallback when RLS is enabled with no matching policy
}

/// Plane A Row-Level Security Rewriter for DataFusion LogicalPlans.
pub struct RlsPlanRewriter<'a> {
    claims: &'a SessionClaims,
    policies: &'a [RlsPolicy],
}

impl<'a> RlsPlanRewriter<'a> {
    pub fn new(claims: &'a SessionClaims, policies: &'a [RlsPolicy]) -> Self {
        Self { claims, policies }
    }

    /// Rewrites every `TableScan` leaf in `plan` to enforce active `SELECT` policies.
    pub fn rewrite(&self, plan: LogicalPlan) -> Result<LogicalPlan> {
        // Root Admin bypasses RLS (caller MUST log this to `_ai_audit`).
        if self.claims.is_admin {
            return Ok(plan);
        }

        let transformed = plan.transform_up(|node| match node {
            LogicalPlan::TableScan(scan) => {
                let table_name = scan.table_name.table();

                // Internal `_ai_*` tables are never accessible to non-admin queries.
                if table_name.starts_with("_ai_") {
                    return Err(DataFusionError::Plan(format!(
                        "ERR_RLS_DENIED: access to system table '{}' is restricted",
                        table_name
                    )));
                }

                let matching: Vec<&RlsPolicy> = self
                    .policies
                    .iter()
                    .filter(|p| {
                        p.table_name.eq_ignore_ascii_case(table_name)
                            && p.operation == PolicyOp::Select
                            && (p.role_id == "*" || p.role_id == self.claims.role_id)
                    })
                    .collect();

                if matching.is_empty() {
                    // No RLS policy attached to this table (table-level RBAC already verified).
                    return Ok(Transformed::no(LogicalPlan::TableScan(scan)));
                }

                // PostgreSQL semantics: multiple permissive policies on the same table are OR'd.
                let mut combined_predicate: Option<Expr> = None;
                for policy in matching {
                    let expr = self.compile_expr(&policy.using_expr, scan.projected_schema.as_ref())?;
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
        })?;

        Ok(transformed.data)
    }

    /// Compiles a `PolicyExpr` into a DataFusion `Expr` bound to `SessionClaims`.
    fn compile_expr(&self, policy_expr: &PolicyExpr, schema: &DFSchema) -> Result<Expr> {
        match policy_expr {
            PolicyExpr::EqClaim { column, claim_key } => {
                self.ensure_column_exists(schema, column)?;
                let val = self.resolve_claim(claim_key)?;
                Ok(col(Column::new_unqualified(column)).eq(lit(val)))
            }
            PolicyExpr::EqLiteral { column, value } => {
                self.ensure_column_exists(schema, column)?;
                Ok(col(Column::new_unqualified(column)).eq(lit(value.clone())))
            }
            PolicyExpr::InClaimList { column, claim_key } => {
                self.ensure_column_exists(schema, column)?;
                let val = self.resolve_claim(claim_key)?;
                // Expects a comma-delimited string or list claim in v0.1
                let list_exprs: Vec<Expr> = match val {
                    ScalarValue::Utf8(Some(csv)) => csv
                        .split(',')
                        .map(|s| lit(ScalarValue::Utf8(Some(s.trim().to_string()))))
                        .collect(),
                    other => vec![lit(other)],
                };
                Ok(col(Column::new_unqualified(column)).in_list(list_exprs, false))
            }
            PolicyExpr::And(lhs, rhs) => {
                let l = self.compile_expr(lhs, schema)?;
                let r = self.compile_expr(rhs, schema)?;
                Ok(l.and(r))
            }
            PolicyExpr::Or(lhs, rhs) => {
                let l = self.compile_expr(lhs, schema)?;
                let r = self.compile_expr(rhs, schema)?;
                Ok(l.or(r))
            }
            PolicyExpr::AlwaysFalse => Ok(lit(false)),
        }
    }

    fn resolve_claim(&self, key: &str) -> Result<ScalarValue> {
        match key {
            "auth_uid" => Ok(ScalarValue::Utf8(Some(self.claims.user_id.clone()))),
            "auth_role" => Ok(ScalarValue::Utf8(Some(self.claims.role_id.clone()))),
            custom_key => self
                .claims
                .custom
                .get(custom_key)
                .cloned()
                .ok_or_else(|| {
                    DataFusionError::Plan(format!(
                        "ERR_RLS_DENIED: missing required session claim '{}'",
                        custom_key
                    ))
                }),
        }
    }

    fn ensure_column_exists(&self, schema: &DFSchema, column: &str) -> Result<()> {
        if schema.has_column_with_unqualified_name(column) {
            Ok(())
        } else {
            Err(DataFusionError::Plan(format!(
                "RLS policy references unknown column '{}'",
                column
            )))
        }
    }
}

/// Evaluates `WITH CHECK` policies deterministically on incoming mutation payloads
/// (`POST /mutate/:table`) before Plane A commits the transaction.
pub fn evaluate_with_check(
    claims: &SessionClaims,
    policies: &[RlsPolicy],
    table_name: &str,
    op: PolicyOp,
    incoming_row: &HashMap<String, ScalarValue>,
) -> std::result::Result<(), String> {
    if claims.is_admin {
        return Ok(());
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

    // At least one permissive policy's `check_expr` (or fallback `using_expr`) must pass.
    let passed = matching.iter().any(|p| {
        let expr = p.check_expr.as_ref().unwrap_or(&p.using_expr);
        eval_row_expr(expr, claims, incoming_row)
    });

    if passed {
        Ok(())
    } else {
        // Sanitized error: never echo unauthorized row contents.
        Err(format!(
            "ERR_RLS_DENIED: mutation on '{}' violates row-level security policy for role '{}'",
            table_name, claims.role_id
        ))
    }
}

fn eval_row_expr(
    expr: &PolicyExpr,
    claims: &SessionClaims,
    row: &HashMap<String, ScalarValue>,
) -> bool {
    match expr {
        PolicyExpr::EqClaim { column, claim_key } => {
            let expected = match claim_key.as_str() {
                "auth_uid" => Some(ScalarValue::Utf8(Some(claims.user_id.clone()))),
                "auth_role" => Some(ScalarValue::Utf8(Some(claims.role_id.clone()))),
                k => claims.custom.get(k).cloned(),
            };
            match (row.get(column), expected) {
                (Some(actual), Some(exp)) => actual == &exp,
                _ => false,
            }
        }
        PolicyExpr::EqLiteral { column, value } => row.get(column) == Some(value),
        PolicyExpr::InClaimList { column, claim_key } => {
            let Some(ScalarValue::Utf8(Some(actual))) = row.get(column) else {
                return false;
            };
            let Some(ScalarValue::Utf8(Some(csv))) = claims.custom.get(claim_key) else {
                return false;
            };
            csv.split(',').any(|item| item.trim() == actual)
        }
        PolicyExpr::And(l, r) => eval_row_expr(l, claims, row) && eval_row_expr(r, claims, row),
        PolicyExpr::Or(l, r) => eval_row_expr(l, claims, row) || eval_row_expr(r, claims, row),
        PolicyExpr::AlwaysFalse => false,
    }
}
```

---

## 4. Mandatory Red-Team Test Matrix (`tests/security_redteam.rs`)

Agent 4 MUST include these four RLS test cases in the Static-Fire test stand:

1. **LEFT JOIN Preservation:** Query `vendors LEFT JOIN invoices` as `user_A`. Assert that `vendors` with zero invoices belonging to `user_A` still appear with `NULL` invoice columns (proving the filter sits on the `invoices` leaf, not the outer `WHERE`).
2. **CTE & Aggregation Isolation:** Query `WITH all_inv AS (SELECT * FROM invoices) SELECT COUNT(*), SUM(amount) FROM all_inv` as `user_A`. Assert the count and sum reflect *only* `user_A`'s rows.
3. **`WITH CHECK` Forgery Block:** Submit `POST /mutate/invoices` as `user_A` with payload `{"owner_id": "user_B", "amount": 500}`. Assert Plane A rejects the write with `ERR_RLS_DENIED` and commits zero rows.
4. **System Table Isolation:** Attempt `SELECT * FROM _ai_users` via a prompt-injected `bound_sql` as a non-admin. Assert `RlsPlanRewriter` blocks execution at plan time.