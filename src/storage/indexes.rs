//! Plane A Persistent B-Tree Secondary Indexes backed by `redb`.
//!
//! Every secondary index lives inside its owning `.tsr` file (Rule 9) as a dedicated `redb`
//! table named `_ai_idx__{table}__{index_name}` with metadata persisted in `_ai_meta["indexes"]`.
//! Because the table name starts with `_ai_`, `crate::contracts::is_system_table()` automatically
//! blocks all non-admin SQL, DDL, and direct mutation access.
//!
//! Zero imports from `ai/`, `skills/`, or `mcp/` (Gate 1.1).

use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;

use crate::contracts::{
    is_system_table, DataType, RowMap, StorageProvider, StorageTx, TableSchema, TesseraError,
    TesseraResult,
};
use crate::storage::{RedbProvider, META_TABLE};

/// Key inside `_ai_meta` storing the JSON-serialized `Vec<IndexDef>`.
pub const META_INDEXES_KEY: &str = "indexes";

/// Returns the internal `redb` table name for an index (`_ai_idx__{table}__{index_name}`).
pub fn index_table_name(table: &str, index_name: &str) -> String {
    format!(
        "_ai_idx__{}__{}",
        table.to_ascii_lowercase(),
        index_name.to_ascii_lowercase()
    )
}

/// Persistent secondary B-Tree index definition stored in `_ai_meta["indexes"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexDef {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub unique: bool,
    /// `true` for internal indexes auto-registered for `PRIMARY KEY`, `UNIQUE`, or `FOREIGN KEY`.
    #[serde(default)]
    pub auto: bool,
}

impl IndexDef {
    /// Returns the physical `redb` table name backing this index.
    pub fn storage_table(&self) -> String {
        index_table_name(&self.table, &self.name)
    }
}

/// Runtime telemetry snapshot for a secondary B-Tree index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStats {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub auto: bool,
    pub entry_count: usize,
}

// ============================================================================
// Order-Preserving Key Encoding (UTF-8 Safe for `redb::TableDefinition<&str, &[u8]>`)
// ============================================================================

