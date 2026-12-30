//! In-memory runtime host adapter for MCP server lifecycle tests.

use crate::context::{RequestContext, TenantId};
use crate::tool_registry::{
    domain::{
        McpServerHealthSnapshot, McpServerId, McpServerName, McpServerRegistration,
        McpToolDefinition, ToolCallRequest,
    },
    ports::{
        McpServerHost, McpServerHostError, McpServerHostResult, StartHostResult, ToolCallHostResult,
    },
};
use async_trait::async_trait;
use chrono::Utc;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod runtime_tests;

/// In-memory MCP server host adapter.
///
/// This adapter models lifecycle behaviour without spawning external
/// processes. It is suitable for unit and integration tests and for local
/// deterministic orchestration flows.
#[derive(Debug, Clone, Default)]
pub struct InMemoryMcpServerHost {
    state: Arc<RwLock<InMemoryHostState>>,
}

#[derive(Debug, Default)]
struct InMemoryHostState {
    running_servers: HashSet<McpServerId>,
    unhealthy_servers: HashMap<McpServerId, String>,
    tool_catalogs: HashMap<McpServerName, Vec<McpToolDefinition>>,
    tool_call_results: HashMap<ToolCallStateKey, Value>,
    tool_call_stderr: HashMap<ToolCallStateKey, bytes::Bytes>,
    tool_call_counts: HashMap<ToolCallStateKey, usize>,
    startup_stderr: HashMap<McpServerName, bytes::Bytes>,
}

type ToolCallStateKey = (TenantId, McpServerId, String);

fn tool_call_state_key(
    ctx: &RequestContext,
    server_id: McpServerId,
    tool_name: &str,
) -> ToolCallStateKey {
    (ctx.tenant_id(), server_id, tool_name.to_owned())
}

impl InMemoryMcpServerHost {
    /// Creates an empty in-memory host.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn read_state(&self) -> McpServerHostResult<RwLockReadGuard<'_, InMemoryHostState>> {
        self.state
            .read()
            .map_err(|err| McpServerHostError::CommunicationError {
                server_id: McpServerId::from_uuid(uuid::Uuid::nil()),
                reason: err.to_string(),
            })
    }

    fn write_state(&self) -> McpServerHostResult<RwLockWriteGuard<'_, InMemoryHostState>> {
        self.state
            .write()
            .map_err(|err| McpServerHostError::CommunicationError {
                server_id: McpServerId::from_uuid(uuid::Uuid::nil()),
                reason: err.to_string(),
            })
    }

    fn modify_state(&self, f: impl FnOnce(&mut InMemoryHostState)) -> McpServerHostResult<()> {
        let mut state = self.write_state()?;
        f(&mut state);
        Ok(())
    }

    /// Associates a tool catalog with a server name.
    ///
    /// Existing catalog entries are replaced.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn set_tool_catalog(
        &self,
        server_name: McpServerName,
        tools: Vec<McpToolDefinition>,
    ) -> McpServerHostResult<()> {
        self.modify_state(|s| {
            s.tool_catalogs.insert(server_name, tools);
        })
    }

    /// Marks a running server as unhealthy with a diagnostic message.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn set_unhealthy(
        &self,
        server_id: McpServerId,
        message: impl Into<String>,
    ) -> McpServerHostResult<()> {
        let msg = message.into().trim().to_owned();
        self.modify_state(|s| {
            s.unhealthy_servers.insert(server_id, msg);
        })
    }

    /// Configures the result that `call_tool` will return for one tenant's
    /// registered server and tool name combination.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn set_tool_call_result(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
        tool_name: impl Into<String>,
        result: Value,
    ) -> McpServerHostResult<()> {
        let tool_name = tool_name.into();
        let key = tool_call_state_key(ctx, server_id, &tool_name);
        self.modify_state(|s| {
            s.tool_call_results.insert(key, result);
        })
    }

    /// Configures stderr output for one tenant's registered server and tool.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn set_tool_call_stderr(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
        tool_name: impl Into<String>,
        stderr: bytes::Bytes,
    ) -> McpServerHostResult<()> {
        let tool_name = tool_name.into();
        let key = tool_call_state_key(ctx, server_id, &tool_name);
        self.modify_state(|s| {
            s.tool_call_stderr.insert(key, stderr);
        })
    }

    /// Configures stderr output that `start` will return for a given
    /// server name.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn set_startup_stderr(
        &self,
        server_name: McpServerName,
        stderr: bytes::Bytes,
    ) -> McpServerHostResult<()> {
        self.modify_state(|s| {
            s.startup_stderr.insert(server_name, stderr);
        })
    }

    /// Returns how many times a tool was invoked for a tenant's server.
    ///
    /// # Errors
    ///
    /// Returns host runtime errors when lock acquisition fails.
    pub fn tool_call_count(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
        tool_name: &str,
    ) -> McpServerHostResult<usize> {
        let state = self.read_state()?;
        Ok(state
            .tool_call_counts
            .get(&tool_call_state_key(ctx, server_id, tool_name))
            .copied()
            .unwrap_or_default())
    }
}

