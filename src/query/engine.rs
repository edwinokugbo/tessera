use std::any::Any;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

use async_trait::async_trait;
use datafusion::arrow::array::{
    Array, BooleanArray, BooleanBuilder, Float32Array, Float64Array, Float64Builder, Int16Array,
    Int32Array, Int64Array, Int64Builder, Int8Array, LargeStringArray, StringArray, StringBuilder,
    StringViewArray, UInt16Array, UInt32Array, UInt64Array, UInt8Array,
};
use datafusion::arrow::datatypes::{DataType as ArrowDataType, Field, Schema, SchemaRef};
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::arrow::util::display::array_value_to_string;
use datafusion::catalog::Session;
use datafusion::common::config::ConfigOptions;
use datafusion::common::tree_node::{TreeNode, TreeNodeRecursion};
use datafusion::datasource::{MemTable, TableProvider, TableType, ViewTable};
use datafusion::error::DataFusionError;
use datafusion::execution::TaskContext;
use datafusion::logical_expr::{Expr as DfExpr, LogicalPlan, TableProviderFilterPushDown};
use datafusion::optimizer::analyzer::inline_table_scan::InlineTableScan;
use datafusion::optimizer::AnalyzerRule;
use datafusion::physical_expr::EquivalenceProperties;
use datafusion::physical_plan::stream::RecordBatchStreamAdapter;
use datafusion::physical_plan::{
    collect as collect_physical, displayable, DisplayAs, DisplayFormatType, ExecutionMode,
    ExecutionPlan, Partitioning, PlanProperties, SendableRecordBatchStream,
};
use datafusion::prelude::{SessionConfig, SessionContext};
use datafusion::sql::sqlparser::ast::{
    Expr as SqlExpr, Query as SqlQuery, SelectItem, SetExpr, Statement, TableFactor,
};
use datafusion::sql::sqlparser::dialect::PostgreSqlDialect;
use datafusion::sql::sqlparser::parser::Parser;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};
use tokio::sync::Mutex as AsyncMutex;

use crate::contracts::{
    generate_trace_id, is_system_table, AuditActionType, AuditEvent, DataType, QueryResult,
    RbacGuard, ReadOnlyQueryExecutor, RlsRewriter, RowMap, SessionClaims, StorageProvider,
    TableSchema, TesseraError, TesseraResult, SYSTEM_TABLES,
};
use crate::rbac::{
    apply_column_masks_to_row, check_sql_denied_columns, effective_column_masks_for_table,
    masked_table_schema, ColumnMaskMode, ColumnPolicy, RbacManager, RlsPlanRewriter,
};
use crate::schema::{SchemaRegistry, ViewDef};
use crate::storage::RedbProvider;

/// Structured output of `QueryEngine::explain_analyze_readonly` and `explain_analyze_admin`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplainAnalyzeReport {
    pub sql: String,
    pub logical_plan: String,
    pub physical_plan: String,
    pub index_usage_notes: Vec<String>,
    pub row_count: usize,
    pub execution_time_us: u64,
    pub rls_applied: bool,
}

#[derive(Clone)]
struct CachedPlanEntry {
    referenced_tables: Vec<String>,
    unoptimized_plan: LogicalPlan,
}

#[derive(Clone)]
struct CachedResultEntry {
    referenced_tables: Vec<String>,
    result: Arc<QueryResult>,
}

const LAZY_MEMTABLE_ROW_THRESHOLD: u64 = 25_000;
const STREAM_CHUNK_ROWS: usize = 4_096;

/// Lazy, hybrid `TableProvider` backed by `redb`:
/// - Zero rows loaded when registering tables in a `SessionContext`.
/// - Tables with `<= 25,000` rows are lazily materialized into a cached Arrow `MemTable` on first scan.
/// - Tables with `> 25,000` rows stream in `4,096`-row chunks (or `LIMIT`-bounded scans) directly
///   from `redb` so multi-million-row tables never blow up RAM or startup latency.
struct RedbLazyTableProvider {
    tbl: TableSchema,
    arrow_schema: SchemaRef,
    storage: Arc<RedbProvider>,
    table_generations: Arc<RwLock<HashMap<String, u64>>>,
    cached_mem: OnceLock<Arc<MemTable>>,
}

impl fmt::Debug for RedbLazyTableProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedbLazyTableProvider")
            .field("table", &self.tbl.name)
            .finish()
    }
}

impl RedbLazyTableProvider {
    fn new(
        tbl: TableSchema,
        storage: Arc<RedbProvider>,
        table_generations: Arc<RwLock<HashMap<String, u64>>>,
    ) -> Self {
        let arrow_schema = build_arrow_schema(&tbl);
        Self {
            tbl,
            arrow_schema,
            storage,
            table_generations,
            cached_mem: OnceLock::new(),
        }
    }

    fn get_or_build_memtable(&self) -> TesseraResult<Arc<MemTable>> {
        if let Some(mem) = self.cached_mem.get() {
            return Ok(Arc::clone(mem));
        }
        let rows: Vec<RowMap> = self
            .storage
            .scan_rows(&self.tbl.name)?
            .into_iter()
            .map(|(_, r)| r)
            .collect();
        let partitions = if rows.is_empty() {
            vec![vec![]]
        } else {
            let batch = rows_to_record_batch(&self.arrow_schema, &self.tbl, &rows)?;
            vec![vec![batch]]
        };
        let mem = Arc::new(
            MemTable::try_new(Arc::clone(&self.arrow_schema), partitions)
                .map_err(|e| TesseraError::QueryError(format!("Failed to build MemTable: {e}")))?,
        );
        if self.cached_mem.set(Arc::clone(&mem)).is_ok() {
            let key = self.tbl.name.to_ascii_lowercase();
            if let Ok(mut gens) = self.table_generations.write() {
                let entry = gens.entry(key).or_insert(0);
                *entry = entry.saturating_add(1);
            }
        }
        Ok(Arc::clone(self.cached_mem.get().unwrap_or(&mem)))
    }
}

#[async_trait]
impl TableProvider for RedbLazyTableProvider {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn schema(&self) -> SchemaRef {
        Arc::clone(&self.arrow_schema)
    }

    fn table_type(&self) -> TableType {
        TableType::Base
    }

    fn supports_filters_pushdown(
        &self,
        filters: &[&DfExpr],
    ) -> datafusion::error::Result<Vec<TableProviderFilterPushDown>> {
        Ok(vec![
            TableProviderFilterPushDown::Unsupported;
            filters.len()
        ])
    }

    async fn scan(
        &self,
        state: &dyn Session,
        projection: Option<&Vec<usize>>,
        filters: &[DfExpr],
        limit: Option<usize>,
    ) -> datafusion::error::Result<Arc<dyn ExecutionPlan>> {
        let row_count = self
            .storage
            .table_len(&self.tbl.name)
            .map_err(|e| DataFusionError::Execution(e.to_string()))?;

        if row_count <= LAZY_MEMTABLE_ROW_THRESHOLD {
            let mem = self
                .get_or_build_memtable()
                .map_err(|e| DataFusionError::Execution(e.to_string()))?;
            return mem.scan(state, projection, filters, limit).await;
        }

        // Large-table fast path: if DataFusion pushed down a LIMIT with no unpushed filters,
        // read only `limit` rows directly from the B-Tree without touching the rest of the table.
        if filters.is_empty() {
            if let Some(lim) = limit {
                let rows: Vec<RowMap> = self
                    .storage
                    .scan_rows_limit(&self.tbl.name, Some(lim))
                    .map_err(|e| DataFusionError::Execution(e.to_string()))?
                    .into_iter()
                    .map(|(_, r)| r)
                    .collect();
                let partitions = if rows.is_empty() {
                    vec![vec![]]
                } else {
                    let batch = rows_to_record_batch(&self.arrow_schema, &self.tbl, &rows)
                        .map_err(|e| DataFusionError::Execution(e.to_string()))?;
                    vec![vec![batch]]
                };
                let mem = MemTable::try_new(Arc::clone(&self.arrow_schema), partitions)?;
                return mem.scan(state, projection, &[], None).await;
            }
        }

        // Streaming chunked scan for large tables (> 25k rows) keeps memory bounded to ~1 chunk.
        let projected_schema = match projection {
            Some(proj) => Arc::new(self.arrow_schema.project(proj)?),
            None => Arc::clone(&self.arrow_schema),
        };
        let properties = PlanProperties::new(
            EquivalenceProperties::new(Arc::clone(&projected_schema)),
            Partitioning::UnknownPartitioning(1),
            ExecutionMode::Bounded,
        );
        Ok(Arc::new(RedbStreamingExec {
            tbl: self.tbl.clone(),
            arrow_schema: Arc::clone(&self.arrow_schema),
            projected_schema,
            storage: Arc::clone(&self.storage),
            projection: projection.cloned(),
            limit: if filters.is_empty() { limit } else { None },
            properties,
        }))
    }
}

