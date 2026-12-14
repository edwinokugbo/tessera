//! Native Plane A Realtime Change Bus & Per-Subscriber RLS Visibility-Transition Filter.
//!
//! Security & Architecture invariants:
//! - Strictly Plane A: zero Plane B / AI / skills / MCP imports (Gate 1.1).
//! - Per-database isolated: every `.tsr` `PlaneAEngine` owns its own `RealtimeHub` (Rule 9).
//! - Post-commit only: `publish` / `publish_all` MUST only be called AFTER `storage.commit_tx(tx)`
//!   returns `Ok(())`. Rolled-back or failed mutations emit zero events.
//! - System table silence: `_ai_*` tables are unconditionally dropped and never enter the bus.
//! - Per-subscriber Plane A RBAC + RLS visibility-transition safety:
//!   - `INSERT`: deliver only if `new_row` passes subscriber's `PolicyOp::Select`.
//!   - `DELETE`: deliver only if `old_row` passed subscriber's `PolicyOp::Select`.
//!   - `UPDATE`:
//!     - `(can_see_old=true,  can_see_new=true)`  -> deliver `UPDATE` with both rows.
//!     - `(can_see_old=false, can_see_new=true)`  -> deliver synthetic `INSERT` (`old_record: null`).
//!     - `(can_see_old=true,  can_see_new=false)` -> deliver synthetic `DELETE` (`record: null`).
//!     - `(can_see_old=false, can_see_new=false)` -> drop silently.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use tokio::sync::broadcast;

use crate::contracts::{
    is_system_table, DataType, MutationOp, PolicyOp, RbacGuard, RlsRewriter, RowMap, SessionClaims,
    TableSchema, TesseraError, TesseraResult,
};
use crate::query::PlaneAEngine;
use crate::schema::json_values_equal;

/// Default Tokio broadcast channel capacity per `.tsr` database.
pub const DEFAULT_BROADCAST_CAPACITY: usize = 1_024;

/// Default bounded in-memory replay ring buffer capacity per `.tsr` database.
pub const DEFAULT_REPLAY_CAPACITY: usize = 512;

/// Default maximum concurrent SSE subscribers per `.tsr` database (Rule 8 blast-radius cap).
pub const DEFAULT_MAX_SUBSCRIBERS: usize = 256;

/// Pre-commit staged change collected inside a transaction and converted into a sequenced
/// `ChangeEvent` strictly AFTER `storage.commit_tx(tx)` succeeds.
#[derive(Debug, Clone)]
pub struct PendingChange {
    pub table: String,
    pub op: MutationOp,
    pub primary_key: String,
    pub old_row: Option<RowMap>,
    pub new_row: Option<RowMap>,
}

impl PendingChange {
    pub fn insert(table: impl Into<String>, pk: impl Into<String>, new_row: RowMap) -> Self {
        Self {
            table: table.into(),
            op: MutationOp::Insert,
            primary_key: pk.into(),
            old_row: None,
            new_row: Some(new_row),
        }
    }

    pub fn update(
        table: impl Into<String>,
        pk: impl Into<String>,
        old_row: RowMap,
        new_row: RowMap,
    ) -> Self {
        Self {
            table: table.into(),
            op: MutationOp::Update,
            primary_key: pk.into(),
            old_row: Some(old_row),
            new_row: Some(new_row),
        }
    }

    pub fn delete(table: impl Into<String>, pk: impl Into<String>, old_row: RowMap) -> Self {
        Self {
            table: table.into(),
            op: MutationOp::Delete,
            primary_key: pk.into(),
            old_row: Some(old_row),
            new_row: None,
        }
    }
}

/// Sequenced, committed database change event broadcast over `RealtimeHub`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeEvent {
    pub seq: u64,
    pub timestamp: DateTime<Utc>,
    pub table: String,
    pub op: MutationOp,
    pub primary_key: String,
    pub old_row: Option<RowMap>,
    pub new_row: Option<RowMap>,
}

