//! Plane A Authentication (Argon2id + First-Boot Claim), RBAC & PostgreSQL-Style RLS Rewriter.
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

pub mod column_security;
mod manager;
pub mod rls_rewriter;

pub use column_security::{
    apply_column_masks_to_row, check_sql_denied_columns, effective_column_masks_for_table,
    mask_json_value, masked_table_schema, schema_without_denied_columns, ColumnMaskMode,
    ColumnPolicy, COLUMN_POLICIES_KEY,
};
pub use manager::RbacManager;
pub use rls_rewriter::{parse_policy_expr, RlsPlanRewriter};