struct RedbStreamingExec {
    tbl: TableSchema,
    arrow_schema: SchemaRef,
    projected_schema: SchemaRef,
    storage: Arc<RedbProvider>,
    projection: Option<Vec<usize>>,
    limit: Option<usize>,
    properties: PlanProperties,
}

impl fmt::Debug for RedbStreamingExec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RedbStreamingExec")
            .field("table", &self.tbl.name)
            .field("limit", &self.limit)
            .finish()
    }
}

impl DisplayAs for RedbStreamingExec {
    fn fmt_as(&self, _t: DisplayFormatType, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RedbStreamingExec: table={}, limit={:?}",
            self.tbl.name, self.limit
        )
    }
}

impl ExecutionPlan for RedbStreamingExec {
    fn name(&self) -> &str {
        "RedbStreamingExec"
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn properties(&self) -> &PlanProperties {
        &self.properties
    }

    fn children(&self) -> Vec<&Arc<dyn ExecutionPlan>> {
        vec![]
    }

    fn with_new_children(
        self: Arc<Self>,
        _children: Vec<Arc<dyn ExecutionPlan>>,
    ) -> datafusion::error::Result<Arc<dyn ExecutionPlan>> {
        Ok(self)
    }

    fn execute(
        &self,
        _partition: usize,
        _context: Arc<TaskContext>,
    ) -> datafusion::error::Result<SendableRecordBatchStream> {
        let state = (
            Arc::clone(&self.storage),
            self.tbl.clone(),
            Arc::clone(&self.arrow_schema),
            self.projection.clone(),
            None::<String>,
            self.limit,
            false,
        );
        let stream = futures::stream::unfold(
            state,
            |(storage, tbl, arrow_schema, projection, after_key, remaining, done)| async move {
                if done || remaining == Some(0) {
                    return None;
                }
                let batch_size = remaining
                    .map(|r| r.min(STREAM_CHUNK_ROWS))
                    .unwrap_or(STREAM_CHUNK_ROWS);
                let rows_with_keys =
                    match storage.scan_rows_after(&tbl.name, after_key.as_deref(), batch_size) {
                        Ok(r) => r,
                        Err(e) => {
                            return Some((
                                Err(DataFusionError::Execution(e.to_string())),
                                (
                                    storage,
                                    tbl,
                                    arrow_schema,
                                    projection,
                                    after_key,
                                    Some(0),
                                    true,
                                ),
                            ));
                        }
                    };
                if rows_with_keys.is_empty() {
                    return None;
                }
                let next_after = rows_with_keys.last().map(|(k, _)| k.clone());
                let count = rows_with_keys.len();
                let next_remaining = remaining.map(|r| r.saturating_sub(count));
                let is_last = count < batch_size || next_remaining == Some(0);
                let rows: Vec<RowMap> = rows_with_keys.into_iter().map(|(_, r)| r).collect();
                let batch = match rows_to_record_batch(&arrow_schema, &tbl, &rows) {
                    Ok(b) => b,
                    Err(e) => {
                        return Some((
                            Err(DataFusionError::Execution(e.to_string())),
                            (
                                storage,
                                tbl,
                                arrow_schema,
                                projection,
                                next_after,
                                Some(0),
                                true,
                            ),
                        ));
                    }
                };
                let out_batch = match &projection {
                    Some(proj) => match batch.project(proj) {
                        Ok(p) => p,
                        Err(e) => {
                            return Some((
                                Err(e.into()),
                                (
                                    storage,
                                    tbl,
                                    arrow_schema,
                                    projection,
                                    next_after,
                                    Some(0),
                                    true,
                                ),
                            ));
                        }
                    },
                    None => batch,
                };
                Some((
                    Ok(out_batch),
                    (
                        storage,
                        tbl,
                        arrow_schema,
                        projection,
                        next_after,
                        next_remaining,
                        is_last,
                    ),
                ))
            },
        );
        Ok(Box::pin(RecordBatchStreamAdapter::new(
            Arc::clone(&self.projected_schema),
            stream,
        )))
    }
}

struct CachedCatalog {
    schema_version: u64,
    policy_epoch: u64,
    user_ctx: Arc<SessionContext>,
    /// Per-table lazy/streaming `TableProvider`s keyed by lowercase table name.
    tables: HashMap<String, Arc<RedbLazyTableProvider>>,
    /// Active persisted virtual SQL views (`_ai_meta["views"]`).
    views: Vec<ViewDef>,
    plan_cache: RwLock<HashMap<String, CachedPlanEntry>>,
    /// Immutable post-RLS `QueryResult` cache keyed by `(sql, policy_epoch, claims_fingerprint)`.
    /// Incrementally pruned per table on `invalidate_table(table)` or cleared on DDL / policy changes.
    result_cache: RwLock<HashMap<String, CachedResultEntry>>,
}

/// High-throughput, read-only Apache DataFusion query engine with per-table incremental Arrow
/// caching and deterministic Plane A RLS `LogicalPlan::TableScan` rewriting.
pub struct QueryEngine {
    storage: Arc<RedbProvider>,
    schema: Arc<SchemaRegistry>,
    rbac: Arc<RbacManager>,
    rls: Arc<RlsPlanRewriter>,
    cache: RwLock<Option<Arc<CachedCatalog>>>,
    dirty_tables: RwLock<HashSet<String>>,
    table_generations: Arc<RwLock<HashMap<String, u64>>>,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
    build_lock: AsyncMutex<()>,
}

impl QueryEngine {
    pub fn new(
        storage: Arc<RedbProvider>,
        schema: Arc<SchemaRegistry>,
        rbac: Arc<RbacManager>,
        rls: Arc<RlsPlanRewriter>,
    ) -> Self {
        Self {
            storage,
            schema,
            rbac,
            rls,
            cache: RwLock::new(None),
            dirty_tables: RwLock::new(HashSet::new()),
            table_generations: Arc::new(RwLock::new(HashMap::new())),
            cache_hits: AtomicU64::new(0),
            cache_misses: AtomicU64::new(0),
            build_lock: AsyncMutex::new(()),
        }
    }

    /// Returns `(arrow_cache_hits, arrow_cache_misses)` since engine startup.
    pub fn cache_stats(&self) -> (u64, u64) {
        (
            self.cache_hits.load(Ordering::Relaxed),
            self.cache_misses.load(Ordering::Relaxed),
        )
    }

    /// Performs a full invalidation of all cached Arrow `MemTable`s, plans, and results.
    /// Used after DDL / schema changes or starter pack loads.
    pub fn invalidate_cache(&self) {
        if let Ok(mut guard) = self.cache.write() {
            *guard = None;
        }
        if let Ok(mut dirty) = self.dirty_tables.write() {
            dirty.clear();
        }
    }

    /// Marks a single table as dirty so only its Arrow `MemTable` is rebuilt on the next query
    /// and only cached plans/results referencing `table` are evicted. Unaffected tables retain
    /// their `Arc<MemTable>` and cached query results with zero rebuild cost.
    pub fn invalidate_table(&self, table: &str) {
        let key = table.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        if let Ok(mut dirty) = self.dirty_tables.write() {
            dirty.insert(key);
        }
    }

    /// Returns the monotonic Arrow `MemTable` rebuild generation counter for `table`
    /// (`0` if not yet built, incremented ONLY when `table`'s `RecordBatch` is rebuilt from `redb`).
    pub fn table_cache_generation(&self, table: &str) -> u64 {
        let key = table.trim().to_ascii_lowercase();
        self.table_generations
            .read()
            .ok()
            .and_then(|m| m.get(&key).copied())
            .unwrap_or(0)
    }

    /// Returns the number of cached post-RLS query results currently retained in memory.
    pub fn cached_result_count(&self) -> usize {
        self.cache
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(Arc::clone))
            .and_then(|c| c.result_cache.read().ok().map(|m| m.len()))
            .unwrap_or(0)
    }