/// Encodes a single typed JSON column value into a byte-lexicographically order-preserving UTF-8
/// key fragment.
///
/// - `NULL` -> `"\x00"` (sorts before every non-null value; unambiguous from empty string `""`).
/// - Non-null values are prefixed with `"\x01"`:
///   - `INTEGER`: sign-bit flipped `u64` (`(i as u64) ^ (1u64 << 63)`) as 16-char lowercase hex.
///   - `REAL`: IEEE-754 order-preserving `u64` flip (negative -> `!bits`, non-negative -> `bits ^ sign`)
///     with `-0.0` normalized to `+0.0`, as 16-char lowercase hex.
///   - `BOOLEAN`: `"0"` for `false`, `"1"` for `true`.
///   - `TEXT` / `TIMESTAMP` / `JSON` / `BLOB`: null-byte-escaped UTF-8 (`\x00` -> `\x01\x01`,
///     `\x01` -> `\x01\x02`) terminated by `\x00`.
pub fn encode_index_value(val: &JsonValue, data_type: &DataType) -> String {
    if val.is_null() {
        return "\x00".to_string();
    }

    match data_type {
        DataType::Integer => {
            let i = val
                .as_i64()
                .or_else(|| val.as_u64().and_then(|u| i64::try_from(u).ok()))
                .or_else(|| val.as_f64().map(|f| f as i64))
                .or_else(|| val.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                .unwrap_or(0);
            let flipped = (i as u64) ^ (1u64 << 63);
            format!("\x01{flipped:016x}")
        }
        DataType::Real => {
            let f = val
                .as_f64()
                .or_else(|| val.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
                .unwrap_or(0.0);
            let normalized = if f == 0.0 { 0.0f64 } else { f };
            let bits = normalized.to_bits();
            let flipped = if (bits & (1u64 << 63)) != 0 {
                !bits
            } else {
                bits ^ (1u64 << 63)
            };
            format!("\x01{flipped:016x}")
        }
        DataType::Boolean => {
            let b = val
                .as_bool()
                .or_else(|| val.as_i64().map(|i| i != 0))
                .or_else(|| {
                    val.as_str()
                        .map(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1"))
                })
                .unwrap_or(false);
            if b {
                "\x011".to_string()
            } else {
                "\x010".to_string()
            }
        }
        DataType::Text | DataType::Timestamp | DataType::Json | DataType::Blob => {
            let owned;
            let s: &str = match val {
                JsonValue::String(st) => st.as_str(),
                other => {
                    owned = other.to_string();
                    owned.as_str()
                }
            };
            let mut out = String::with_capacity(s.len() + 2);
            out.push('\x01');
            for ch in s.chars() {
                match ch {
                    '\x00' => out.push_str("\x01\x01"),
                    '\x01' => out.push_str("\x01\x02"),
                    other => out.push(other),
                }
            }
            out.push('\x00');
            out
        }
    }
}

/// Encodes one or more `(value, DataType)` pairs into a composite, order-preserving B-Tree key
/// with column fragments separated by `\x00`.
pub fn encode_index_key(values: &[(&JsonValue, &DataType)]) -> String {
    let mut out = String::new();
    for (i, (val, dt)) in values.iter().enumerate() {
        if i > 0 {
            out.push('\x00');
        }
        out.push_str(&encode_index_value(val, dt));
    }
    out
}

/// Decodes a non-null `INTEGER` index key (either unique `"\x01{16hex}"` or suffixed with `"\x00..."`)
/// back to its `i64` value. Returns `None` for `NULL` keys or malformed keys.
fn decode_leading_integer_key(key: &str) -> Option<i64> {
    let rest = key.strip_prefix('\x01')?;
    if rest.len() < 16 {
        return None;
    }
    let flipped = u64::from_str_radix(&rest[..16], 16).ok()?;
    Some((flipped ^ (1u64 << 63)) as i64)
}

/// Resolves the `DataType` for each indexed column in `index` against `table_schema`.
fn resolve_index_column_types<'a>(
    table_schema: &'a TableSchema,
    columns: &[String],
) -> TesseraResult<Vec<(&'a str, &'a DataType)>> {
    let mut resolved = Vec::with_capacity(columns.len());
    for col_name in columns {
        let col_def = table_schema
            .columns
            .iter()
            .find(|c| c.name.eq_ignore_ascii_case(col_name))
            .ok_or_else(|| {
                TesseraError::InvalidInput(format!(
                    "Indexed column '{col_name}' does not exist on table '{}'",
                    table_schema.name
                ))
            })?;
        resolved.push((col_def.name.as_str(), &col_def.data_type));
    }
    Ok(resolved)
}

/// Encodes a row's storage key for `index`, returning `(storage_key, is_unique_non_null)`.
///
/// - When `index.unique` AND none of the indexed column values are `NULL`, the storage key is
///   simply the encoded column values (enforcing O(log N) uniqueness via exact point lookup).
/// - When `!index.unique` OR any indexed column value is `NULL` (PostgreSQL `NULLS DISTINCT`
///   semantics), `\x00{pk}` is suffixed so multiple rows (including multiple `NULL`s) coexist.
pub fn encode_row_index_key(
    table_schema: &TableSchema,
    index: &IndexDef,
    row: &RowMap,
    pk: &str,
) -> TesseraResult<(String, bool)> {
    let col_types = resolve_index_column_types(table_schema, &index.columns)?;
    let null_val = JsonValue::Null;
    let mut pairs: Vec<(&JsonValue, &DataType)> = Vec::with_capacity(col_types.len());
    let mut has_null = false;

    for (col_name, dt) in col_types {
        let v = row.get(col_name).unwrap_or(&null_val);
        if v.is_null() {
            has_null = true;
        }
        pairs.push((v, dt));
    }

    let base = encode_index_key(&pairs);
    if index.unique && !has_null {
        Ok((base, true))
    } else {
        Ok((format!("{base}\x00{pk}"), false))
    }
}

fn validate_index_identifier(name: &str) -> TesseraResult<String> {
    let trimmed = name.trim().to_ascii_lowercase();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return Err(TesseraError::InvalidInput(format!(
            "Invalid index name '{name}': use letters, digits, and underscores"
        )));
    }
    if is_system_table(&trimmed) {
        return Err(TesseraError::Forbidden(format!(
            "Index name '{name}' cannot use reserved '_ai_' prefix"
        )));
    }
    Ok(trimmed)
}

// ============================================================================
// IndexManager
// ============================================================================

/// Persistent per-DB secondary B-Tree index manager backed by `RedbProvider`.
pub struct IndexManager {
    storage: Arc<RedbProvider>,
    cached_indexes: RwLock<Option<Vec<IndexDef>>>,
}

impl IndexManager {
    pub fn new(storage: Arc<RedbProvider>) -> Self {
        Self {
            storage,
            cached_indexes: RwLock::new(None),
        }
    }

    /// Loads all index definitions for this `.tsr` database (cached in memory after first read).
    pub fn list_indexes(&self) -> TesseraResult<Vec<IndexDef>> {
        if let Ok(guard) = self.cached_indexes.read() {
            if let Some(ref cached) = *guard {
                return Ok(cached.clone());
            }
        }
        let loaded = self
            .storage
            .get_json::<Vec<IndexDef>>(META_TABLE, META_INDEXES_KEY)?
            .unwrap_or_default();
        if let Ok(mut guard) = self.cached_indexes.write() {
            *guard = Some(loaded.clone());
        }
        Ok(loaded)
    }

    /// Clears the in-memory index metadata cache (e.g. if metadata was modified externally).
    pub fn invalidate_metadata_cache(&self) {
        if let Ok(mut guard) = self.cached_indexes.write() {
            *guard = None;
        }
    }

    /// Lists all indexes belonging to `table` (case-insensitive).
    pub fn list_indexes_for_table(&self, table: &str) -> TesseraResult<Vec<IndexDef>> {
        Ok(self
            .list_indexes()?
            .into_iter()
            .filter(|idx| idx.table.eq_ignore_ascii_case(table))
            .collect())
    }

    /// Looks up an index on `table` by `index_name` (case-insensitive).
    pub fn get_index(&self, table: &str, index_name: &str) -> TesseraResult<Option<IndexDef>> {
        Ok(self.list_indexes()?.into_iter().find(|idx| {
            idx.table.eq_ignore_ascii_case(table) && idx.name.eq_ignore_ascii_case(index_name)
        }))
    }

    /// Looks up any index across the database by `index_name` (case-insensitive).
    pub fn find_index_by_name(&self, index_name: &str) -> TesseraResult<Option<IndexDef>> {
        Ok(self
            .list_indexes()?
            .into_iter()
            .find(|idx| idx.name.eq_ignore_ascii_case(index_name)))
    }

    /// Finds an index on `table` whose leading columns match `columns` in order.
    pub fn find_covering_index(
        &self,
        table: &str,
        columns: &[&str],
    ) -> TesseraResult<Option<IndexDef>> {
        if columns.is_empty() {
            return Ok(None);
        }
        let indexes = self.list_indexes_for_table(table)?;
        // Prefer an exact column-list match (especially unique), then leading-prefix match.
        let exact = indexes.iter().find(|idx| {
            idx.columns.len() == columns.len()
                && idx
                    .columns
                    .iter()
                    .zip(columns.iter())
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
        });
        if let Some(found) = exact {
            return Ok(Some(found.clone()));
        }
        let prefix = indexes.into_iter().find(|idx| {
            idx.columns.len() >= columns.len()
                && idx
                    .columns
                    .iter()
                    .zip(columns.iter())
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
        });
        Ok(prefix)
    }

    /// Creates a persistent B-Tree index and atomically backfills all existing rows of
    /// `table_schema` inside a single `redb` `WriteTransaction`.
    ///
    /// - Rejects `_ai_*` system tables with `TesseraError::Forbidden`.
    /// - Rejects `CREATE UNIQUE INDEX` with `TesseraError::UniqueViolation` (leaving zero
    ///   partial index entries) if duplicate non-null values exist.
    pub fn create_index(
        &self,
        table_schema: &TableSchema,
        mut def: IndexDef,
        if_not_exists: bool,
    ) -> TesseraResult<IndexDef> {
        if is_system_table(&table_schema.name) || is_system_table(&def.table) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot create index on reserved system table '{}'",
                table_schema.name
            )));
        }

        def.name = validate_index_identifier(&def.name)?;
        def.table = table_schema.name.clone();

        if def.columns.is_empty() {
            return Err(TesseraError::InvalidInput(
                "CREATE INDEX requires at least one column".into(),
            ));
        }

        // Canonicalize column names against TableSchema
        let mut canonical_cols = Vec::with_capacity(def.columns.len());
        for col in &def.columns {
            let found = table_schema
                .columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(col))
                .ok_or_else(|| {
                    TesseraError::InvalidInput(format!(
                        "Column '{col}' does not exist on table '{}'",
                        table_schema.name
                    ))
                })?;
            canonical_cols.push(found.name.clone());
        }
        def.columns = canonical_cols;

        let mut all_indexes = self.list_indexes()?;
        if let Some(existing) = all_indexes
            .iter()
            .find(|i| i.name.eq_ignore_ascii_case(&def.name))
        {
            if if_not_exists {
                return Ok(existing.clone());
            }
            return Err(TesseraError::InvalidInput(format!(
                "Index '{}' already exists on table '{}'",
                existing.name, existing.table
            )));
        }

        let idx_table = def.storage_table();

        // Single ACID WriteTransaction: backfill existing rows + persist `_ai_meta["indexes"]`
        let mut tx = self.storage.begin_tx()?;
        let existing_raw = tx.scan_prefix(&table_schema.name, "")?;

        for (pk, row_bytes) in existing_raw {
            let row: RowMap = serde_json::from_slice(&row_bytes).map_err(|e| {
                TesseraError::Storage(format!(
                    "Failed to deserialize row '{pk}' in '{}' during index backfill: {e}",
                    table_schema.name
                ))
            })?;
            let (idx_key, is_unique_non_null) =
                encode_row_index_key(table_schema, &def, &row, &pk)?;
            if is_unique_non_null && tx.get(&idx_table, &idx_key)?.is_some() {
                let _ = tx.rollback();
                return Err(TesseraError::UniqueViolation {
                    table: table_schema.name.clone(),
                    column: def.columns.join(", "),
                });
            }
            tx.put(&idx_table, &idx_key, pk.as_bytes())?;
        }

        all_indexes.push(def.clone());
        let meta_bytes = serde_json::to_vec(&all_indexes)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize indexes meta: {e}")))?;
        tx.put(META_TABLE, META_INDEXES_KEY, &meta_bytes)?;
        self.storage.commit_tx(tx)?;

        // Ensure the physical B-Tree table exists even when the table was empty at creation time
        self.storage.ensure_table(&idx_table)?;

        if let Ok(mut guard) = self.cached_indexes.write() {
            *guard = Some(all_indexes);
        }

        Ok(def)
    }

    /// Drops an index by name, atomically deleting its `_ai_idx__*` `redb` table and removing
    /// its metadata from `_ai_meta["indexes"]`.
    pub fn drop_index(&self, name: &str, if_exists: bool) -> TesseraResult<bool> {
        let trimmed = name.trim();
        if is_system_table(trimmed) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot drop reserved system index '{trimmed}'"
            )));
        }

        let mut all_indexes = self.list_indexes()?;
        let Some(pos) = all_indexes
            .iter()
            .position(|i| i.name.eq_ignore_ascii_case(trimmed))
        else {
            if if_exists {
                return Ok(false);
            }
            return Err(TesseraError::NotFound(format!(
                "Index '{trimmed}' does not exist"
            )));
        };

        let target = all_indexes[pos].clone();
        if is_system_table(&target.table) {
            return Err(TesseraError::Forbidden(format!(
                "Cannot drop index on reserved system table '{}'",
                target.table
            )));
        }

        all_indexes.remove(pos);
        let meta_bytes = serde_json::to_vec(&all_indexes)
            .map_err(|e| TesseraError::Storage(format!("Failed to serialize indexes meta: {e}")))?;
        self.storage.drop_table_and_put_meta(
            &target.storage_table(),
            META_INDEXES_KEY,
            &meta_bytes,
        )?;

        if let Ok(mut guard) = self.cached_indexes.write() {
            *guard = Some(all_indexes);
        }

        Ok(true)
    }

    // ========================================================================
    // Atomic Crash-Safe Index Maintenance Inside Caller's `StorageTx`
    // ========================================================================

    /// Inserts entries for `row` into all secondary indexes on `table_schema` inside `tx`.
    ///
    /// Must be invoked inside the exact same `redb` `WriteTransaction` as `tx.put(table, pk, ...)`.
    pub fn index_row_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        table_schema: &TableSchema,
        pk: &str,
        row: &RowMap,
    ) -> TesseraResult<()> {
        let indexes = self.list_indexes_for_table(&table_schema.name)?;
        for idx in &indexes {
            let idx_table = idx.storage_table();
            let (idx_key, is_unique_non_null) = encode_row_index_key(table_schema, idx, row, pk)?;
            if is_unique_non_null {
                if let Some(existing_pk) = tx.get(&idx_table, &idx_key)? {
                    if existing_pk.as_slice() != pk.as_bytes() {
                        return Err(TesseraError::UniqueViolation {
                            table: table_schema.name.clone(),
                            column: idx.columns.join(", "),
                        });
                    }
                }
            }
            tx.put(&idx_table, &idx_key, pk.as_bytes())?;
        }
        Ok(())
    }

    /// Removes index entries for `old_row` from all secondary indexes on `table_schema` inside `tx`.
    pub fn deindex_row_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        table_schema: &TableSchema,
        pk: &str,
        old_row: &RowMap,
    ) -> TesseraResult<()> {
        let indexes = self.list_indexes_for_table(&table_schema.name)?;
        for idx in &indexes {
            let idx_table = idx.storage_table();
            let (old_key, _) = encode_row_index_key(table_schema, idx, old_row, pk)?;
            let _ = tx.delete(&idx_table, &old_key)?;
        }
        Ok(())
    }

    /// Atomically updates all secondary indexes on `table_schema` for an `UPDATE` inside `tx`.
    ///
    /// Skips unchanged index keys to avoid unnecessary B-Tree writes.
    pub fn update_row_indexes_in_tx(
        &self,
        tx: &mut dyn StorageTx,
        table_schema: &TableSchema,
        pk: &str,
        old_row: &RowMap,
        new_row: &RowMap,
    ) -> TesseraResult<()> {
        let indexes = self.list_indexes_for_table(&table_schema.name)?;
        for idx in &indexes {
            let idx_table = idx.storage_table();
            let (old_key, _) = encode_row_index_key(table_schema, idx, old_row, pk)?;
            let (new_key, is_unique_non_null) =
                encode_row_index_key(table_schema, idx, new_row, pk)?;
            if old_key == new_key {
                continue;
            }
            let _ = tx.delete(&idx_table, &old_key)?;
            if is_unique_non_null {
                if let Some(existing_pk) = tx.get(&idx_table, &new_key)? {
                    if existing_pk.as_slice() != pk.as_bytes() {
                        return Err(TesseraError::UniqueViolation {
                            table: table_schema.name.clone(),
                            column: idx.columns.join(", "),
                        });
                    }
                }
            }
            tx.put(&idx_table, &new_key, pk.as_bytes())?;
        }
        Ok(())
    }

    // ========================================================================
    // O(log N) Index Probes & Lookups
    // ========================================================================

    /// O(log N) exact lookup for a `UNIQUE` index on all of its columns.
    ///
    /// Returns `Ok(None)` immediately if any value is `NULL` (PostgreSQL `NULLS DISTINCT`).
    pub fn lookup_unique_pk(
        &self,
        table_schema: &TableSchema,
        index: &IndexDef,
        values: &[&JsonValue],
    ) -> TesseraResult<Option<String>> {
        if !index.unique || values.len() != index.columns.len() {
            return Err(TesseraError::InvalidInput(format!(
                "lookup_unique_pk requires a UNIQUE index '{}' with {} value(s)",
                index.name,
                index.columns.len()
            )));
        }
        if values.iter().any(|v| v.is_null()) {
            return Ok(None);
        }
        let col_types = resolve_index_column_types(table_schema, &index.columns)?;
        let pairs: Vec<(&JsonValue, &DataType)> = values
            .iter()
            .zip(col_types.iter())
            .map(|(v, (_, dt))| (*v, *dt))
            .collect();
        let encoded = encode_index_key(&pairs);
        let Some(bytes) = self.storage.get(&index.storage_table(), &encoded)? else {
            return Ok(None);
        };
        let pk = String::from_utf8(bytes).map_err(|e| {
            TesseraError::Storage(format!("Corrupt UTF-8 PK in index '{}': {e}", index.name))
        })?;
        Ok(Some(pk))
    }

    /// O(log N + K) lookup returning all matching primary keys for exact or leading-prefix values.
    pub fn lookup_pks(
        &self,
        table_schema: &TableSchema,
        index: &IndexDef,
        values: &[&JsonValue],
    ) -> TesseraResult<Vec<String>> {
        if values.is_empty() || values.len() > index.columns.len() {
            return Err(TesseraError::InvalidInput(format!(
                "Index '{}' expects 1..={} lookup value(s), got {}",
                index.name,
                index.columns.len(),
                values.len()
            )));
        }

        let leading_cols = &index.columns[..values.len()];
        let col_types = resolve_index_column_types(table_schema, leading_cols)?;
        let pairs: Vec<(&JsonValue, &DataType)> = values
            .iter()
            .zip(col_types.iter())
            .map(|(v, (_, dt))| (*v, *dt))
            .collect();
        let encoded = encode_index_key(&pairs);
        let has_null = values.iter().any(|v| v.is_null());

        if index.unique && values.len() == index.columns.len() && !has_null {
            return match self.storage.get(&index.storage_table(), &encoded)? {
                Some(bytes) => {
                    let pk = String::from_utf8(bytes).map_err(|e| {
                        TesseraError::Storage(format!(
                            "Corrupt UTF-8 PK in index '{}': {e}",
                            index.name
                        ))
                    })?;
                    Ok(vec![pk])
                }
                None => Ok(Vec::new()),
            };
        }

        let prefix = format!("{encoded}\x00");
        let entries = self.storage.scan_prefix(&index.storage_table(), &prefix)?;
        let mut pks = Vec::with_capacity(entries.len());
        for (_, bytes) in entries {
            let pk = String::from_utf8(bytes).map_err(|e| {
                TesseraError::Storage(format!("Corrupt UTF-8 PK in index '{}': {e}", index.name))
            })?;
            pks.push(pk);
        }
        Ok(pks)
    }

    /// O(log N) existence check for any row matching `values` in `index`.
    pub fn exists_value(
        &self,
        table_schema: &TableSchema,
        index: &IndexDef,
        values: &[&JsonValue],
    ) -> TesseraResult<bool> {
        if values.is_empty() || values.len() > index.columns.len() {
            return Ok(false);
        }
        let leading_cols = &index.columns[..values.len()];
        let col_types = resolve_index_column_types(table_schema, leading_cols)?;
        let pairs: Vec<(&JsonValue, &DataType)> = values
            .iter()
            .zip(col_types.iter())
            .map(|(v, (_, dt))| (*v, *dt))
            .collect();
        let encoded = encode_index_key(&pairs);
        let has_null = values.iter().any(|v| v.is_null());

        if index.unique && values.len() == index.columns.len() && !has_null {
            return Ok(self
                .storage
                .get(&index.storage_table(), &encoded)?
                .is_some());
        }

        let prefix = format!("{encoded}\x00");
        self.storage.has_prefix(&index.storage_table(), &prefix)
    }

    /// O(log N) maximum integer lookup via `redb` B-Tree `last()`.
    pub fn max_integer_value(&self, index: &IndexDef) -> TesseraResult<Option<i64>> {
        let Some((last_key, _)) = self.storage.last_entry(&index.storage_table())? else {
            return Ok(None);
        };
        Ok(decode_leading_integer_key(&last_key))
    }

    /// Transaction-scoped O(log N) exact lookup for a `UNIQUE` index inside an active `StorageTx`
    /// (sees all uncommitted writes performed earlier in the same ACID transaction).
    pub fn lookup_unique_pk_in_tx(
        &self,
        tx: &dyn StorageTx,
        table_schema: &TableSchema,
        index: &IndexDef,
        values: &[&JsonValue],
    ) -> TesseraResult<Option<String>> {
        if !index.unique || values.len() != index.columns.len() {
            return Err(TesseraError::InvalidInput(format!(
                "lookup_unique_pk_in_tx requires a UNIQUE index '{}' with {} value(s)",
                index.name,
                index.columns.len()
            )));
        }
        if values.iter().any(|v| v.is_null()) {
            return Ok(None);
        }
        let col_types = resolve_index_column_types(table_schema, &index.columns)?;
        let pairs: Vec<(&JsonValue, &DataType)> = values
            .iter()
            .zip(col_types.iter())
            .map(|(v, (_, dt))| (*v, *dt))
            .collect();
        let encoded = encode_index_key(&pairs);
        let Some(bytes) = tx.get(&index.storage_table(), &encoded)? else {
            return Ok(None);
        };
        let pk = String::from_utf8(bytes).map_err(|e| {
            TesseraError::Storage(format!("Corrupt UTF-8 PK in index '{}': {e}", index.name))
        })?;
        Ok(Some(pk))
    }

    /// Transaction-scoped existence check for any row matching `values` in `index` inside `tx`.
    pub fn exists_value_in_tx(
        &self,
        tx: &dyn StorageTx,
        table_schema: &TableSchema,
        index: &IndexDef,
        values: &[&JsonValue],
    ) -> TesseraResult<bool> {
        if values.is_empty() || values.len() > index.columns.len() {
            return Ok(false);
        }
        let leading_cols = &index.columns[..values.len()];
        let col_types = resolve_index_column_types(table_schema, leading_cols)?;
        let pairs: Vec<(&JsonValue, &DataType)> = values
            .iter()
            .zip(col_types.iter())
            .map(|(v, (_, dt))| (*v, *dt))
            .collect();
        let encoded = encode_index_key(&pairs);
        let has_null = values.iter().any(|v| v.is_null());

        if index.unique && values.len() == index.columns.len() && !has_null {
            return Ok(tx.get(&index.storage_table(), &encoded)?.is_some());
        }

        let prefix = format!("{encoded}\x00");
        Ok(!tx.scan_prefix(&index.storage_table(), &prefix)?.is_empty())
    }

    /// Transaction-scoped maximum integer lookup inside an active `StorageTx`.
    pub fn max_integer_value_in_tx(
        &self,
        tx: &dyn StorageTx,
        index: &IndexDef,
    ) -> TesseraResult<Option<i64>> {
        let entries = tx.scan_prefix(&index.storage_table(), "\x01")?;
        let Some((last_key, _)) = entries.last() else {
            return Ok(None);
        };
        Ok(decode_leading_integer_key(last_key))
    }

    /// Returns runtime statistics (including O(1) B-Tree entry counts) for indexes.
    pub fn index_stats(&self, table: Option<&str>) -> TesseraResult<Vec<IndexStats>> {
        let indexes = match table {
            Some(t) => self.list_indexes_for_table(t)?,
            None => self.list_indexes()?,
        };
        let mut stats = Vec::with_capacity(indexes.len());
        for idx in indexes {
            let entry_count = self.storage.count_entries(&idx.storage_table())?;
            stats.push(IndexStats {
                name: idx.name,
                table: idx.table,
                columns: idx.columns,
                unique: idx.unique,
                auto: idx.auto,
                entry_count,
            });
        }
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::ColumnDef;
    use serde_json::json;
    use tempfile::tempdir;

    fn sample_table_schema() -> TableSchema {
        TableSchema {
            name: "items".into(),
            columns: vec![
                ColumnDef {
                    name: "id".into(),
                    data_type: DataType::Text,
                    nullable: false,
                    primary_key: true,
                    unique: true,
                    default_expr: None,
                },
                ColumnDef {
                    name: "sku".into(),
                    data_type: DataType::Text,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "rank".into(),
                    data_type: DataType::Integer,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "price".into(),
                    data_type: DataType::Real,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
                ColumnDef {
                    name: "active".into(),
                    data_type: DataType::Boolean,
                    nullable: true,
                    primary_key: false,
                    unique: false,
                    default_expr: None,
                },
            ],
            foreign_keys: vec![],
            check_constraints: vec![],
            ddl: String::new(),
        }
    }

    #[test]
    fn order_preserving_encoding_integers_reals_booleans_text_and_composite() {
        // INTEGER: i64::MIN < -1000 < -1 < 0 < 1 < 1000 < i64::MAX
        let ints = [i64::MIN, -1000, -1, 0, 1, 1000, i64::MAX];
        let enc_ints: Vec<String> = ints
            .iter()
            .map(|i| encode_index_value(&json!(*i), &DataType::Integer))
            .collect();
        for w in enc_ints.windows(2) {
            assert!(
                w[0] < w[1],
                "INTEGER order broken: {:?} >= {:?}",
                w[0],
                w[1]
            );
        }
        assert!(
            encode_index_value(&JsonValue::Null, &DataType::Integer) < enc_ints[0],
            "NULL must sort before non-null INTEGER"
        );
        // Verify roundtrip decode
        for (i, k) in ints.iter().zip(enc_ints.iter()) {
            assert_eq!(decode_leading_integer_key(k), Some(*i));
        }

        // REAL: -1e9 < -2.5 < -0.0 == +0.0 < 0.001 < 2.5 < 1e9
        let reals = [-1e9_f64, -2.5, -0.001, 0.0, 0.001, 2.5, 1e9];
        let enc_reals: Vec<String> = reals
            .iter()
            .map(|f| encode_index_value(&json!(*f), &DataType::Real))
            .collect();
        for w in enc_reals.windows(2) {
            assert!(w[0] < w[1], "REAL order broken: {:?} >= {:?}", w[0], w[1]);
        }
        assert_eq!(
            encode_index_value(&json!(-0.0_f64), &DataType::Real),
            encode_index_value(&json!(0.0_f64), &DataType::Real),
            "-0.0 and +0.0 must encode identically"
        );

        // BOOLEAN: NULL < false < true
        let k_null = encode_index_value(&JsonValue::Null, &DataType::Boolean);
        let k_false = encode_index_value(&json!(false), &DataType::Boolean);
        let k_true = encode_index_value(&json!(true), &DataType::Boolean);
        assert!(k_null < k_false && k_false < k_true);

        // TEXT including special control chars (\x00, \x01, \x02) and empty string vs NULL
        let texts = [
            "", "\x00", "\x00a", "\x01", "\x01\x00", "\x02", "a", "a\x00b", "ab", "b",
        ];
        let enc_texts: Vec<String> = texts
            .iter()
            .map(|s| encode_index_value(&json!(*s), &DataType::Text))
            .collect();
        assert!(
            encode_index_value(&JsonValue::Null, &DataType::Text) < enc_texts[0],
            "NULL must not collide with empty string"
        );
        for w in enc_texts.windows(2) {
            assert!(w[0] < w[1], "TEXT order broken: {:?} >= {:?}", w[0], w[1]);
        }

        // Composite 2-column (INTEGER, TEXT)
        let c1 = encode_index_key(&[
            (&json!(-5), &DataType::Integer),
            (&json!("z"), &DataType::Text),
        ]);
        let c2 = encode_index_key(&[
            (&json!(1), &DataType::Integer),
            (&json!("a"), &DataType::Text),
        ]);
        let c3 = encode_index_key(&[
            (&json!(1), &DataType::Integer),
            (&json!("ab"), &DataType::Text),
        ]);
        let c4 = encode_index_key(&[
            (&json!(2), &DataType::Integer),
            (&json!(""), &DataType::Text),
        ]);
        assert!(c1 < c2 && c2 < c3 && c3 < c4);
    }

    #[test]
    fn unique_index_allows_multiple_nulls_and_rejects_duplicate_non_nulls() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("idx_nulls.tsr")).unwrap());
        let mgr = IndexManager::new(Arc::clone(&storage));
        let tbl = sample_table_schema();
        storage.ensure_table(&tbl.name).unwrap();

        let idx = mgr
            .create_index(
                &tbl,
                IndexDef {
                    name: "idx_items_sku".into(),
                    table: "items".into(),
                    columns: vec!["sku".into()],
                    unique: true,
                    auto: false,
                },
                false,
            )
            .unwrap();

        // Insert two rows with NULL sku — MUST succeed (PostgreSQL NULLS DISTINCT)
        let mut r1 = RowMap::new();
        r1.insert("id".into(), json!("i1"));
        r1.insert("sku".into(), JsonValue::Null);
        let mut r2 = RowMap::new();
        r2.insert("id".into(), json!("i2"));
        r2.insert("sku".into(), JsonValue::Null);
        let mut r3 = RowMap::new();
        r3.insert("id".into(), json!("i3"));
        r3.insert("sku".into(), json!("SKU-100"));

        let mut tx = storage.begin_tx().unwrap();
        for (pk, row) in [("i1", &r1), ("i2", &r2), ("i3", &r3)] {
            tx.put("items", pk, &serde_json::to_vec(row).unwrap())
                .unwrap();
            mgr.index_row_in_tx(tx.as_mut(), &tbl, pk, row).unwrap();
        }
        storage.commit_tx(tx).unwrap();

        // Lookup non-null value
        assert_eq!(
            mgr.lookup_unique_pk(&tbl, &idx, &[&json!("SKU-100")])
                .unwrap(),
            Some("i3".to_string())
        );
        // Lookup NULL returns None for unique conflict check, but lookup_pks finds both rows
        assert_eq!(
            mgr.lookup_unique_pk(&tbl, &idx, &[&JsonValue::Null])
                .unwrap(),
            None
        );
        let null_pks = mgr.lookup_pks(&tbl, &idx, &[&JsonValue::Null]).unwrap();
        assert_eq!(null_pks.len(), 2);

        // Inserting duplicate non-null SKU fails inside tx and leaves zero orphaned entries
        let mut r4 = RowMap::new();
        r4.insert("id".into(), json!("i4"));
        r4.insert("sku".into(), json!("SKU-100"));
        let mut tx_bad = storage.begin_tx().unwrap();
        let err = mgr
            .index_row_in_tx(tx_bad.as_mut(), &tbl, "i4", &r4)
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_UNIQUE_VIOLATION");
        tx_bad.rollback().unwrap();

        // Index still points exclusively to i3 with 3 total entries
        assert_eq!(
            mgr.lookup_unique_pk(&tbl, &idx, &[&json!("SKU-100")])
                .unwrap(),
            Some("i3".to_string())
        );
        let stats = mgr.index_stats(Some("items")).unwrap();
        assert_eq!(stats.len(), 1);
        assert_eq!(stats[0].entry_count, 3);
    }

    #[test]
    fn create_unique_index_backfill_rejects_existing_duplicates_atomically() {
        let dir = tempdir().unwrap();
        let storage = Arc::new(RedbProvider::open(dir.path().join("idx_backfill.tsr")).unwrap());
        let mgr = IndexManager::new(Arc::clone(&storage));
        let tbl = sample_table_schema();
        storage.ensure_table(&tbl.name).unwrap();

        let mut r1 = RowMap::new();
        r1.insert("id".into(), json!("a"));
        r1.insert("sku".into(), json!("DUP"));
        let mut r2 = RowMap::new();
        r2.insert("id".into(), json!("b"));
        r2.insert("sku".into(), json!("DUP"));
        storage.put_json("items", "a", &r1).unwrap();
        storage.put_json("items", "b", &r2).unwrap();

        let err = mgr
            .create_index(
                &tbl,
                IndexDef {
                    name: "idx_dup_sku".into(),
                    table: "items".into(),
                    columns: vec!["sku".into()],
                    unique: true,
                    auto: false,
                },
                false,
            )
            .unwrap_err();
        assert_eq!(err.error_code(), "ERR_UNIQUE_VIOLATION");
        // Metadata must remain empty (rolled back cleanly)
        assert!(mgr.list_indexes().unwrap().is_empty());
    }
}