/// Sanitized, RLS-filtered JSON payload delivered to an individual SSE subscriber.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeDelivery {
    pub seq: u64,
    pub timestamp: DateTime<Utc>,
    pub table: String,
    pub op: String,
    pub primary_key: String,
    pub record: Option<RowMap>,
    pub old_record: Option<RowMap>,
}

impl RealtimeDelivery {
    /// SSE `event:` header label (`INSERT`, `UPDATE`, or `DELETE`).
    pub fn event_name(&self) -> &str {
        &self.op
    }
}

/// RAII subscriber slot permit that decrements `active_subscribers` on drop.
#[derive(Debug)]
pub struct SubscriberPermit {
    counter: Arc<AtomicUsize>,
}

impl Drop for SubscriberPermit {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Active subscription handle containing replayed missed events, a live broadcast receiver,
/// a flag indicating whether `Last-Event-ID` fell behind the replay ring buffer, and an RAII
/// subscriber capacity permit.
pub struct RealtimeSubscription {
    pub replay_events: Vec<Arc<ChangeEvent>>,
    pub replay_truncated: bool,
    pub receiver: broadcast::Receiver<Arc<ChangeEvent>>,
    pub _permit: SubscriberPermit,
}

/// Per-database Plane A post-commit realtime broadcast hub.
pub struct RealtimeHub {
    tx: broadcast::Sender<Arc<ChangeEvent>>,
    replay: RwLock<VecDeque<Arc<ChangeEvent>>>,
    replay_capacity: usize,
    seq: AtomicU64,
    active_subscribers: Arc<AtomicUsize>,
    max_subscribers: AtomicUsize,
}

impl Default for RealtimeHub {
    fn default() -> Self {
        Self::new()
    }
}

impl RealtimeHub {
    /// Creates a `RealtimeHub` with default production capacities (1024 broadcast, 512 replay,
    /// 256 concurrent subscribers).
    pub fn new() -> Self {
        Self::with_limits(
            DEFAULT_BROADCAST_CAPACITY,
            DEFAULT_REPLAY_CAPACITY,
            DEFAULT_MAX_SUBSCRIBERS,
        )
    }

    /// Creates a `RealtimeHub` with custom capacities (useful for unit/integration testing).
    pub fn with_limits(
        broadcast_capacity: usize,
        replay_capacity: usize,
        max_subscribers: usize,
    ) -> Self {
        let (tx, _rx) = broadcast::channel(broadcast_capacity.max(1));
        Self {
            tx,
            replay: RwLock::new(VecDeque::with_capacity(replay_capacity.min(1024))),
            replay_capacity: replay_capacity.max(1),
            seq: AtomicU64::new(0),
            active_subscribers: Arc::new(AtomicUsize::new(0)),
            max_subscribers: AtomicUsize::new(max_subscribers.max(1)),
        }
    }

    /// Updates the maximum concurrent subscriber cap dynamically (e.g., for operational tuning or tests).
    pub fn set_max_subscribers(&self, max: usize) {
        self.max_subscribers.store(max.max(1), Ordering::Release);
    }

    /// Current number of active SSE subscribers attached to this database.
    pub fn active_subscriber_count(&self) -> usize {
        self.active_subscribers.load(Ordering::Acquire)
    }

    /// Latest monotonically assigned sequence number (`0` if no user-table events have occurred).
    pub fn latest_seq(&self) -> u64 {
        self.seq.load(Ordering::Acquire)
    }

    /// Publishes a single committed user-table change event.
    ///
    /// - Strictly non-blocking: slow or absent subscribers never stall callers.
    /// - `_ai_*` system tables are unconditionally ignored and never published.
    pub fn publish(&self, pending: PendingChange) -> Option<Arc<ChangeEvent>> {
        if is_system_table(&pending.table) {
            return None;
        }
        let seq = self.seq.fetch_add(1, Ordering::AcqRel) + 1;
        let event = Arc::new(ChangeEvent {
            seq,
            timestamp: Utc::now(),
            table: pending.table,
            op: pending.op,
            primary_key: pending.primary_key,
            old_row: pending.old_row,
            new_row: pending.new_row,
        });

        if let Ok(mut guard) = self.replay.write() {
            while guard.len() >= self.replay_capacity {
                guard.pop_front();
            }
            guard.push_back(Arc::clone(&event));
        }

        let _ = self.tx.send(Arc::clone(&event));
        Some(event)
    }