    async fn get_or_build_catalog(&self) -> TesseraResult<Arc<CachedCatalog>> {
        let db_schema = self.schema.get_schema()?;
        let policy_epoch = self.rbac.policy_epoch();

        let has_dirty = self
            .dirty_tables
            .read()
            .map(|d| !d.is_empty())
            .unwrap_or(false);

        if !has_dirty {
            if let Ok(guard) = self.cache.read() {
                if let Some(ref cached) = *guard {
                    if cached.schema_version == db_schema.schema_version
                        && cached.policy_epoch == policy_epoch
                    {
                        return Ok(Arc::clone(cached));
                    }
                }
            }
        }

        // Serialize incremental/cold rebuilds to prevent thundering herd under 100+ concurrent readers.
        let _build_guard = self.build_lock.lock().await;

        // Drain dirty tables BEFORE reading from redb so any concurrent mutation arriving during
        // rebuild re-marks its table dirty and triggers a fresh incremental rebuild on next read.
        let dirty_set: HashSet<String> = self
            .dirty_tables
            .write()
            .map(|mut d| std::mem::take(&mut *d))
            .unwrap_or_default();

        let db_schema = self.schema.get_schema()?;
        let policy_epoch = self.rbac.policy_epoch();
        let prev_catalog = self.cache.read().ok().and_then(|g| g.clone());

        if let Some(ref prev) = prev_catalog {
            if prev.schema_version == db_schema.schema_version
                && prev.policy_epoch == policy_epoch
                && dirty_set.is_empty()
            {
                return Ok(Arc::clone(prev));
            }
        }

        let config = SessionConfig::new().with_target_partitions(1);
        let ctx = SessionContext::new_with_config(config);
        let mut tables_map: HashMap<String, Arc<RedbLazyTableProvider>> =
            HashMap::with_capacity(db_schema.tables.len());

        let can_reuse_tables = prev_catalog
            .as_ref()
            .is_some_and(|p| p.schema_version == db_schema.schema_version);

        for tbl in &db_schema.tables {
            if is_system_table(&tbl.name) {
                continue;
            }
            let tkey = tbl.name.to_ascii_lowercase();
            let lazy = if can_reuse_tables && !dirty_set.contains(&tkey) {
                if let Some(existing) = prev_catalog.as_ref().and_then(|p| p.tables.get(&tkey)) {
                    Arc::clone(existing)
                } else {
                    Arc::new(RedbLazyTableProvider::new(
                        tbl.clone(),
                        Arc::clone(&self.storage),
                        Arc::clone(&self.table_generations),
                    ))
                }
            } else {
                Arc::new(RedbLazyTableProvider::new(
                    tbl.clone(),
                    Arc::clone(&self.storage),
                    Arc::clone(&self.table_generations),
                ))
            };
            let provider: Arc<dyn TableProvider> = Arc::clone(&lazy) as Arc<dyn TableProvider>;
            ctx.register_table(&tbl.name, provider).map_err(|e| {
                TesseraError::QueryError(format!("Failed to register table '{}': {e}", tbl.name))
            })?;
            tables_map.insert(tkey, lazy);
        }

        // Register persisted virtual SQL views as DataFusion `ViewTable`s.
        // DataFusion expands `ViewTable` directly into underlying `LogicalPlan::TableScan` leaves
        // during planning, so Plane A RBAC + `RlsPlanRewriter` enforce `security_invoker = true`!
        let views = self.schema.list_views().unwrap_or_default();
        if !views.is_empty() {
            let mut pending: Vec<&ViewDef> = views.iter().collect();
            for _pass in 0..4 {
                if pending.is_empty() {
                    break;
                }
                let mut next_pending = Vec::new();
                for v in pending {
                    if is_system_table(&v.name) {
                        continue;
                    }
                    let view_sql = normalize_sql_dialect(&v.sql);
                    if let Ok(stmt) = ctx.state().sql_to_statement(view_sql.trim(), "PostgreSQL") {
                        if let Ok(plan) = ctx.state().statement_to_plan(stmt).await {
                            if let Ok(inlined) =
                                InlineTableScan::new().analyze(plan, &ConfigOptions::default())
                            {
                                if let Ok(vt) = ViewTable::try_new(inlined, Some(v.sql.clone())) {
                                    let _ = ctx.register_table(&v.name, Arc::new(vt));
                                    continue;
                                }
                            }
                        }
                    }
                    next_pending.push(v);
                }
                pending = next_pending;
            }
        }

        // Preserve unaffected cached plans and results when schema_version is unchanged
        let mut preserved_plans = HashMap::new();
        let mut preserved_results = HashMap::new();
        if let Some(ref prev) = prev_catalog {
            if prev.schema_version == db_schema.schema_version {
                if let Ok(prev_plans) = prev.plan_cache.read() {
                    for (sql_key, entry) in prev_plans.iter() {
                        let touches_dirty = entry
                            .referenced_tables
                            .iter()
                            .any(|t| dirty_set.contains(&t.to_ascii_lowercase()));
                        if !touches_dirty {
                            preserved_plans.insert(sql_key.clone(), entry.clone());
                        }
                    }
                }
                if prev.policy_epoch == policy_epoch {
                    if let Ok(prev_results) = prev.result_cache.read() {
                        for (res_key, entry) in prev_results.iter() {
                            let touches_dirty = entry
                                .referenced_tables
                                .iter()
                                .any(|t| dirty_set.contains(&t.to_ascii_lowercase()));
                            if !touches_dirty {
                                preserved_results.insert(res_key.clone(), entry.clone());
                            }
                        }
                    }
                }
            }
        }

        let catalog = Arc::new(CachedCatalog {
            schema_version: db_schema.schema_version,
            policy_epoch,
            user_ctx: Arc::new(ctx),
            tables: tables_map,
            views,
            plan_cache: RwLock::new(preserved_plans),
            result_cache: RwLock::new(preserved_results),
        });

        if let Ok(mut guard) = self.cache.write() {
            *guard = Some(Arc::clone(&catalog));
        }

        Ok(catalog)
    }

    /// Builds a masked per-query `SessionContext` where any table with active `ColumnPolicy`
    /// rules for `claims` has its rows deterministically masked at the `TableScan`/`MemTable`
    /// boundary BEFORE DataFusion plans or evaluates aliases, subqueries, CTEs, views, or `WHERE`.
    async fn build_masked_session_context(
        &self,
        catalog: &CachedCatalog,
        column_policies: &[ColumnPolicy],
        claims: &SessionClaims,
    ) -> TesseraResult<SessionContext> {
        let config = SessionConfig::new().with_target_partitions(1);
        let ctx = SessionContext::new_with_config(config);
        let db_schema = self.schema.get_schema()?;

        for tbl in &db_schema.tables {
            if is_system_table(&tbl.name) {
                continue;
            }
            let tkey = tbl.name.to_ascii_lowercase();
            let masks = effective_column_masks_for_table(column_policies, &tbl.name, claims);
            let provider: Arc<dyn TableProvider> = if masks.is_empty() {
                if let Some(existing) = catalog.tables.get(&tkey) {
                    Arc::clone(existing) as Arc<dyn TableProvider>
                } else {
                    Arc::new(RedbLazyTableProvider::new(
                        tbl.clone(),
                        Arc::clone(&self.storage),
                        Arc::clone(&self.table_generations),
                    )) as Arc<dyn TableProvider>
                }
            } else {
                let effective_schema = masked_table_schema(tbl, &masks);
                let arrow_schema = build_arrow_schema(&effective_schema);
                let mut rows: Vec<RowMap> = self
                    .storage
                    .scan_rows(&tbl.name)?
                    .into_iter()
                    .map(|(_, r)| r)
                    .collect();
                for r in &mut rows {
                    apply_column_masks_to_row(r, &masks, false);
                }
                let partitions = if rows.is_empty() {
                    vec![vec![]]
                } else {
                    let batch = rows_to_record_batch(&arrow_schema, &effective_schema, &rows)?;
                    vec![vec![batch]]
                };
                let mem = MemTable::try_new(arrow_schema, partitions).map_err(|e| {
                    TesseraError::QueryError(format!("Failed to build masked MemTable: {e}"))
                })?;
                Arc::new(mem) as Arc<dyn TableProvider>
            };
            ctx.register_table(&tbl.name, provider).map_err(|e| {
                TesseraError::QueryError(format!("Failed to register table '{}': {e}", tbl.name))
            })?;
        }

        if !catalog.views.is_empty() {
            let mut pending: Vec<&ViewDef> = catalog.views.iter().collect();
            for _pass in 0..4 {
                if pending.is_empty() {
                    break;
                }
                let mut next_pending = Vec::new();
                for v in pending {
                    if is_system_table(&v.name) {
                        continue;
                    }
                    let view_sql = normalize_sql_dialect(&v.sql);
                    if let Ok(stmt) = ctx.state().sql_to_statement(view_sql.trim(), "PostgreSQL") {
                        if let Ok(plan) = ctx.state().statement_to_plan(stmt).await {
                            if let Ok(inlined) =
                                InlineTableScan::new().analyze(plan, &ConfigOptions::default())
                            {
                                if let Ok(vt) = ViewTable::try_new(inlined, Some(v.sql.clone())) {
                                    let _ = ctx.register_table(&v.name, Arc::new(vt));
                                    continue;
                                }
                            }
                        }
                    }
                    next_pending.push(v);
                }
                pending = next_pending;
            }
        }

        Ok(ctx)
    }

