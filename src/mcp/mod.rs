//! Plane B Opt-In Model Context Protocol (MCP) JSON-RPC 2.0 Bridge Boundary.
//! Owned by Agent 2 (Plane B AI & Ecosystem).
//!
//! Exposes `tessera_introspect_schema`, `tessera_query_readonly`, `tessera_mutate`, and
//! `tessera_compile_dblet` under strict RBAC (`claims.is_admin || role.can_use_mcp`),
//! Plane A Row-Level Security, and `_ai_audit` logging (`AuditActionType::McpCall`).

use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::ai::DbletCompiler;
use crate::contracts::{
    generate_trace_id, AuditActionType, AuditEvent, McpBridge, MutationRequest, MutationResult,
    RbacGuard, ReadOnlyQueryExecutor, Role, RowMap, SessionClaims, StorageProvider, TesseraError,
    TesseraResult,
};

/// Callback supplied by Plane A / Server wiring to execute RBAC + `WITH CHECK` guarded mutations.
pub type MutateCallback =
    Arc<dyn Fn(&SessionClaims, MutationRequest) -> TesseraResult<MutationResult> + Send + Sync>;

/// Opt-in Model Context Protocol JSON-RPC 2.0 bridge governed by RBAC + RLS.
pub struct McpServer {
    storage: Arc<dyn StorageProvider>,
    rbac: Arc<dyn RbacGuard>,
    query_exec: Arc<dyn ReadOnlyQueryExecutor>,
    compiler: Option<Arc<DbletCompiler>>,
    mutate_cb: MutateCallback,
}

impl McpServer {
    /// Creates a new `McpServer` interacting with Plane A strictly through `crate::contracts` traits.
    pub fn new(
        storage: Arc<dyn StorageProvider>,
        rbac: Arc<dyn RbacGuard>,
        query_exec: Arc<dyn ReadOnlyQueryExecutor>,
        compiler: Option<Arc<DbletCompiler>>,
        mutate_cb: MutateCallback,
    ) -> Self {
        Self {
            storage,
            rbac,
            query_exec,
            compiler,
            mutate_cb,
        }
    }

    /// Resolves the caller's `Role` from `_ai_roles` and enforces `claims.is_admin || role.can_use_mcp`.
    fn authorize_mcp_access(&self, claims: &SessionClaims) -> TesseraResult<Option<Role>> {
        if claims.is_admin {
            return Ok(None);
        }

        let role = self.load_role(&claims.role_id)?.ok_or_else(|| {
            TesseraError::Forbidden(format!(
                "Role '{}' does not exist or is not authorized to use MCP",
                claims.role_id
            ))
        })?;

        if !role.can_use_mcp {
            return Err(TesseraError::Forbidden(format!(
                "Role '{}' does not have MCP access enabled (can_use_mcp=false)",
                role.id
            )));
        }

        Ok(Some(role))
    }

    fn load_role(&self, role_id: &str) -> TesseraResult<Option<Role>> {
        if let Some(bytes) = self.storage.get("_ai_roles", role_id)? {
            let role: Role = serde_json::from_slice(&bytes).map_err(|err| {
                TesseraError::Storage(format!("Failed to deserialize Role '{role_id}': {err}"))
            })?;
            return Ok(Some(role));
        }

        // Fallback scan in case `_ai_roles` keys differ from `role.id`.
        for (_key, bytes) in self.storage.scan_prefix("_ai_roles", "")? {
            if let Ok(role) = serde_json::from_slice::<Role>(&bytes) {
                if role.id == role_id {
                    return Ok(Some(role));
                }
            }
        }
        Ok(None)
    }

    fn record_mcp_audit(&self, claims: &SessionClaims, tool_name: &str, outcome: &str) {
        let trace_id = generate_trace_id();
        let event = AuditEvent::new(
            trace_id,
            Some(claims.user_id.clone()),
            AuditActionType::McpCall,
            json!({
                "tool": tool_name,
                "role_id": claims.role_id,
                "is_admin": claims.is_admin,
                "outcome": outcome,
            }),
        );
        if let Ok(bytes) = serde_json::to_vec(&event) {
            if let Err(err) = self.storage.put("_ai_audit", &event.id, &bytes) {
                tracing::error!(error = %err, "Failed to persist MCP audit event");
            }
        }
    }

