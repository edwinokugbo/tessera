//! Plane A Apache DataFusion Query Execution Engine (read-only & RLS-rewritten)
//! and unified `PlaneAEngine` facade.
//! Owned by Agent 1 (Plane A Core). Zero imports from `ai/`, `skills/`, or `mcp/`.

pub mod dml;
mod engine;
pub mod pg_catalog;
mod plane_a;
pub mod realtime;
pub mod rest_filter;
pub mod triggers;

pub use dml::{
    bind_pg_parameters, count_pg_placeholders, describe_pg_statement, execute_pg_statement,
    split_pg_simple_statements, PgStatementOutcome, PgTxState,
};
pub use engine::{
    build_arrow_schema, normalize_sql_dialect, query_result_to_record_batch,
    record_batches_to_query_result, ExplainAnalyzeReport, QueryEngine,
};
pub use pg_catalog::{
    arrow_type_to_pg_oid, data_type_to_pg_oid, describe_pg_select, error_to_pg_sqlstate,
    execute_pg_select, PgColumnMeta, PgQueryOutput, PG_OID_BOOL, PG_OID_BYTEA, PG_OID_FLOAT8,
    PG_OID_INT4, PG_OID_INT8, PG_OID_JSON, PG_OID_TEXT, PG_OID_TIMESTAMPTZ,
};
pub use plane_a::{
    BatchOp, BatchOpError, BatchOpKind, BatchResult, BatchStepResult, ConflictResolution,
    CtasPreview, PlaneAEngine, TableBrowseQuery, TableFilterCond, UpsertResult, MAX_BATCH_OPS,
};
pub use realtime::{
    filter_event_for_subscriber, ChangeEvent, PendingChange, RealtimeColumnFilter,
    RealtimeDelivery, RealtimeFilterOp, RealtimeHub, RealtimeSubscription,
    DEFAULT_BROADCAST_CAPACITY, DEFAULT_MAX_SUBSCRIBERS, DEFAULT_REPLAY_CAPACITY,
};
pub use rest_filter::{
    parse_prefer_header, parse_rest_query, ParsedFilter, PreferDirectives, PreferResolution,
    RestQueryPlan,
};
pub use triggers::{compute_row_diff, eval_when_expr, parse_when_expr, WhenExpr};