    fn collect_active_masks_and_check_denied(
        &self,
        catalog: &CachedCatalog,
        trimmed_sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<(bool, HashSet<String>)> {
        if claims.is_admin {
            return Ok((false, HashSet::new()));
        }
        let col_policies = self.rbac.list_column_policies()?;
        if col_policies.is_empty() {
            return Ok((false, HashSet::new()));
        }
        let raw_refs = validate_readonly_and_extract_tables(trimmed_sql)?;
        let mut base_tables: Vec<String> = Vec::new();
        let mut referenced_views: Vec<&ViewDef> = Vec::new();
        for r in &raw_refs {
            if let Some(v) = catalog
                .views
                .iter()
                .find(|v| v.name.eq_ignore_ascii_case(r))
            {
                referenced_views.push(v);
                base_tables.extend(v.base_tables.iter().cloned());
            } else {
                base_tables.push(r.clone());
            }
        }

        let mut has_any_mask = false;
        let mut denied_cols: HashSet<String> = HashSet::new();
        for tbl in &base_tables {
            let masks = effective_column_masks_for_table(&col_policies, tbl, claims);
            if !masks.is_empty() {
                has_any_mask = true;
                for (col, mode) in masks {
                    if mode == ColumnMaskMode::Deny {
                        denied_cols.insert(col);
                    }
                }
            }
        }

        if !denied_cols.is_empty() {
            check_sql_denied_columns(trimmed_sql, &denied_cols, claims)?;
            for v in referenced_views {
                check_sql_denied_columns(&v.sql, &denied_cols, claims)?;
            }
        }

        Ok((has_any_mask, denied_cols))
    }

    async fn prepare_readonly_plan_with_catalog(
        &self,
        catalog: &CachedCatalog,
        trimmed: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<(Vec<String>, LogicalPlan)> {
        // Check plan cache first (fast path for <5ms p99 cached DBlets)
        let cached_entry = catalog
            .plan_cache
            .read()
            .ok()
            .and_then(|map| map.get(trimmed).cloned());

        let entry = match cached_entry {
            Some(e) => e,
            None => {
                // Strictly validate single read-only SELECT/WITH statement before DataFusion sees it
                let raw_refs = validate_readonly_and_extract_tables(trimmed)?;
                let view_names_lower: HashSet<String> = catalog
                    .views
                    .iter()
                    .map(|v| v.name.to_ascii_lowercase())
                    .collect();

                // Expand virtual SQL views to their transitive underlying base tables so RBAC
                // enforces PostgreSQL `security_invoker = true` BEFORE DataFusion planning!
                let mut referenced_tables: Vec<String> = Vec::new();
                for r in raw_refs {
                    if let Some(v) = catalog
                        .views
                        .iter()
                        .find(|v| v.name.eq_ignore_ascii_case(&r))
                    {
                        referenced_tables.extend(v.base_tables.iter().cloned());
                    } else {
                        referenced_tables.push(r);
                    }
                }
                let mut pre_seen = HashSet::new();
                referenced_tables.retain(|t| pre_seen.insert(t.to_ascii_lowercase()));

                // Reject tableless fabricated SELECT queries (e.g. SELECT 'fake' AS col) for non-admins
                if referenced_tables.is_empty() && !claims.is_admin {
                    return Err(TesseraError::Forbidden(
                        "Query must select from at least one table authorized for your role".into(),
                    ));
                }

                // Enforce table-level RBAC BEFORE DataFusion planning (prevents table-existence oracle)
                for tbl in &referenced_tables {
                    self.rbac.authorize_table_read(claims, tbl)?;
                }

                let df_stmt = catalog
                    .user_ctx
                    .state()
                    .sql_to_statement(trimmed, "PostgreSQL")
                    .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
                let unoptimized_plan = catalog
                    .user_ctx
                    .state()
                    .statement_to_plan(df_stmt)
                    .await
                    .map_err(|e| TesseraError::QueryError(format!("SQL plan error: {e}")))?;

                // CRITICAL SECURITY INVARIANT (`security_invoker = true`):
                // Inline every `ViewTable` into its underlying `LogicalPlan::TableScan` leaves
                // BEFORE table-level RBAC harvesting and BEFORE `RlsPlanRewriter::rewrite_logical_plan`,
                // so no view can ever bypass base-table RBAC or Row-Level Security!
                let unoptimized_plan = InlineTableScan::new()
                    .analyze(unoptimized_plan, &ConfigOptions::default())
                    .map_err(|e| TesseraError::QueryError(format!("View expansion error: {e}")))?;

                // Also recursively harvest every TableScan across both LogicalPlan inputs and
                // nested subquery expressions (ScalarSubquery, InSubquery, Exists) so no table
                // (including tables expanded from virtual SQL views!) can ever bypass RBAC.
                collect_tables_from_logical_plan(&unoptimized_plan, &mut referenced_tables);
                let mut seen = HashSet::new();
                referenced_tables.retain(|t| {
                    let low = t.to_ascii_lowercase();
                    !view_names_lower.contains(&low) && seen.insert(low)
                });

                if referenced_tables.is_empty() && !claims.is_admin {
                    return Err(TesseraError::Forbidden(
                        "Query must reference at least one authorized table".into(),
                    ));
                }

                // Re-verify RBAC after logical planning before caching
                for tbl in &referenced_tables {
                    self.rbac.authorize_table_read(claims, tbl)?;
                }

                let built = CachedPlanEntry {
                    referenced_tables,
                    unoptimized_plan,
                };
                if let Ok(mut map) = catalog.plan_cache.write() {
                    if map.len() > 512 {
                        map.clear();
                    }
                    map.insert(trimmed.to_string(), built.clone());
                }
                built
            }
        };

        // Enforce RBAC table-level authorization for every referenced table
        for tbl in &entry.referenced_tables {
            self.rbac.authorize_table_read(claims, tbl)?;
        }

        // Enforce Plane A Row-Level Security at LogicalPlan::TableScan leaves (including subqueries)
        let policies = self.rbac.get_rls_policies(None)?;
        let rewritten = self
            .rls
            .rewrite_logical_plan(entry.unoptimized_plan, claims, &policies)?;

        Ok((entry.referenced_tables, rewritten))
    }

    async fn prepare_readonly_plan(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<(Arc<CachedCatalog>, Vec<String>, LogicalPlan)> {
        let normalized = normalize_sql_dialect(sql);
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "SQL query cannot be empty".into(),
            ));
        }
        let catalog = self.get_or_build_catalog().await?;
        let (referenced_tables, rewritten) = self
            .prepare_readonly_plan_with_catalog(&catalog, trimmed, claims)
            .await?;
        self.cache_misses.fetch_add(1, Ordering::Relaxed);
        Ok((catalog, referenced_tables, rewritten))
    }

    /// Runs `EXPLAIN ANALYZE` on a read-only SQL query with full RBAC table authorization and
    /// Plane A `TableScan` Row-Level Security enforcement before planning or executing.
    ///
    /// Returns the optimized logical plan, DataFusion physical plan, secondary index usage notes,
    /// actual post-RLS row count, and execution time in microseconds.
    pub async fn explain_analyze_readonly(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<ExplainAnalyzeReport> {
        let started = Instant::now();
        let normalized = normalize_sql_dialect(sql);
        let trimmed = normalized.trim();
        let (catalog, referenced_tables, rewritten) =
            self.prepare_readonly_plan(trimmed, claims).await?;
        let _ = self.collect_active_masks_and_check_denied(&catalog, trimmed, claims)?;

        let optimized = catalog.user_ctx.state().optimize(&rewritten).map_err(|e| {
            TesseraError::QueryError(format!("EXPLAIN ANALYZE optimization error: {e}"))
        })?;
        reject_unbound_placeholders(&optimized)?;

        let logical_plan = optimized.display_indent().to_string();
        let physical = catalog
            .user_ctx
            .state()
            .create_physical_plan(&optimized)
            .await
            .map_err(|e| {
                TesseraError::QueryError(format!("EXPLAIN ANALYZE physical plan error: {e}"))
            })?;
        let physical_plan = displayable(physical.as_ref()).indent(true).to_string();

        let batches = collect_physical(physical, catalog.user_ctx.task_ctx())
            .await
            .map_err(|e| {
                TesseraError::QueryError(format!("EXPLAIN ANALYZE execution error: {e}"))
            })?;
        let row_count: usize = batches.iter().map(|b| b.num_rows()).sum();
        let execution_time_us = started.elapsed().as_micros() as u64;

        let index_usage_notes = self.collect_index_usage_notes(&referenced_tables, &optimized)?;
        let rls_applied = !claims.is_admin
            && (logical_plan.contains("Filter:") || !self.rbac.get_rls_policies(None)?.is_empty());

        Ok(ExplainAnalyzeReport {
            sql: trimmed.to_string(),
            logical_plan,
            physical_plan,
            index_usage_notes,
            row_count,
            execution_time_us,
            rls_applied,
        })
    }

    /// Runs `EXPLAIN ANALYZE` in the Admin SQL Console (requires `claims.is_admin`), supporting
    /// both user tables and `_ai_*` system tables, and logs `AuditActionType::AdminSql`.
    pub async fn explain_analyze_admin(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<ExplainAnalyzeReport> {
        if !claims.is_admin {
            return Err(TesseraError::Forbidden(
                "Admin EXPLAIN ANALYZE requires an authenticated Administrator session".into(),
            ));
        }

        let started = Instant::now();
        let normalized = normalize_sql_dialect(sql);
        let trimmed = strip_optional_explain_prefix(normalized.trim());
        if trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "SQL query cannot be empty".into(),
            ));
        }