    fn tools_list_result() -> Value {
        json!({
            "tools": [
                {
                    "name": "tessera_introspect_schema",
                    "description": "Returns the RBAC-filtered SQL DDL schema visible to the authenticated role.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {},
                        "additionalProperties": false
                    }
                },
                {
                    "name": "tessera_query_readonly",
                    "description": "Executes a read-only SQL SELECT query strictly enforced by Plane A RBAC and Row-Level Security.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "sql": { "type": "string", "description": "Read-only SQL SELECT query" }
                        },
                        "required": ["sql"]
                    }
                },
                {
                    "name": "tessera_mutate",
                    "description": "Performs a schema-validated, RBAC and RLS WITH CHECK enforced INSERT, UPDATE, or DELETE mutation.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "table": { "type": "string" },
                            "op": { "type": "string", "enum": ["INSERT", "UPDATE", "DELETE"] },
                            "row": { "type": "object" },
                            "primary_key": {}
                        },
                        "required": ["table", "op"]
                    }
                },
                {
                    "name": "tessera_compile_dblet",
                    "description": "Compiles a role-scoped, Theme Contract v1 validated UI DBlet from RBAC-filtered DDL and a prompt.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "prompt": { "type": "string", "description": "Natural-language description of the UI DBlet" }
                        },
                        "required": ["prompt"]
                    }
                }
            ]
        })
    }

    async fn handle_tool_call(
        &self,
        claims: &SessionClaims,
        role: Option<&Role>,
        id: Value,
        params: &Value,
    ) -> TesseraResult<Value> {
        let Some(tool_name) = params.get("name").and_then(Value::as_str) else {
            return Ok(jsonrpc_error(
                id,
                -32602,
                "Missing required 'name' parameter",
            ));
        };
        let args = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        if !matches!(
            tool_name,
            "tessera_introspect_schema"
                | "tessera_query_readonly"
                | "tessera_mutate"
                | "tessera_compile_dblet"
        ) {
            self.record_mcp_audit(claims, tool_name, "unknown_tool");
            return Ok(jsonrpc_error(
                id,
                -32602,
                &format!("Unknown MCP tool '{tool_name}'"),
            ));
        }

        let result = self
            .dispatch_tool_call(claims, role, tool_name, &args)
            .await;

        match result {
            Ok(tool_result) => {
                self.record_mcp_audit(claims, tool_name, "ok");
                Ok(jsonrpc_ok(id, tool_result))
            }
            Err(err) => {
                self.record_mcp_audit(claims, tool_name, err.error_code());
                Err(err)
            }
        }
    }

    async fn dispatch_tool_call(
        &self,
        claims: &SessionClaims,
        role: Option<&Role>,
        tool_name: &str,
        args: &Value,
    ) -> TesseraResult<Value> {
        match tool_name {
            "tessera_introspect_schema" => {
                let schema = self.storage.introspect_schema()?;
                let filtered_ddl = self.rbac.slice_schema_for_role(&schema, claims)?;
                Ok(json!({
                    "content": [{ "type": "text", "text": filtered_ddl }],
                    "structuredContent": {
                        "schema_version": schema.schema_version,
                        "ddl": filtered_ddl
                    }
                }))
            }
            "tessera_query_readonly" => {
                let sql = args
                    .get("sql")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(
                            "tessera_query_readonly requires non-empty string 'sql'".into(),
                        )
                    })?;
                let query_res = self.query_exec.execute_readonly(sql, claims).await?;
                let text = serde_json::to_string(&query_res).unwrap_or_default();
                Ok(json!({
                    "content": [{ "type": "text", "text": text }],
                    "structuredContent": query_res
                }))
            }
            "tessera_mutate" => {
                let req = parse_mutation_request(args)?;
                // Defense-in-depth RBAC table/write check prior to Plane A WITH CHECK mutation callback.
                self.rbac.authorize_mutation(claims, &req.table, req.op)?;
                let mut_res = (self.mutate_cb)(claims, req)?;
                let text = serde_json::to_string(&mut_res).unwrap_or_default();
                Ok(json!({
                    "content": [{ "type": "text", "text": text }],
                    "structuredContent": mut_res
                }))
            }
            "tessera_compile_dblet" => {
                if !claims.is_admin && !role.map(|r| r.can_compile_dblets).unwrap_or(false) {
                    return Err(TesseraError::Forbidden(format!(
                        "Role '{}' is not permitted to compile UI DBlets",
                        claims.role_id
                    )));
                }
                let Some(compiler) = &self.compiler else {
                    return Err(TesseraError::InferenceError(
                        "No DBletCompiler / inference provider is bound to this server".into(),
                    ));
                };
                let prompt = args
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        TesseraError::InvalidInput(
                            "tessera_compile_dblet requires non-empty string 'prompt'".into(),
                        )
                    })?;
                let schema = self.storage.introspect_schema()?;
                let dblet = compiler.compile(&schema, claims, prompt).await?;
                let text = serde_json::to_string(&dblet).unwrap_or_default();
                Ok(json!({
                    "content": [{ "type": "text", "text": text }],
                    "structuredContent": dblet
                }))
            }
            unknown => Err(TesseraError::NotFound(format!(
                "Unknown MCP tool '{unknown}'"
            ))),
        }
    }
}