    /// Publishes an ordered slice/vec of committed changes from a single ACID transaction.
    pub fn publish_all(&self, changes: Vec<PendingChange>) {
        for change in changes {
            let _ = self.publish(change);
        }
    }

    /// Subscribes to the live change stream with optional `Last-Event-ID` replay.
    ///
    /// Acquires a subscriber slot atomically (returning `TesseraError::Forbidden` if the per-DB
    /// cap is reached) and subscribes to the broadcast channel BEFORE snapshotting the replay
    /// ring buffer so zero events can be missed between replay and live delivery.
    pub fn subscribe_with_replay(
        &self,
        last_event_id: Option<u64>,
    ) -> TesseraResult<RealtimeSubscription> {
        let cap = self.max_subscribers.load(Ordering::Acquire);
        loop {
            let cur = self.active_subscribers.load(Ordering::Acquire);
            if cur >= cap {
                return Err(TesseraError::Forbidden(format!(
                    "Realtime subscriber limit reached ({cap} active connections)"
                )));
            }
            if self
                .active_subscribers
                .compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                break;
            }
        }
        let permit = SubscriberPermit {
            counter: Arc::clone(&self.active_subscribers),
        };

        // Subscribe BEFORE reading replay ring buffer so no in-flight commit falls through a gap.
        let receiver = self.tx.subscribe();

        let mut replay_events = Vec::new();
        let mut replay_truncated = false;
        if let Some(since_seq) = last_event_id {
            if let Ok(guard) = self.replay.read() {
                if let Some(oldest) = guard.front() {
                    if since_seq + 1 < oldest.seq {
                        replay_truncated = true;
                    }
                }
                for ev in guard.iter() {
                    if ev.seq > since_seq {
                        replay_events.push(Arc::clone(ev));
                    }
                }
            }
        }

        Ok(RealtimeSubscription {
            replay_events,
            replay_truncated,
            receiver,
            _permit: permit,
        })
    }
}

// ============================================================================
// Typed Column Filter Parser & Evaluator for Realtime Subscriptions
// ============================================================================

/// Supported filter operators on realtime SSE subscriptions.
#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeFilterOp {
    Eq(JsonValue),
    Neq(JsonValue),
    Gt(JsonValue),
    Gte(JsonValue),
    Lt(JsonValue),
    Lte(JsonValue),
    In(Vec<JsonValue>),
}

/// Schema-validated column filter evaluated in memory on each delivered realtime event.
#[derive(Debug, Clone, PartialEq)]
pub struct RealtimeColumnFilter {
    pub column: String,
    pub op: RealtimeFilterOp,
}

impl RealtimeColumnFilter {
    /// Parses a single column filter expression (`col`, `"op.value"`) against `table_schema`,
    /// rejecting unknown columns or type-mismatched numeric/boolean literals before opening the
    /// SSE stream.
    pub fn parse(table_schema: &TableSchema, raw_col: &str, raw_expr: &str) -> TesseraResult<Self> {
        let col_def = table_schema
            .columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(raw_col.trim()))
            .ok_or_else(|| {
                TesseraError::InvalidInput(format!(
                    "Unknown filter column '{}' on table '{}'",
                    raw_col.trim(),
                    table_schema.name
                ))
            })?;

        let expr = raw_expr.trim();
        let (op_str, val_str) = expr.split_once('.').ok_or_else(|| {
            TesseraError::InvalidInput(format!(
                "Invalid realtime filter expression '{expr}' for column '{}': expected '<op>.<value>' (eq, neq, gt, gte, lt, lte, in)",
                col_def.name
            ))
        })?;