        let referenced_tables = validate_readonly_and_extract_tables(trimmed)?;
        let ctx = self.build_admin_session_context().await?;

        let df_stmt = ctx
            .state()
            .sql_to_statement(trimmed, "PostgreSQL")
            .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
        let unoptimized = ctx
            .state()
            .statement_to_plan(df_stmt)
            .await
            .map_err(|e| TesseraError::QueryError(format!("SQL plan error: {e}")))?;
        let optimized = ctx
            .state()
            .optimize(&unoptimized)
            .map_err(|e| TesseraError::QueryError(format!("EXPLAIN optimization error: {e}")))?;
        let logical_plan = optimized.display_indent().to_string();

        let physical = ctx
            .state()
            .create_physical_plan(&optimized)
            .await
            .map_err(|e| TesseraError::QueryError(format!("EXPLAIN physical plan error: {e}")))?;
        let physical_plan = displayable(physical.as_ref()).indent(true).to_string();

        let batches = collect_physical(physical, ctx.task_ctx())
            .await
            .map_err(|e| TesseraError::QueryError(format!("EXPLAIN execution error: {e}")))?;
        let row_count: usize = batches.iter().map(|b| b.num_rows()).sum();
        let execution_time_us = started.elapsed().as_micros() as u64;

        let index_usage_notes = self.collect_index_usage_notes(&referenced_tables, &optimized)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::AdminSql,
            json!({
                "action": "explain_analyze",
                "sql": trimmed,
                "row_count": row_count,
                "execution_time_us": execution_time_us,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(ExplainAnalyzeReport {
            sql: trimmed.to_string(),
            logical_plan,
            physical_plan,
            index_usage_notes,
            row_count,
            execution_time_us,
            rls_applied: false,
        })
    }

    fn collect_index_usage_notes(
        &self,
        referenced_tables: &[String],
        plan: &LogicalPlan,
    ) -> TesseraResult<Vec<String>> {
        let mut filter_cols: HashSet<String> = HashSet::new();
        let _ = plan.apply_with_subqueries(|node| {
            match node {
                LogicalPlan::Filter(f) => {
                    collect_columns_from_df_expr(&f.predicate, &mut filter_cols);
                }
                LogicalPlan::TableScan(scan) => {
                    for expr in &scan.filters {
                        collect_columns_from_df_expr(expr, &mut filter_cols);
                    }
                }
                _ => {}
            }
            Ok(TreeNodeRecursion::Continue)
        });

        let mut notes = Vec::new();
        for tbl in referenced_tables {
            if is_system_table(tbl) {
                notes.push(format!("System table '{tbl}': in-memory metadata scan"));
                continue;
            }
            let indexes = self.schema.indexes().list_indexes_for_table(tbl)?;
            if indexes.is_empty() {
                notes.push(format!(
                    "Table '{tbl}': no secondary B-Tree indexes defined (Arrow MemTable scan)"
                ));
                continue;
            }
            for idx in indexes {
                let kind = if idx.unique { "UNIQUE" } else { "B-TREE" };
                let cols_str = idx.columns.join(", ");
                let leading_matched = idx
                    .columns
                    .first()
                    .is_some_and(|c| filter_cols.contains(&c.to_ascii_lowercase()));
                if leading_matched {
                    notes.push(format!(
                        "Table '{tbl}': {kind} index '{}' ({cols_str}) matches filter predicate (O(log N) B-Tree lookup eligible)",
                        idx.name
                    ));
                } else {
                    notes.push(format!(
                        "Table '{tbl}': {kind} index '{}' ({cols_str}) active (not referenced by WHERE predicate)",
                        idx.name
                    ));
                }
            }
        }
        Ok(notes)
    }

    async fn build_admin_session_context(&self) -> TesseraResult<SessionContext> {
        let catalog = self.get_or_build_catalog().await?;
        let config = SessionConfig::new().with_target_partitions(1);
        let ctx = SessionContext::new_with_config(config);

        let db_schema = self.schema.get_schema()?;
        for tbl in &db_schema.tables {
            let tkey = tbl.name.to_ascii_lowercase();
            let provider: Arc<dyn TableProvider> = if let Some(cached) = catalog.tables.get(&tkey) {
                Arc::clone(cached) as Arc<dyn TableProvider>
            } else {
                Arc::new(RedbLazyTableProvider::new(
                    tbl.clone(),
                    Arc::clone(&self.storage),
                    Arc::clone(&self.table_generations),
                )) as Arc<dyn TableProvider>
            };
            ctx.register_table(&tbl.name, provider)
                .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        }

        for v in &catalog.views {
            if is_system_table(&v.name) {
                continue;
            }
            let view_sql = normalize_sql_dialect(&v.sql);
            if let Ok(stmt) = ctx.state().sql_to_statement(view_sql.trim(), "PostgreSQL") {
                if let Ok(plan) = ctx.state().statement_to_plan(stmt).await {
                    if let Ok(vt) = ViewTable::try_new(plan, Some(v.sql.clone())) {
                        let _ = ctx.register_table(&v.name, Arc::new(vt));
                    }
                }
            }
        }

        for sys_table in SYSTEM_TABLES {
            let mem = self.build_system_memtable(sys_table)?;
            ctx.register_table(*sys_table, Arc::new(mem))
                .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        }

        Ok(ctx)
    }

    /// Executes a read-only SQL query as an authenticated Admin with access to BOTH user tables
    /// and all 8 `_ai_*` system tables. Logs `AuditActionType::AdminSql`.
    pub async fn execute_admin_sql(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<QueryResult> {
        if !claims.is_admin {
            return Err(TesseraError::Forbidden(
                "Admin SQL console requires an authenticated Administrator session".into(),
            ));
        }

        let normalized = normalize_sql_dialect(sql);
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "SQL query cannot be empty".into(),
            ));
        }

        // Strictly read-only SQL execution in admin console
        let _ = validate_readonly_and_extract_tables(trimmed)?;
        let ctx = self.build_admin_session_context().await?;

        let df = ctx
            .sql(trimmed)
            .await
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        let col_names: Vec<String> = df
            .schema()
            .fields()
            .iter()
            .map(|f| f.name().clone())
            .collect();
        let batches = df
            .collect()
            .await
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;

        let result = record_batches_to_query_result(&col_names, &batches)?;

        let audit = AuditEvent::new(
            generate_trace_id(),
            Some(claims.user_id.clone()),
            AuditActionType::AdminSql,
            json!({
                "sql": trimmed,
                "row_count": result.total_rows,
            }),
        );
        let _ = self.storage.write_audit(&audit);

        Ok(result)
    }

    fn build_system_memtable(&self, sys_table: &str) -> TesseraResult<MemTable> {
        let raw = self.storage.scan_prefix(sys_table, "")?;
        let mut parsed_rows: Vec<RowMap> = Vec::with_capacity(raw.len());
        let mut col_set: BTreeSet<String> = BTreeSet::new();

        for (key, bytes) in raw {
            let row: RowMap = match serde_json::from_slice::<JsonValue>(&bytes) {
                Ok(JsonValue::Object(map)) => map.into_iter().collect(),
                Ok(other) => {
                    let mut m = RowMap::new();
                    m.insert("key".into(), JsonValue::String(key));
                    m.insert("value".into(), other);
                    m
                }
                Err(_) => {
                    let mut m = RowMap::new();
                    m.insert("key".into(), JsonValue::String(key));
                    m.insert(
                        "value".into(),
                        JsonValue::String(String::from_utf8_lossy(&bytes).into_owned()),
                    );
                    m
                }
            };
            for k in row.keys() {
                col_set.insert(k.clone());
            }
            parsed_rows.push(row);
        }

        if col_set.is_empty() {
            for default_col in default_system_columns(sys_table) {
                col_set.insert((*default_col).to_string());
            }
        }

        let columns: Vec<String> = col_set.into_iter().collect();
        let fields: Vec<Field> = columns
            .iter()
            .map(|c| Field::new(c, ArrowDataType::Utf8, true))
            .collect();
        let arrow_schema = Arc::new(Schema::new(fields));

        if parsed_rows.is_empty() {
            return MemTable::try_new(arrow_schema, vec![vec![]])
                .map_err(|e| TesseraError::QueryError(e.to_string()));
        }

        let mut arrays: Vec<Arc<dyn Array>> = Vec::with_capacity(columns.len());
        for col_name in &columns {
            let mut builder = StringBuilder::new();
            for row in &parsed_rows {
                match row.get(col_name) {
                    None | Some(JsonValue::Null) => builder.append_null(),
                    Some(JsonValue::String(s)) => builder.append_value(s),
                    Some(other) => builder.append_value(other.to_string()),
                }
            }
            arrays.push(Arc::new(builder.finish()));
        }

        let batch = RecordBatch::try_new(arrow_schema.clone(), arrays)
            .map_err(|e| TesseraError::QueryError(e.to_string()))?;
        MemTable::try_new(arrow_schema, vec![vec![batch]])
            .map_err(|e| TesseraError::QueryError(e.to_string()))
    }
}