#[async_trait]
impl McpBridge for McpServer {
    async fn handle_rpc(&self, claims: &SessionClaims, payload: Value) -> TesseraResult<Value> {
        // Enforce RBAC (`claims.is_admin || role.can_use_mcp`) before executing any MCP operation.
        let role = self.authorize_mcp_access(claims)?;

        let id = payload.get("id").cloned().unwrap_or(Value::Null);

        if let Some(ver) = payload.get("jsonrpc").and_then(Value::as_str) {
            if ver != "2.0" {
                return Ok(jsonrpc_error(id, -32600, "Unsupported JSON-RPC version"));
            }
        }

        let Some(method) = payload.get("method").and_then(Value::as_str) else {
            return Ok(jsonrpc_error(id, -32600, "Missing JSON-RPC 'method'"));
        };

        let params = payload.get("params").cloned().unwrap_or_else(|| json!({}));

        match method {
            "initialize" => Ok(jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "tessera-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )),
            "tools/list" => Ok(jsonrpc_ok(id, Self::tools_list_result())),
            "tools/call" => {
                self.handle_tool_call(claims, role.as_ref(), id, &params)
                    .await
            }
            other => Ok(jsonrpc_error(
                id,
                -32601,
                &format!("Method not found: '{other}'"),
            )),
        }
    }
}

fn parse_mutation_request(args: &Value) -> TesseraResult<MutationRequest> {
    let mut normalized = args.clone();
    if let Some(obj) = normalized.as_object_mut() {
        if !obj.contains_key("row") {
            obj.insert("row".into(), Value::Object(serde_json::Map::new()));
        }
        // Accept lowercase op names gracefully by normalizing to UPPERCASE.
        if let Some(op_str) = obj.get("op").and_then(Value::as_str) {
            obj.insert("op".into(), Value::String(op_str.to_ascii_uppercase()));
        }
    }
    let req: MutationRequest = serde_json::from_value(normalized).map_err(|err| {
        TesseraError::InvalidInput(format!("Invalid tessera_mutate arguments: {err}"))
    })?;
    let _check_row: &RowMap = &req.row;
    Ok(req)
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};
    use std::path::Path;
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::ai::mock::MockInferenceProvider;
    use crate::contracts::{
        DatabaseSchema, MutationOp, QueryResult, RlsPolicy, StorageTx, TableSchema,
    };

    #[derive(Default)]
    struct MemStorage {
        data: Mutex<BTreeMap<(String, String), Vec<u8>>>,
        schema: Mutex<DatabaseSchema>,
    }

    impl StorageProvider for MemStorage {
        fn get(&self, table: &str, key: &str) -> TesseraResult<Option<Vec<u8>>> {
            Ok(self
                .data
                .lock()
                .unwrap()
                .get(&(table.into(), key.into()))
                .cloned())
        }

        fn put(&self, table: &str, key: &str, value: &[u8]) -> TesseraResult<()> {
            self.data
                .lock()
                .unwrap()
                .insert((table.into(), key.into()), value.to_vec());
            Ok(())
        }

        fn delete(&self, table: &str, key: &str) -> TesseraResult<bool> {
            Ok(self
                .data
                .lock()
                .unwrap()
                .remove(&(table.into(), key.into()))
                .is_some())
        }

        fn scan_prefix(&self, table: &str, prefix: &str) -> TesseraResult<Vec<(String, Vec<u8>)>> {
            let guard = self.data.lock().unwrap();
            Ok(guard
                .iter()
                .filter(|((t, k), _)| t == table && k.starts_with(prefix))
                .map(|((_, k), v)| (k.clone(), v.clone()))
                .collect())
        }