        let op = match op_str.to_ascii_lowercase().as_str() {
            "eq" => RealtimeFilterOp::Eq(parse_typed_value(&col_def.data_type, val_str)?),
            "neq" => RealtimeFilterOp::Neq(parse_typed_value(&col_def.data_type, val_str)?),
            "gt" => RealtimeFilterOp::Gt(parse_typed_value(&col_def.data_type, val_str)?),
            "gte" => RealtimeFilterOp::Gte(parse_typed_value(&col_def.data_type, val_str)?),
            "lt" => RealtimeFilterOp::Lt(parse_typed_value(&col_def.data_type, val_str)?),
            "lte" => RealtimeFilterOp::Lte(parse_typed_value(&col_def.data_type, val_str)?),
            "in" => {
                let inner = val_str
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(format!(
                            "Invalid 'in' filter '{expr}': expected in.(v1,v2,...)"
                        ))
                    })?;
                let mut vals = Vec::new();
                if !inner.trim().is_empty() {
                    for part in inner.split(',') {
                        let cleaned = part.trim().trim_matches('"').trim_matches('\'');
                        vals.push(parse_typed_value(&col_def.data_type, cleaned)?);
                    }
                }
                RealtimeFilterOp::In(vals)
            }
            other => {
                return Err(TesseraError::InvalidInput(format!(
                    "Unsupported realtime filter operator '{other}'; supported: eq, neq, gt, gte, lt, lte, in"
                )));
            }
        };

        Ok(Self {
            column: col_def.name.clone(),
            op,
        })
    }

    /// Evaluates this column filter against a committed row.
    pub fn matches(&self, row: &RowMap) -> bool {
        let Some(actual) = row.get(&self.column) else {
            return false;
        };
        if actual.is_null() {
            return false;
        }
        match &self.op {
            RealtimeFilterOp::Eq(expected) => values_eq(actual, expected),
            RealtimeFilterOp::Neq(expected) => !values_eq(actual, expected),
            RealtimeFilterOp::Gt(expected) => {
                compare_values(actual, expected).is_some_and(|o| o.is_gt())
            }
            RealtimeFilterOp::Gte(expected) => {
                compare_values(actual, expected).is_some_and(|o| o.is_ge())
            }
            RealtimeFilterOp::Lt(expected) => {
                compare_values(actual, expected).is_some_and(|o| o.is_lt())
            }
            RealtimeFilterOp::Lte(expected) => {
                compare_values(actual, expected).is_some_and(|o| o.is_le())
            }
            RealtimeFilterOp::In(list) => list.iter().any(|v| values_eq(actual, v)),
        }
    }
}

fn parse_typed_value(dt: &DataType, raw: &str) -> TesseraResult<JsonValue> {
    match dt {
        DataType::Integer => raw.trim().parse::<i64>().map(JsonValue::from).map_err(|_| {
            TesseraError::InvalidInput(format!("Expected integer filter value, got '{raw}'"))
        }),
        DataType::Real => {
            let f = raw.trim().parse::<f64>().map_err(|_| {
                TesseraError::InvalidInput(format!("Expected numeric filter value, got '{raw}'"))
            })?;
            serde_json::Number::from_f64(f)
                .map(JsonValue::Number)
                .ok_or_else(|| TesseraError::InvalidInput(format!("Invalid float '{raw}'")))
        }
        DataType::Boolean => match raw.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "t" => Ok(JsonValue::Bool(true)),
            "false" | "0" | "f" => Ok(JsonValue::Bool(false)),
            _ => Err(TesseraError::InvalidInput(format!(
                "Expected boolean filter value, got '{raw}'"
            ))),
        },
        DataType::Text | DataType::Timestamp | DataType::Json | DataType::Blob => {
            Ok(JsonValue::String(raw.to_string()))
        }
    }
}

fn values_eq(actual: &JsonValue, expected: &JsonValue) -> bool {
    if json_values_equal(actual, expected) {
        return true;
    }
    match (actual, expected) {
        (JsonValue::Number(a), JsonValue::Number(b)) => a
            .as_f64()
            .zip(b.as_f64())
            .is_some_and(|(x, y)| (x - y).abs() < f64::EPSILON),
        (JsonValue::Number(n), JsonValue::String(s))
        | (JsonValue::String(s), JsonValue::Number(n)) => n.to_string() == s.trim(),
        _ => false,
    }
}

