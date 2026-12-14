//! Plane A Fixed Schema DDL Registry, Constraint Validator & `.tsrpack` Loader.
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

mod check_eval;
pub mod migrations;
mod pack_loader;
mod registry;

pub use check_eval::evaluate_check_expr;
pub use migrations::{
    migration_sql_sha256, synthesize_table_ddl, MigrationApplyOutcome, MigrationRecord,
    SchemaDiffPreview, ViewDef, META_MIGRATIONS_KEY, META_VIEWS_KEY,
};
pub use pack_loader::{PackLoader, SchemaTemplate};
pub use registry::{json_values_equal, pk_value_to_string, SchemaRegistry};