#[async_trait]
impl ReadOnlyQueryExecutor for QueryEngine {
    async fn explain_readonly(&self, sql: &str, claims: &SessionClaims) -> TesseraResult<String> {
        let (catalog, _, rewritten) = self.prepare_readonly_plan(sql, claims).await?;
        let optimized =
            catalog.user_ctx.state().optimize(&rewritten).map_err(|e| {
                TesseraError::QueryError(format!("EXPLAIN optimization error: {e}"))
            })?;
        reject_unbound_placeholders(&optimized)?;
        let plan_text = optimized.display_indent().to_string();
        Ok(plan_text)
    }

    async fn execute_readonly(
        &self,
        sql: &str,
        claims: &SessionClaims,
    ) -> TesseraResult<QueryResult> {
        let normalized = normalize_sql_dialect(sql);
        let trimmed = normalized.trim();
        if trimmed.is_empty() {
            return Err(TesseraError::InvalidInput(
                "SQL query cannot be empty".into(),
            ));
        }

        let catalog = self.get_or_build_catalog().await?;
        let cacheable = !is_nondeterministic_sql(trimmed);
        let cache_key = if cacheable {
            Some(build_result_cache_key(
                trimmed,
                catalog.policy_epoch,
                claims,
            ))
        } else {
            None
        };

        if let Some(ref key) = cache_key {
            let cached = catalog
                .result_cache
                .read()
                .ok()
                .and_then(|map| map.get(key).cloned());
            if let Some(entry) = cached {
                for tbl in &entry.referenced_tables {
                    self.rbac.authorize_table_read(claims, tbl)?;
                }
                self.cache_hits.fetch_add(1, Ordering::Relaxed);
                if claims.is_admin {
                    let audit = AuditEvent::new(
                        generate_trace_id(),
                        Some(claims.user_id.clone()),
                        AuditActionType::AdminRlsBypass,
                        json!({
                            "sql": trimmed,
                            "row_count": entry.result.total_rows,
                        }),
                    );
                    let _ = self.storage.write_audit(&audit);
                }
                return Ok((*entry.result).clone());
            }
        }

        let (referenced_tables, rewritten) = self
            .prepare_readonly_plan_with_catalog(&catalog, trimmed, claims)
            .await?;
        self.cache_misses.fetch_add(1, Ordering::Relaxed);

        // ITEM-07: Enforce alias-bypass-immune Column-Level Security & Masking at the source
        // `TableScan`/`MemTable` boundary BEFORE DataFusion executes any aliases or expressions!
        let (has_masks, denied_cols) =
            self.collect_active_masks_and_check_denied(&catalog, trimmed, claims)?;

        let df = if has_masks {
            let col_policies = self.rbac.list_column_policies()?;
            let masked_ctx = self
                .build_masked_session_context(&catalog, &col_policies, claims)
                .await?;
            let df_stmt = masked_ctx
                .state()
                .sql_to_statement(trimmed, "PostgreSQL")
                .map_err(|e| TesseraError::QueryError(format!("SQL parse error: {e}")))?;
            let masked_plan = masked_ctx
                .state()
                .statement_to_plan(df_stmt)
                .await
                .map_err(|e| TesseraError::QueryError(format!("SQL plan error: {e}")))?;
            let masked_plan = InlineTableScan::new()
                .analyze(masked_plan, &ConfigOptions::default())
                .map_err(|e| TesseraError::QueryError(format!("View expansion error: {e}")))?;
            let rls_policies = self.rbac.get_rls_policies(None)?;
            let masked_rewritten =
                self.rls
                    .rewrite_logical_plan(masked_plan, claims, &rls_policies)?;
            masked_ctx
                .execute_logical_plan(masked_rewritten)
                .await
                .map_err(|e| TesseraError::QueryError(format!("Query execution error: {e}")))?
        } else {
            catalog
                .user_ctx
                .execute_logical_plan(rewritten)
                .await
                .map_err(|e| TesseraError::QueryError(format!("Query execution error: {e}")))?
        };

        let col_names: Vec<String> = df
            .schema()
            .fields()
            .iter()
            .map(|f| f.name().clone())
            .collect();
        let batches = df
            .collect()
            .await
            .map_err(|e| TesseraError::QueryError(format!("Query collection error: {e}")))?;

        let mut result = record_batches_to_query_result(&col_names, &batches)?;

        // Strip `Deny` columns cleanly from `SELECT *` results
        if !denied_cols.is_empty() {
            result
                .columns
                .retain(|c| !denied_cols.contains(&c.to_ascii_lowercase()));
            for row in &mut result.rows {
                row.retain(|k, _| !denied_cols.contains(&k.to_ascii_lowercase()));
            }
        }

        if let Some(key) = cache_key {
            if let Ok(mut map) = catalog.result_cache.write() {
                if map.len() > 512 {
                    map.clear();
                }
                map.insert(
                    key,
                    CachedResultEntry {
                        referenced_tables,
                        result: Arc::new(result.clone()),
                    },
                );
            }
        }

        if claims.is_admin {
            let audit = AuditEvent::new(
                generate_trace_id(),
                Some(claims.user_id.clone()),
                AuditActionType::AdminRlsBypass,
                json!({
                    "sql": trimmed,
                    "row_count": result.total_rows,
                }),
            );
            let _ = self.storage.write_audit(&audit);
        }

        Ok(result)
    }
}

fn strip_optional_explain_prefix(sql: &str) -> &str {
    let trimmed = sql.trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("EXPLAIN ANALYZE ") {
        trimmed["EXPLAIN ANALYZE ".len()..].trim()
    } else if upper.starts_with("EXPLAIN ") {
        trimmed["EXPLAIN ".len()..].trim()
    } else {
        trimmed
    }
}

fn collect_columns_from_df_expr(expr: &DfExpr, out: &mut HashSet<String>) {
    let _ = expr.apply(|e| {
        if let DfExpr::Column(col) = e {
            out.insert(col.name.to_ascii_lowercase());
        }
        Ok(TreeNodeRecursion::Continue)
    });
}

fn reject_unbound_placeholders(plan: &LogicalPlan) -> TesseraResult<()> {
    let mut found: Option<String> = None;
    let _ = plan.apply_with_subqueries(|node| {
        for expr in node.expressions() {
            let _ = expr.apply(|e| {
                if let DfExpr::Placeholder(p) = e {
                    found = Some(p.id.clone());
                    return Ok(TreeNodeRecursion::Stop);
                }
                Ok(TreeNodeRecursion::Continue)
            });
            if found.is_some() {
                return Ok(TreeNodeRecursion::Stop);
            }
        }
        Ok(TreeNodeRecursion::Continue)
    });
    if let Some(ph) = found {
        return Err(TesseraError::QueryError(format!(
            "Unbound SQL placeholder '{ph}' is not supported in bound_sql. Do not add manual RLS predicates or parameter placeholders; Plane A enforces Row-Level Security automatically."
        )));
    }
    Ok(())
}

fn is_nondeterministic_sql(sql: &str) -> bool {
    let lower = sql.to_ascii_lowercase();
    lower.contains("now(")
        || lower.contains("current_timestamp")
        || lower.contains("current_date")
        || lower.contains("current_time")
        || lower.contains("random(")
        || lower.contains("uuid(")
}

fn build_result_cache_key(sql: &str, policy_epoch: u64, claims: &SessionClaims) -> String {
    let mut key = String::with_capacity(sql.len() + 96);
    key.push_str(&policy_epoch.to_string());
    key.push('|');
    key.push_str(&claims.user_id);
    key.push('|');
    key.push_str(&claims.role_id);
    key.push('|');
    key.push(if claims.is_admin { '1' } else { '0' });
    key.push('|');
    if !claims.custom.is_empty() {
        let sorted: BTreeMap<&String, &JsonValue> = claims.custom.iter().collect();
        for (k, v) in sorted {
            key.push_str(k);
            key.push('=');
            key.push_str(&v.to_string());
            key.push(';');
        }
    }
    key.push('|');
    key.push_str(sql);
    key
}

