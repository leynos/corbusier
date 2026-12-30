//! Object store adapter for tool stderr log capture and retrieval.
//!
//! The adapter maintains an in-memory metadata index alongside the
//! blob store so that [`ToolLogStore::sweep_expired`] can identify
//! expired or excess entries without relying on the caller to supply
//! the full metadata slice (which the service layer cannot provide
//! for the object-store backend).

mod path_rebuild;

use crate::context::RequestContext;
use crate::tool_registry::{
    domain::{LogEntryMetadata, McpServerId, PersistedLogEntryData},
    ports::{StoreLogRequest, SweepContext, ToolLogStore, ToolLogStoreError, ToolLogStoreResult},
};
use async_trait::async_trait;
use bytes::Bytes;
use futures::TryStreamExt;
use object_store::{ObjectStore, path::Path};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::RwLock;

use self::path_rebuild::rebuild_metadata_from_object_meta;

/// Adapter wrapping an [`ObjectStore`] backend for tool stderr log storage.
///
/// Supports any `object_store` backend: `InMemory` for tests,
/// `LocalFileSystem` for development, and cloud backends (S3, GCS)
/// for production use.
///
/// An in-memory metadata index tracks every stored entry so that
/// retention sweeps can operate without external metadata.
#[derive(Debug, Clone)]
pub struct ObjectStoreLogAdapter {
    store: Arc<dyn ObjectStore>,
    /// In-memory metadata index keyed by `object_path`.
    metadata: Arc<RwLock<HashMap<String, LogEntryMetadata>>>,
}