        fn begin_tx(&self) -> TesseraResult<Box<dyn StorageTx>> {
            Err(TesseraError::Internal("unused".into()))
        }

        fn commit_tx(&self, _tx: Box<dyn StorageTx>) -> TesseraResult<()> {
            Ok(())
        }

        fn introspect_schema(&self) -> TesseraResult<DatabaseSchema> {
            Ok(self.schema.lock().unwrap().clone())
        }

        fn snapshot(&self, _dest_path: &Path) -> TesseraResult<()> {
            Ok(())
        }
    }

    struct StubRbac;

    impl RbacGuard for StubRbac {
        fn authenticate(&self, _email: &str, _password: &str) -> TesseraResult<SessionClaims> {
            Err(TesseraError::Unauthorized("stub".into()))
        }

        fn slice_schema_for_role(
            &self,
            schema: &DatabaseSchema,
            claims: &SessionClaims,
        ) -> TesseraResult<String> {
            let allowed: Vec<String> = schema
                .tables
                .iter()
                .filter(|t| claims.is_admin || t.name == "invoices")
                .map(|t| t.ddl.clone())
                .collect();
            Ok(allowed.join("\n"))
        }

        fn authorize_mutation(
            &self,
            claims: &SessionClaims,
            table: &str,
            _op: MutationOp,
        ) -> TesseraResult<()> {
            if claims.is_admin || table == "invoices" {
                Ok(())
            } else {
                Err(TesseraError::Forbidden(format!(
                    "Role '{}' cannot mutate '{table}'",
                    claims.role_id
                )))
            }
        }

        fn get_rls_policies(&self, _table: Option<&str>) -> TesseraResult<Vec<RlsPolicy>> {
            Ok(vec![])
        }
    }

    struct StubQueryExec;

    #[async_trait]
    impl ReadOnlyQueryExecutor for StubQueryExec {
        async fn explain_readonly(
            &self,
            _sql: &str,
            _claims: &SessionClaims,
        ) -> TesseraResult<String> {
            Ok("Projection: id".into())
        }

        async fn execute_readonly(
            &self,
            _sql: &str,
            claims: &SessionClaims,
        ) -> TesseraResult<QueryResult> {
            let mut row = RowMap::new();
            row.insert("owner".into(), json!(claims.user_id));
            Ok(QueryResult {
                columns: vec!["owner".into()],
                rows: vec![row],
                total_rows: 1,
            })
        }
    }

    fn make_server() -> (Arc<MemStorage>, McpServer) {
        let storage = Arc::new(MemStorage::default());
        *storage.schema.lock().unwrap() = DatabaseSchema {
            schema_version: 1,
            locked: true,
            tables: vec![
                TableSchema {
                    name: "invoices".into(),
                    columns: vec![],
                    foreign_keys: vec![],
                    check_constraints: vec![],
                    ddl: "CREATE TABLE invoices (id TEXT PRIMARY KEY, amount REAL, status TEXT);"
                        .into(),
                },
                TableSchema {
                    name: "payroll".into(),
                    columns: vec![],
                    foreign_keys: vec![],
                    check_constraints: vec![],
                    ddl: "CREATE TABLE payroll (id TEXT PRIMARY KEY, salary REAL);".into(),
                },
            ],
        };

        let allowed_role = Role {
            id: "agent_finance".into(),
            name: "Finance Agent".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: true,
            can_compile_dblets: true,
            can_use_mcp: true,
        };
        let blocked_role = Role {
            id: "viewer".into(),
            name: "Viewer".into(),
            allowed_tables: vec!["invoices".into()],
            can_write: false,
            can_compile_dblets: false,
            can_use_mcp: false,
        };
        storage
            .put(
                "_ai_roles",
                &allowed_role.id,
                &serde_json::to_vec(&allowed_role).unwrap(),
            )
            .unwrap();
        storage
            .put(
                "_ai_roles",
                &blocked_role.id,
                &serde_json::to_vec(&blocked_role).unwrap(),
            )
            .unwrap();

        let rbac: Arc<dyn RbacGuard> = Arc::new(StubRbac);
        let query_exec: Arc<dyn ReadOnlyQueryExecutor> = Arc::new(StubQueryExec);
        let compiler = Arc::new(DbletCompiler::new(
            Arc::new(MockInferenceProvider::new()),
            query_exec.clone(),
            rbac.clone(),
        ));
        let mutate_cb: MutateCallback = Arc::new(|_claims, req| {
            Ok(MutationResult {
                table: req.table,
                op: req.op,
                affected_rows: 1,
                returned_row: Some(req.row),
            })
        });

        let server = McpServer::new(storage.clone(), rbac, query_exec, Some(compiler), mutate_cb);
        (storage, server)
    }