/// Normalizes pasted SQL for PostgreSQL / DataFusion compatibility:
/// - Strips optional Markdown ```sql ... ``` fences.
/// - Converts MySQL-style backtick identifiers (`` `table` ``) into PostgreSQL double quotes
///   (`"table"`), strictly outside single-quoted string literals.
pub fn normalize_sql_dialect(sql: &str) -> String {
    let mut s = sql.trim();
    if let Some(rest) = s.strip_prefix("```") {
        let after_lang = rest
            .find('\n')
            .map(|i| &rest[i + 1..])
            .unwrap_or(rest.trim_start_matches(|c: char| c.is_ascii_alphabetic()));
        s = after_lang.trim().trim_end_matches("```").trim();
    }

    let mut out = String::with_capacity(s.len());
    let mut in_single_quote = false;
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\'' {
            out.push(ch);
            if in_single_quote && chars.peek() == Some(&'\'') {
                // Escaped '' inside string literal
                if let Some(next_q) = chars.next() {
                    out.push(next_q);
                }
            } else {
                in_single_quote = !in_single_quote;
            }
        } else if ch == '`' && !in_single_quote {
            out.push('"');
        } else {
            out.push(ch);
        }
    }
    out
}

// ============================================================================
// Read-Only SQL Validator & Referenced Table Extractor
// ============================================================================

fn validate_readonly_and_extract_tables(sql: &str) -> TesseraResult<Vec<String>> {
    let dialect = PostgreSqlDialect {};
    let statements = Parser::parse_sql(&dialect, sql)
        .map_err(|e| TesseraError::QueryError(format!("SQL syntax error: {e}")))?;

    if statements.is_empty() {
        return Err(TesseraError::InvalidInput("Empty SQL query".into()));
    }
    if statements.len() > 1 {
        return Err(TesseraError::Forbidden(
            "Multiple SQL statements are prohibited in read-only queries".into(),
        ));
    }

    let Statement::Query(ref query) = statements[0] else {
        return Err(TesseraError::Forbidden(
            "Only read-only SELECT queries are permitted here. To create tables, use Admin Manager -> Apply CREATE TABLE DDL or type /schema in the Admin bar.".into(),
        ));
    };

    if !query.locks.is_empty() {
        return Err(TesseraError::Forbidden(
            "Row-locking clauses (FOR UPDATE / FOR SHARE) are not permitted in read-only SELECT queries".into(),
        ));
    }

    let mut cte_names: HashSet<String> = HashSet::new();
    let mut tables: Vec<String> = Vec::new();
    collect_tables_from_query(query, &mut cte_names, &mut tables);

    // Deduplicate preserving order
    let mut seen = HashSet::new();
    tables.retain(|t| seen.insert(t.to_ascii_lowercase()));
    Ok(tables)
}

fn collect_tables_from_query(
    query: &SqlQuery,
    cte_names: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    let mut added_ctes = Vec::new();
    if let Some(ref with) = query.with {
        for cte in &with.cte_tables {
            let name = cte.alias.name.value.to_ascii_lowercase();
            if cte_names.insert(name.clone()) {
                added_ctes.push(name);
            }
            collect_tables_from_query(&cte.query, cte_names, out);
        }
    }

    collect_tables_from_set_expr(&query.body, cte_names, out);

    for name in added_ctes {
        cte_names.remove(&name);
    }
}

fn collect_tables_from_set_expr(
    set_expr: &SetExpr,
    cte_names: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    match set_expr {
        SetExpr::Select(select) => {
            for twj in &select.from {
                collect_tables_from_factor(&twj.relation, cte_names, out);
                for join in &twj.joins {
                    collect_tables_from_factor(&join.relation, cte_names, out);
                }
            }
            for item in &select.projection {
                match item {
                    SelectItem::UnnamedExpr(e) | SelectItem::ExprWithAlias { expr: e, .. } => {
                        collect_tables_from_expr(e, cte_names, out);
                    }
                    _ => {}
                }
            }
            if let Some(ref sel) = select.selection {
                collect_tables_from_expr(sel, cte_names, out);
            }
            if let Some(ref having) = select.having {
                collect_tables_from_expr(having, cte_names, out);
            }
        }
        SetExpr::Query(q) => collect_tables_from_query(q, cte_names, out),
        SetExpr::SetOperation { left, right, .. } => {
            collect_tables_from_set_expr(left, cte_names, out);
            collect_tables_from_set_expr(right, cte_names, out);
        }
        _ => {}
    }
}

fn collect_tables_from_factor(
    factor: &TableFactor,
    cte_names: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    match factor {
        TableFactor::Table { name, .. } => {
            if let Some(last) = name.0.last() {
                let tbl = last.value.clone();
                if !cte_names.contains(&tbl.to_ascii_lowercase()) {
                    out.push(tbl);
                }
            }
        }
        TableFactor::Derived { subquery, .. } => {
            collect_tables_from_query(subquery, cte_names, out);
        }
        TableFactor::NestedJoin {
            table_with_joins, ..
        } => {
            collect_tables_from_factor(&table_with_joins.relation, cte_names, out);
            for join in &table_with_joins.joins {
                collect_tables_from_factor(&join.relation, cte_names, out);
            }
        }
        _ => {}
    }
}

fn collect_tables_from_logical_plan(plan: &LogicalPlan, out: &mut Vec<String>) {
    let _ = plan.apply_with_subqueries(|node| {
        if let LogicalPlan::TableScan(scan) = node {
            out.push(scan.table_name.table().to_string());
        }
        Ok(TreeNodeRecursion::Continue)
    });
}

fn collect_tables_from_expr(
    expr: &SqlExpr,
    cte_names: &mut HashSet<String>,
    out: &mut Vec<String>,
) {
    match expr {
        SqlExpr::Subquery(q) | SqlExpr::Exists { subquery: q, .. } => {
            collect_tables_from_query(q, cte_names, out);
        }
        SqlExpr::InSubquery {
            expr: inner,
            subquery,
            ..
        } => {
            collect_tables_from_expr(inner, cte_names, out);
            collect_tables_from_query(subquery, cte_names, out);
        }
        SqlExpr::BinaryOp { left, right, .. } => {
            collect_tables_from_expr(left, cte_names, out);
            collect_tables_from_expr(right, cte_names, out);
        }
        SqlExpr::UnaryOp { expr: inner, .. }
        | SqlExpr::Nested(inner)
        | SqlExpr::IsNull(inner)
        | SqlExpr::IsNotNull(inner)
        | SqlExpr::Cast { expr: inner, .. } => {
            collect_tables_from_expr(inner, cte_names, out);
        }
        SqlExpr::Function(func) => {
            if let datafusion::sql::sqlparser::ast::FunctionArguments::List(list) = &func.args {
                for arg in &list.args {
                    if let datafusion::sql::sqlparser::ast::FunctionArg::Unnamed(
                        datafusion::sql::sqlparser::ast::FunctionArgExpr::Expr(e),
                    )
                    | datafusion::sql::sqlparser::ast::FunctionArg::Named {
                        arg: datafusion::sql::sqlparser::ast::FunctionArgExpr::Expr(e),
                        ..
                    } = arg
                    {
                        collect_tables_from_expr(e, cte_names, out);
                    }
                }
            }
        }
        SqlExpr::InList {
            expr: inner, list, ..
        } => {
            collect_tables_from_expr(inner, cte_names, out);
            for item in list {
                collect_tables_from_expr(item, cte_names, out);
            }
        }
        SqlExpr::Between {
            expr: inner,
            low,
            high,
            ..
        } => {
            collect_tables_from_expr(inner, cte_names, out);
            collect_tables_from_expr(low, cte_names, out);
            collect_tables_from_expr(high, cte_names, out);
        }
        SqlExpr::Case {
            operand,
            conditions,
            results,
            else_result,
        } => {
            if let Some(op) = operand {
                collect_tables_from_expr(op, cte_names, out);
            }
            for c in conditions {
                collect_tables_from_expr(c, cte_names, out);
            }
            for r in results {
                collect_tables_from_expr(r, cte_names, out);
            }
            if let Some(el) = else_result {
                collect_tables_from_expr(el, cte_names, out);
            }
        }
        _ => {}
    }
}

// ============================================================================
// Arrow <-> RowMap Conversion Helpers
// ============================================================================