#[async_trait]
impl McpServerHost for InMemoryMcpServerHost {
    async fn start(
        &self,
        _ctx: &RequestContext,
        server: &McpServerRegistration,
    ) -> McpServerHostResult<StartHostResult> {
        let mut state = self.write_state()?;
        state.running_servers.insert(server.id());
        state.unhealthy_servers.remove(&server.id());
        let startup_stderr = state.startup_stderr.get(server.name()).cloned();
        Ok(StartHostResult { startup_stderr })
    }

    async fn stop(
        &self,
        _ctx: &RequestContext,
        server: &McpServerRegistration,
    ) -> McpServerHostResult<()> {
        let mut state = self.write_state()?;
        state.running_servers.remove(&server.id());
        state.unhealthy_servers.remove(&server.id());
        Ok(())
    }

    async fn health(
        &self,
        _ctx: &RequestContext,
        server: &McpServerRegistration,
    ) -> McpServerHostResult<McpServerHealthSnapshot> {
        let state = self.read_state()?;

        let checked_at = Utc::now();
        if !state.running_servers.contains(&server.id()) {
            return Ok(McpServerHealthSnapshot::unknown(checked_at));
        }

        if let Some(message) = state.unhealthy_servers.get(&server.id()) {
            return Ok(McpServerHealthSnapshot::unhealthy(
                checked_at,
                message.clone(),
            ));
        }

        Ok(McpServerHealthSnapshot::healthy(checked_at))
    }

    async fn list_tools(
        &self,
        _ctx: &RequestContext,
        server: &McpServerRegistration,
    ) -> McpServerHostResult<Vec<McpToolDefinition>> {
        let state = self.read_state()?;

        if !state.running_servers.contains(&server.id()) {
            return Err(McpServerHostError::NotRunning(server.id()));
        }

        Ok(state
            .tool_catalogs
            .get(server.name())
            .cloned()
            .unwrap_or_default())
    }

    async fn call_tool(
        &self,
        ctx: &RequestContext,
        server: &McpServerRegistration,
        request: &ToolCallRequest,
    ) -> McpServerHostResult<ToolCallHostResult> {
        let mut state = self.write_state()?;

        if !state.running_servers.contains(&server.id()) {
            return Err(McpServerHostError::NotRunning(server.id()));
        }

        let tool_name = request.tool_name();
        let key = tool_call_state_key(ctx, server.id(), tool_name);
        *state.tool_call_counts.entry(key.clone()).or_insert(0) += 1;
        let content = state.tool_call_results.get(&key).cloned().ok_or_else(|| {
            McpServerHostError::ToolCallFailed {
                server_id: server.id(),
                tool_name: tool_name.to_owned(),
                reason: "no result configured for this tool".to_owned(),
            }
        })?;
        let stderr_output = state.tool_call_stderr.get(&key).cloned();

        Ok(ToolCallHostResult {
            content,
            stderr_output,
        })
    }
}