    fn claims(role: &str, is_admin: bool) -> SessionClaims {
        SessionClaims {
            user_id: "u-mcp".into(),
            email: "mcp@acme.test".into(),
            role_id: role.into(),
            is_admin,
            custom: HashMap::new(),
        }
    }

    #[tokio::test]
    async fn blocks_roles_without_can_use_mcp() {
        let (_storage, server) = make_server();
        let err = server
            .handle_rpc(
                &claims("viewer", false),
                json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "tools/list"
                }),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, TesseraError::Forbidden(_)));
    }

    #[tokio::test]
    async fn executes_all_four_tools_with_rbac_and_logs_mcp_audit() {
        let (storage, server) = make_server();
        let agent_claims = claims("agent_finance", false);

        // initialize & tools/list
        let init = server
            .handle_rpc(
                &agent_claims,
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
            )
            .await
            .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "tessera-mcp");

        let list = server
            .handle_rpc(
                &agent_claims,
                json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            )
            .await
            .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 4);

        // 1. tessera_introspect_schema (must NOT leak payroll table)
        let introspect = server
            .handle_rpc(
                &agent_claims,
                json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": { "name": "tessera_introspect_schema", "arguments": {} }
                }),
            )
            .await
            .unwrap();
        let ddl = introspect["result"]["structuredContent"]["ddl"]
            .as_str()
            .unwrap();
        assert!(ddl.contains("invoices"));
        assert!(!ddl.contains("payroll"));

        // 2. tessera_query_readonly
        let query = server
            .handle_rpc(
                &agent_claims,
                json!({
                    "jsonrpc": "2.0",
                    "id": 4,
                    "method": "tools/call",
                    "params": {
                        "name": "tessera_query_readonly",
                        "arguments": { "sql": "SELECT id FROM invoices" }
                    }
                }),
            )
            .await
            .unwrap();
        assert_eq!(query["result"]["structuredContent"]["total_rows"], 1);

        // 3. tessera_mutate (allowed on invoices, blocked on payroll)
        let mutate = server
            .handle_rpc(
                &agent_claims,
                json!({
                    "jsonrpc": "2.0",
                    "id": 5,
                    "method": "tools/call",
                    "params": {
                        "name": "tessera_mutate",
                        "arguments": {
                            "table": "invoices",
                            "op": "INSERT",
                            "row": { "id": "inv-99", "amount": 500 }
                        }
                    }
                }),
            )
            .await
            .unwrap();
        assert_eq!(mutate["result"]["structuredContent"]["affected_rows"], 1);

        let denied_mutate = server
            .handle_rpc(
                &agent_claims,
                json!({
                    "jsonrpc": "2.0",
                    "id": 6,
                    "method": "tools/call",
                    "params": {
                        "name": "tessera_mutate",
                        "arguments": {
                            "table": "payroll",
                            "op": "DELETE",
                            "primary_key": "p-1"
                        }
                    }
                }),
            )
            .await
            .unwrap_err();
        assert!(matches!(denied_mutate, TesseraError::Forbidden(_)));

        // 4. tessera_compile_dblet
        let compiled = server
            .handle_rpc(
                &agent_claims,
                json!({
                    "jsonrpc": "2.0",
                    "id": 7,
                    "method": "tools/call",
                    "params": {
                        "name": "tessera_compile_dblet",
                        "arguments": { "prompt": "Show all invoices" }
                    }
                }),
            )
            .await
            .unwrap();
        assert_eq!(
            compiled["result"]["structuredContent"]["role_id"],
            "agent_finance"
        );

        // Verify `_ai_audit` recorded all 5 tool calls as AuditActionType::McpCall
        let audit_rows = storage.scan_prefix("_ai_audit", "").unwrap();
        assert_eq!(audit_rows.len(), 5);
        for (_, bytes) in audit_rows {
            let ev: AuditEvent = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(ev.action_type, AuditActionType::McpCall);
        }
    }
}