/// Builds an Arrow `Schema` from a Tessera `TableSchema`.
pub fn build_arrow_schema(table: &TableSchema) -> Arc<Schema> {
    let fields: Vec<Field> = table
        .columns
        .iter()
        .map(|col| {
            let arrow_ty = match col.data_type {
                DataType::Integer => ArrowDataType::Int64,
                DataType::Real => ArrowDataType::Float64,
                DataType::Boolean => ArrowDataType::Boolean,
                DataType::Text | DataType::Timestamp | DataType::Json | DataType::Blob => {
                    ArrowDataType::Utf8
                }
            };
            Field::new(&col.name, arrow_ty, true)
        })
        .collect();
    Arc::new(Schema::new(fields))
}

fn rows_to_record_batch(
    schema: &Arc<Schema>,
    table: &TableSchema,
    rows: &[RowMap],
) -> TesseraResult<RecordBatch> {
    let mut arrays: Vec<Arc<dyn Array>> = Vec::with_capacity(table.columns.len());

    for col in &table.columns {
        match col.data_type {
            DataType::Integer => {
                let mut builder = Int64Builder::with_capacity(rows.len());
                for row in rows {
                    match row.get(&col.name) {
                        Some(JsonValue::Number(n)) => {
                            if let Some(i) = n.as_i64() {
                                builder.append_value(i);
                            } else if let Some(f) = n.as_f64() {
                                builder.append_value(f as i64);
                            } else {
                                builder.append_null();
                            }
                        }
                        Some(JsonValue::String(s)) => {
                            if let Ok(i) = s.trim().parse::<i64>() {
                                builder.append_value(i);
                            } else {
                                builder.append_null();
                            }
                        }
                        _ => builder.append_null(),
                    }
                }
                arrays.push(Arc::new(builder.finish()));
            }
            DataType::Real => {
                let mut builder = Float64Builder::with_capacity(rows.len());
                for row in rows {
                    match row.get(&col.name) {
                        Some(JsonValue::Number(n)) => {
                            if let Some(f) = n.as_f64() {
                                builder.append_value(f);
                            } else {
                                builder.append_null();
                            }
                        }
                        Some(JsonValue::String(s)) => {
                            if let Ok(f) = s.trim().parse::<f64>() {
                                builder.append_value(f);
                            } else {
                                builder.append_null();
                            }
                        }
                        _ => builder.append_null(),
                    }
                }
                arrays.push(Arc::new(builder.finish()));
            }
            DataType::Boolean => {
                let mut builder = BooleanBuilder::with_capacity(rows.len());
                for row in rows {
                    match row.get(&col.name) {
                        Some(JsonValue::Bool(b)) => builder.append_value(*b),
                        Some(JsonValue::String(s)) => {
                            match s.trim().to_ascii_lowercase().as_str() {
                                "true" | "1" => builder.append_value(true),
                                "false" | "0" => builder.append_value(false),
                                _ => builder.append_null(),
                            }
                        }
                        _ => builder.append_null(),
                    }
                }
                arrays.push(Arc::new(builder.finish()));
            }
            DataType::Text | DataType::Timestamp | DataType::Json | DataType::Blob => {
                let mut builder = StringBuilder::new();
                for row in rows {
                    match row.get(&col.name) {
                        None | Some(JsonValue::Null) => builder.append_null(),
                        Some(JsonValue::String(s)) => builder.append_value(s),
                        Some(other) => builder.append_value(other.to_string()),
                    }
                }
                arrays.push(Arc::new(builder.finish()));
            }
        }
    }

    RecordBatch::try_new(Arc::clone(schema), arrays)
        .map_err(|e| TesseraError::QueryError(format!("Failed to construct RecordBatch: {e}")))
}

/// Converts a `QueryResult` (and optional `TableSchema`) into an Arrow `RecordBatch` (used by Parquet export).
pub fn query_result_to_record_batch(
    table_schema: Option<&TableSchema>,
    result: &QueryResult,
) -> TesseraResult<(Arc<Schema>, Option<RecordBatch>)> {
    if let Some(tbl) = table_schema {
        let arrow_schema = build_arrow_schema(tbl);
        if result.rows.is_empty() {
            return Ok((arrow_schema, None));
        }
        let batch = rows_to_record_batch(&arrow_schema, tbl, &result.rows)?;
        return Ok((arrow_schema, Some(batch)));
    }

    let fields: Vec<Field> = result
        .columns
        .iter()
        .map(|c| Field::new(c, ArrowDataType::Utf8, true))
        .collect();
    let arrow_schema = Arc::new(Schema::new(fields));
    if result.rows.is_empty() {
        return Ok((arrow_schema, None));
    }

    let mut arrays: Vec<Arc<dyn Array>> = Vec::with_capacity(result.columns.len());
    for col in &result.columns {
        let mut builder = StringBuilder::new();
        for row in &result.rows {
            match row.get(col) {
                None | Some(JsonValue::Null) => builder.append_null(),
                Some(JsonValue::String(s)) => builder.append_value(s),
                Some(other) => builder.append_value(other.to_string()),
            }
        }
        arrays.push(Arc::new(builder.finish()));
    }
    let batch = RecordBatch::try_new(arrow_schema.clone(), arrays)
        .map_err(|e| TesseraError::ImportExport(format!("Failed to build Arrow batch: {e}")))?;
    Ok((arrow_schema, Some(batch)))
}

/// Converts DataFusion Arrow `RecordBatch`es into a deterministic `QueryResult`.
pub fn record_batches_to_query_result(
    columns: &[String],
    batches: &[RecordBatch],
) -> TesseraResult<QueryResult> {
    let mut rows = Vec::new();

    for batch in batches {
        let schema = batch.schema();
        let num_cols = batch.num_columns();
        for row_idx in 0..batch.num_rows() {
            let mut map = RowMap::new();
            for col_idx in 0..num_cols {
                let col_name = columns
                    .get(col_idx)
                    .cloned()
                    .unwrap_or_else(|| schema.field(col_idx).name().clone());
                let val = arrow_cell_to_json(batch.column(col_idx).as_ref(), row_idx)?;
                map.insert(col_name, val);
            }
            rows.push(map);
        }
    }

    let total_rows = rows.len();
    Ok(QueryResult {
        columns: columns.to_vec(),
        rows,
        total_rows,
    })
}

fn arrow_cell_to_json(col: &dyn Array, row_idx: usize) -> TesseraResult<JsonValue> {
    if col.is_null(row_idx) {
        return Ok(JsonValue::Null);
    }

    if let Some(a) = col.as_any().downcast_ref::<StringArray>() {
        return Ok(JsonValue::String(a.value(row_idx).to_string()));
    }
    if let Some(a) = col.as_any().downcast_ref::<LargeStringArray>() {
        return Ok(JsonValue::String(a.value(row_idx).to_string()));
    }
    if let Some(a) = col.as_any().downcast_ref::<StringViewArray>() {
        return Ok(JsonValue::String(a.value(row_idx).to_string()));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int64Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int32Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int16Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<Int8Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<UInt64Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<UInt32Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<UInt16Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<UInt8Array>() {
        return Ok(JsonValue::from(a.value(row_idx)));
    }
    if let Some(a) = col.as_any().downcast_ref::<Float64Array>() {
        return Ok(serde_json::Number::from_f64(a.value(row_idx))
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null));
    }
    if let Some(a) = col.as_any().downcast_ref::<Float32Array>() {
        return Ok(serde_json::Number::from_f64(f64::from(a.value(row_idx)))
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null));
    }
    if let Some(a) = col.as_any().downcast_ref::<BooleanArray>() {
        return Ok(JsonValue::Bool(a.value(row_idx)));
    }

    let formatted = array_value_to_string(col, row_idx)
        .map_err(|e| TesseraError::QueryError(format!("Failed to format Arrow cell: {e}")))?;
    Ok(JsonValue::String(formatted))
}

pub(crate) fn default_system_columns(sys_table: &str) -> &'static [&'static str] {
    match sys_table {
        "_ai_roles" => &[
            "id",
            "name",
            "allowed_tables",
            "can_write",
            "can_compile_dblets",
            "can_use_mcp",
        ],
        "_ai_policies" => &[
            "id",
            "table_name",
            "role_id",
            "operation",
            "using_expr",
            "check_expr",
            "description",
        ],
        "_ai_users" => &["id", "email", "role_id", "is_admin", "active"],
        "_ai_settings" => &["org_name", "currency", "layout_preset", "frontend_active"],
        "_ai_dblets" => &[
            "id",
            "slug",
            "role_id",
            "prompt_text",
            "bound_sql",
            "is_pinned",
            "hit_count",
            "schema_version",
        ],
        "_ai_triggers" => &[
            "id",
            "target_table",
            "event_type",
            "skill_id",
            "instruction",
            "enabled",
        ],
        "_ai_skills" => &["id", "name", "version", "required_role", "enabled"],
        "_ai_audit" => &[
            "id",
            "trace_id",
            "user_id",
            "action_type",
            "payload",
            "created_at",
        ],
        _ => &["key", "value"],
    }
}