fn compare_values(actual: &JsonValue, expected: &JsonValue) -> Option<std::cmp::Ordering> {
    match (actual, expected) {
        (JsonValue::Number(a), JsonValue::Number(b)) => {
            if let (Some(ai), Some(bi)) = (a.as_i64(), b.as_i64()) {
                return Some(ai.cmp(&bi));
            }
            a.as_f64()
                .zip(b.as_f64())
                .and_then(|(x, y)| x.partial_cmp(&y))
        }
        (JsonValue::String(a), JsonValue::String(b)) => Some(a.cmp(b)),
        (JsonValue::Bool(a), JsonValue::Bool(b)) => Some(a.cmp(b)),
        _ => None,
    }
}

// ============================================================================
// Per-Subscriber Plane A RLS Visibility-Transition Filter
// ============================================================================

/// Evaluates whether `event` may be delivered to `claims` under live Plane A RBAC and
/// `PolicyOp::Select` RLS visibility-transition semantics, plus subscriber event-type and
/// column filters.
///
/// Security guarantees:
/// - Never delivers `_ai_*` system tables.
/// - Re-verifies live RBAC `authorize_table_read` on every event (so role revocations take effect
///   immediately on long-lived SSE connections!).
/// - Handles `UPDATE` ownership/scope transitions safely:
///   - `(!old && new)` -> synthetic `INSERT` with `old_record: None` (never leaks old private row).
///   - `(old && !new)` -> synthetic `DELETE` with `record: None` (never leaks new private row).
///   - `(old && new)`  -> `UPDATE` with both rows.
///   - `(!old && !new)` -> dropped (`None`).
pub fn filter_event_for_subscriber(
    engine: &PlaneAEngine,
    claims: &SessionClaims,
    event: &ChangeEvent,
    subscribed_tables_lower: &HashSet<String>,
    allowed_ops: &[MutationOp],
    column_filters: &[RealtimeColumnFilter],
) -> Option<RealtimeDelivery> {
    if is_system_table(&event.table) {
        return None;
    }

    if !subscribed_tables_lower.contains(&event.table.to_ascii_lowercase()) {
        return None;
    }

    // Re-check live RBAC authorization on every event
    if engine
        .rbac
        .authorize_table_read(claims, &event.table)
        .is_err()
    {
        return None;
    }

    // Evaluate live `PolicyOp::Select` RLS policies against old_row and new_row
    let policies = engine.rbac.get_rls_policies(Some(&event.table)).ok()?;

    let can_see = |row: &RowMap| -> bool {
        engine
            .rls
            .evaluate_with_check(
                claims,
                &policies,
                &event.table,
                PolicyOp::Select,
                Some(row),
                None,
            )
            .is_ok()
    };

    let (effective_op, mut record, mut old_record) = match event.op {
        MutationOp::Insert => {
            let new_row = event.new_row.as_ref()?;
            if !can_see(new_row) {
                return None;
            }
            (MutationOp::Insert, Some(new_row.clone()), None)
        }
        MutationOp::Delete => {
            let old_row = event.old_row.as_ref()?;
            if !can_see(old_row) {
                return None;
            }
            (MutationOp::Delete, None, Some(old_row.clone()))
        }
        MutationOp::Update => {
            let can_see_old = event.old_row.as_ref().is_some_and(can_see);
            let can_see_new = event.new_row.as_ref().is_some_and(can_see);
            match (can_see_old, can_see_new) {
                (true, true) => (
                    MutationOp::Update,
                    event.new_row.clone(),
                    event.old_row.clone(),
                ),
                (false, true) => {
                    // Row entered subscriber's RLS visibility scope -> synthetic INSERT
                    (MutationOp::Insert, event.new_row.clone(), None)
                }
                (true, false) => {
                    // Row exited subscriber's RLS visibility scope -> synthetic DELETE
                    // NEVER leak new_row fields!
                    (MutationOp::Delete, None, event.old_row.clone())
                }
                (false, false) => return None,
            }
        }
    };

    // ITEM-07: Apply Plane A Column-Level Security & Masking per subscriber role BEFORE
    // evaluating subscriber column filters or serializing JSON (blocks SSE filter oracles!)
    if !claims.is_admin {
        if let Ok(masks) = engine.rbac.effective_column_masks(&event.table, claims) {
            if !masks.is_empty() {
                if let Some(ref mut r) = record {
                    crate::rbac::apply_column_masks_to_row(r, &masks, true);
                }
                if let Some(ref mut r) = old_record {
                    crate::rbac::apply_column_masks_to_row(r, &masks, true);
                }
            }
        }
    }

    if !allowed_ops.is_empty() && !allowed_ops.contains(&effective_op) {
        return None;
    }

    // Evaluate optional subscriber column filters against the visible row
    if !column_filters.is_empty() {
        let target_row = record.as_ref().or(old_record.as_ref())?;
        if !column_filters.iter().all(|f| f.matches(target_row)) {
            return None;
        }
    }

    let op_label = match effective_op {
        MutationOp::Insert => "INSERT",
        MutationOp::Update => "UPDATE",
        MutationOp::Delete => "DELETE",
    };

    Some(RealtimeDelivery {
        seq: event.seq,
        timestamp: event.timestamp,
        table: event.table.clone(),
        op: op_label.to_string(),
        primary_key: event.primary_key.clone(),
        record,
        old_record,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::{RlsPolicy, Role};
    use serde_json::json;
    use tempfile::tempdir;

    fn make_row(pairs: &[(&str, JsonValue)]) -> RowMap {
        let mut m = RowMap::new();
        for (k, v) in pairs {
            m.insert((*k).to_string(), v.clone());
        }
        m
    }

    #[test]
    fn realtime_hub_assigns_monotonic_seq_silences_system_tables_and_caps_subscribers() {
        let hub = RealtimeHub::with_limits(8, 3, 2);

        // System tables must NEVER enter the bus
        assert!(hub
            .publish(PendingChange::insert(
                "_ai_users",
                "u1",
                make_row(&[("id", json!("u1"))])
            ))
            .is_none());
        assert_eq!(hub.latest_seq(), 0);

        // Publish 4 events into replay capacity 3 -> oldest (#1) evicted
        for i in 1..=4 {
            let ev = hub
                .publish(PendingChange::insert(
                    "invoices",
                    format!("inv-{i}"),
                    make_row(&[
                        ("id", json!(format!("inv-{i}"))),
                        ("amount", json!(i * 100)),
                    ]),
                ))
                .unwrap();
            assert_eq!(ev.seq, i as u64);
        }
        assert_eq!(hub.latest_seq(), 4);

        // Subscribe with Last-Event-ID = 2 -> replays 3, 4 (not truncated)
        let sub1 = hub.subscribe_with_replay(Some(2)).unwrap();
        assert!(!sub1.replay_truncated);
        let seqs: Vec<u64> = sub1.replay_events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![3, 4]);

        // Subscribe with Last-Event-ID = 0 -> #1 was evicted, so replay_truncated == true
        let sub2 = hub.subscribe_with_replay(Some(0)).unwrap();
        assert!(sub2.replay_truncated);
        assert_eq!(hub.active_subscriber_count(), 2);

        // 3rd subscriber rejected by cap (max = 2)
        assert!(hub.subscribe_with_replay(None).is_err());

        // Dropping sub1 frees a slot cleanly
        drop(sub1);
        assert_eq!(hub.active_subscriber_count(), 1);
        let _sub3 = hub.subscribe_with_replay(None).unwrap();
        assert_eq!(hub.active_subscriber_count(), 2);
    }

    #[test]
    fn rls_visibility_transitions_never_leak_cross_tenant_fields_and_filters_match_all_7_ops() {
        let dir = tempdir().unwrap();
        let engine = PlaneAEngine::open(dir.path().join("rt_rls.tsr")).unwrap();
        engine
            .schema
            .apply_ddl(
                "CREATE TABLE invoices (
                    id TEXT PRIMARY KEY,
                    owner_id TEXT NOT NULL,
                    status TEXT NOT NULL,
                    amount INTEGER NOT NULL
                );",
            )
            .unwrap();
        engine
            .rbac
            .create_role(Role {
                id: "rep".into(),
                name: "Rep".into(),
                allowed_tables: vec!["invoices".into()],
                can_write: true,
                can_compile_dblets: false,
                can_use_mcp: false,
            })
            .unwrap();
        engine
            .rbac
            .upsert_policy(RlsPolicy {
                id: "pol-sel".into(),
                table_name: "invoices".into(),
                role_id: "rep".into(),
                operation: PolicyOp::Select,
                using_expr: "owner_id = :auth_uid".into(),
                check_expr: None,
                description: None,
            })
            .unwrap();

        let claims_a = SessionClaims {
            user_id: "user_a".into(),
            email: "a@acme.test".into(),
            role_id: "rep".into(),
            is_admin: false,
            custom: Default::default(),
        };
        let claims_b = SessionClaims {
            user_id: "user_b".into(),
            email: "b@acme.test".into(),
            role_id: "rep".into(),
            is_admin: false,
            custom: Default::default(),
        };

        let tables: HashSet<String> = ["invoices".to_string()].into_iter().collect();
        let all_ops = vec![MutationOp::Insert, MutationOp::Update, MutationOp::Delete];

        // Ownership transfer UPDATE: user_a -> user_b with new private status & amount
        let transfer_event = ChangeEvent {
            seq: 10,
            timestamp: Utc::now(),
            table: "invoices".into(),
            op: MutationOp::Update,
            primary_key: "inv-1".into(),
            old_row: Some(make_row(&[
                ("id", json!("inv-1")),
                ("owner_id", json!("user_a")),
                ("status", json!("draft")),
                ("amount", json!(100)),
            ])),
            new_row: Some(make_row(&[
                ("id", json!("inv-1")),
                ("owner_id", json!("user_b")),
                ("status", json!("secret_b_paid")),
                ("amount", json!(9999)),
            ])),
        };

        // User A (visibility exit) receives synthetic DELETE with record=None (zero User B fields!)
        let del_a = filter_event_for_subscriber(
            &engine,
            &claims_a,
            &transfer_event,
            &tables,
            &all_ops,
            &[],
        )
        .expect("User A must receive visibility-exit DELETE");
        assert_eq!(del_a.op, "DELETE");
        assert!(del_a.record.is_none());
        assert_eq!(
            del_a.old_record.as_ref().unwrap().get("status"),
            Some(&json!("draft"))
        );

        // User B (visibility entry) receives synthetic INSERT with old_record=None (zero User A fields!)
        let ins_b = filter_event_for_subscriber(
            &engine,
            &claims_b,
            &transfer_event,
            &tables,
            &all_ops,
            &[],
        )
        .expect("User B must receive visibility-entry INSERT");
        assert_eq!(ins_b.op, "INSERT");
        assert!(ins_b.old_record.is_none());
        assert_eq!(
            ins_b.record.as_ref().unwrap().get("amount"),
            Some(&json!(9999))
        );

        // Verify all 7 typed column filter operators + invalid column/type rejection
        let schema = engine.schema.get_table("invoices").unwrap();
        let row = make_row(&[
            ("id", json!("inv-2")),
            ("owner_id", json!("user_a")),
            ("status", json!("paid")),
            ("amount", json!(500)),
        ]);
        for (col, expr, expected) in [
            ("status", "eq.paid", true),
            ("status", "eq.draft", false),
            ("status", "neq.draft", true),
            ("amount", "gt.400", true),
            ("amount", "gt.500", false),
            ("amount", "gte.500", true),
            ("amount", "lt.600", true),
            ("amount", "lte.500", true),
            ("status", "in.(paid,overdue)", true),
            ("status", "in.(draft,void)", false),
        ] {
            let f = RealtimeColumnFilter::parse(&schema, col, expr).unwrap();
            assert_eq!(f.matches(&row), expected, "filter {col}={expr}");
        }
        assert!(RealtimeColumnFilter::parse(&schema, "nonexistent", "eq.1").is_err());
        assert!(RealtimeColumnFilter::parse(&schema, "amount", "gt.not_a_number").is_err());
    }
}