impl ObjectStoreLogAdapter {
    /// Creates a new log adapter from any [`ObjectStore`] implementation.
    #[must_use]
    pub fn new(store: Arc<dyn ObjectStore>) -> Self {
        Self {
            store,
            metadata: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Creates an in-memory backed adapter for tests.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            store: Arc::new(object_store::memory::InMemory::new()),
            metadata: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Deletes a blob directly from the object store, bypassing the
    /// trait method (which requires `&RequestContext`).
    async fn delete_blob(&self, path: &str) -> ToolLogStoreResult<()> {
        let object_path = Path::from(path);
        self.store
            .delete(&object_path)
            .await
            .map_err(|err| ToolLogStoreError::DeleteFailed(err.to_string()))
    }

    /// Collects metadata entries for `server_id`.
    ///
    /// Falls back to rebuilding the in-memory index from object-store
    /// listings when the current process has not yet observed this
    /// server's blobs.
    async fn collect_server_metadata(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
        sweep: &SweepContext<'_>,
    ) -> ToolLogStoreResult<Vec<LogEntryMetadata>> {
        let mut merged_entries: HashMap<String, LogEntryMetadata> = self
            .metadata
            .read()
            .await
            .values()
            .filter(|e| e.server_id() == server_id)
            .cloned()
            .map(|entry| (entry.object_path().to_owned(), entry))
            .collect();

        let prefix = Path::from(format!("tool_logs/{}/{server_id}/", ctx.tenant_id()));
        let rebuilt_entries: Vec<LogEntryMetadata> = self
            .store
            .list(Some(&prefix))
            .try_filter_map(|meta| async move {
                Ok(rebuild_metadata_from_object_meta(
                    &meta,
                    server_id,
                    sweep.policy.retention_period,
                ))
            })
            .try_collect()
            .await
            .map_err(|err| ToolLogStoreError::ListFailed(err.to_string()))?;
        for entry in &rebuilt_entries {
            merged_entries.insert(entry.object_path().to_owned(), entry.clone());
        }

        let mut guard = self.metadata.write().await;
        for entry in merged_entries.values() {
            guard.insert(entry.object_path().to_owned(), entry.clone());
        }
        Ok(merged_entries.into_values().collect())
    }

    /// Deletes log entries whose retention period has elapsed.
    ///
    /// On partial failure the metadata index is purged for entries
    /// that were successfully deleted before the error occurred.
    async fn delete_expired_entries(
        &self,
        entries: &[LogEntryMetadata],
        sweep: &SweepContext<'_>,
    ) -> ToolLogStoreResult<Vec<String>> {
        let expired: Vec<&LogEntryMetadata> = entries
            .iter()
            .filter(|e| sweep.policy.is_expired(e, sweep.now))
            .collect();
        let mut swept_keys = Vec::new();
        for entry in expired {
            if let Err(err) = self.delete_blob(entry.object_path()).await {
                self.purge_metadata_keys(&swept_keys).await;
                return Err(err);
            }
            swept_keys.push(entry.object_path().to_owned());
        }
        Ok(swept_keys)
    }

    /// Removes the oldest logs when a server exceeds its count limit.
    ///
    /// On partial failure the metadata index is purged for entries
    /// that were successfully deleted before the error occurred.
    async fn enforce_count_limit(
        &self,
        entries: &[LogEntryMetadata],
        swept_keys: &[String],
        sweep: &SweepContext<'_>,
    ) -> ToolLogStoreResult<Vec<String>> {
        let swept_set: HashSet<&str> = swept_keys.iter().map(String::as_str).collect();
        let mut remaining: Vec<&LogEntryMetadata> = entries
            .iter()
            .filter(|e| {
                !sweep.policy.is_expired(e, sweep.now) && !swept_set.contains(e.object_path())
            })
            .collect();

        let max = sweep.policy.max_logs_per_server;
        if remaining.len() <= max {
            return Ok(Vec::new());
        }

        let excess = remaining.len().saturating_sub(max);
        remaining.sort_by_key(|e| e.captured_at());

        let mut excess_keys = Vec::new();
        for entry in remaining.into_iter().take(excess) {
            if let Err(err) = self.delete_blob(entry.object_path()).await {
                self.purge_metadata_keys(&excess_keys).await;
                return Err(err);
            }
            excess_keys.push(entry.object_path().to_owned());
        }
        Ok(excess_keys)
    }

    /// Removes the given keys from the in-memory metadata index.
    async fn purge_metadata_keys(&self, keys: &[String]) {
        if keys.is_empty() {
            return;
        }
        let mut guard = self.metadata.write().await;
        for key in keys {
            guard.remove(key);
        }
    }
}

/// Validates that `path` belongs to the expected tenant.
fn validate_tenant_prefix(ctx: &RequestContext, path: &str) -> ToolLogStoreResult<()> {
    let expected_prefix = format!("tool_logs/{}/", ctx.tenant_id());
    if !path.starts_with(&expected_prefix) {
        return Err(ToolLogStoreError::TenantMismatch {
            path: path.to_owned(),
            expected_prefix,
        });
    }
    Ok(())
}

#[async_trait]
impl ToolLogStore for ObjectStoreLogAdapter {
    async fn store_log<'request>(
        &self,
        ctx: &RequestContext,
        req: &StoreLogRequest<'request>,
    ) -> ToolLogStoreResult<()> {
        validate_tenant_prefix(ctx, req.metadata.object_path())?;
        let path = Path::from(req.metadata.object_path());
        let truncated = truncate_if_needed(req.content.clone(), req.retention.max_bytes_per_log);
        let truncated_len = u64::try_from(truncated.len())
            .map_err(|err| ToolLogStoreError::StoreFailed(err.to_string()))?;
        self.store
            .put(&path, truncated.into())
            .await
            .map_err(|err| ToolLogStoreError::StoreFailed(err.to_string()))?;

        let cached_metadata = LogEntryMetadata::from_persisted(PersistedLogEntryData {
            id: req.metadata.id(),
            server_id: req.metadata.server_id(),
            kind: req.metadata.kind().clone(),
            object_path: req.metadata.object_path().to_owned(),
            byte_count: truncated_len,
            captured_at: req.metadata.captured_at(),
            expires_at: req.metadata.expires_at(),
        });

        // Track metadata for retention sweeps.
        self.metadata
            .write()
            .await
            .insert(req.metadata.object_path().to_owned(), cached_metadata);
        Ok(())
    }

    async fn retrieve_log(&self, ctx: &RequestContext, path: &str) -> ToolLogStoreResult<Bytes> {
        validate_tenant_prefix(ctx, path)?;
        let object_path = Path::from(path);
        let result = self
            .store
            .get(&object_path)
            .await
            .map_err(|err| ToolLogStoreError::RetrieveFailed(err.to_string()))?;
        result
            .bytes()
            .await
            .map_err(|err| ToolLogStoreError::RetrieveFailed(err.to_string()))
    }

    async fn delete_log(&self, ctx: &RequestContext, path: &str) -> ToolLogStoreResult<()> {
        validate_tenant_prefix(ctx, path)?;
        let object_path = Path::from(path);
        self.store
            .delete(&object_path)
            .await
            .map_err(|err| ToolLogStoreError::DeleteFailed(err.to_string()))?;

        // Remove from internal metadata index.
        self.metadata.write().await.remove(path);
        Ok(())
    }

    async fn list_logs_for_server(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
    ) -> ToolLogStoreResult<Vec<String>> {
        let tenant_id = ctx.tenant_id();
        let prefix = Path::from(format!("tool_logs/{tenant_id}/{server_id}/"));

        self.store
            .list(Some(&prefix))
            .map_ok(|meta| meta.location.to_string())
            .try_collect()
            .await
            .map_err(|err| ToolLogStoreError::ListFailed(err.to_string()))
    }

    async fn sweep_expired<'policy>(
        &self,
        ctx: &RequestContext,
        server_id: McpServerId,
        sweep: &SweepContext<'policy>,
    ) -> ToolLogStoreResult<usize> {
        let entries = self.collect_server_metadata(ctx, server_id, sweep).await?;

        // Filter entries to those belonging to the calling tenant.
        let expected_prefix = format!("tool_logs/{}/", ctx.tenant_id());
        let tenant_entries: Vec<LogEntryMetadata> = entries
            .into_iter()
            .filter(|e| e.object_path().starts_with(&expected_prefix))
            .collect();

        let swept = self.delete_expired_entries(&tenant_entries, sweep).await?;
        let excess = self
            .enforce_count_limit(&tenant_entries, &swept, sweep)
            .await?;

        // Purge swept keys from the internal metadata index.
        let total_keys: Vec<String> = swept.into_iter().chain(excess).collect();
        if !total_keys.is_empty() {
            let mut guard = self.metadata.write().await;
            for key in &total_keys {
                guard.remove(key);
            }
        }

        Ok(total_keys.len())
    }
}

/// Truncates content if it exceeds `max_bytes`.
///
/// Appends a truncation marker only when the configured byte cap is
/// larger than the marker itself.
#[expect(
    clippy::cast_possible_truncation,
    reason = "log sizes are well within usize range on all supported platforms"
)]
fn truncate_if_needed(content: Bytes, max_bytes: u64) -> Bytes {
    let max = max_bytes as usize;
    if content.len() <= max {
        return content;
    }
    let marker = b"\n--- truncated at max_bytes_per_log ---\n";
    if max <= marker.len() {
        // Cap is too small for the marker; just hard-truncate.
        return content.slice(..max);
    }
    let truncation_point = max.saturating_sub(marker.len());
    let mut truncated = content.slice(..truncation_point).to_vec();
    truncated.extend_from_slice(marker);
    Bytes::from(truncated)
}

#[cfg(test)]
mod tests;
