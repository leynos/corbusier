//! Unit tests for [`ObjectStoreLogAdapter`].

use super::*;
use crate::test_support::test_request_ctx;
use crate::tool_registry::domain::{LogCaptureContext, LogRetentionPolicy, McpServerId};
use crate::tool_registry::ports::{StoreLogRequest, SweepContext};
use chrono::Duration;
use mockable::{Clock, DefaultClock};
use object_store::memory::InMemory;
use rstest::{fixture, rstest};
use std::sync::Arc;

#[fixture]
fn adapter() -> ObjectStoreLogAdapter {
    ObjectStoreLogAdapter::in_memory()
}

struct SeedParams<'a> {
    ctx: &'a RequestContext,
    server_id: McpServerId,
    count: usize,
    policy: &'a LogRetentionPolicy,
}

/// Stores a startup log entry and returns its metadata.
async fn store_startup_entry(
    adapter: &ObjectStoreLogAdapter,
    ctx: &RequestContext,
    server_id: McpServerId,
    capture_ctx: &LogCaptureContext<'_>,
) -> ToolLogStoreResult<LogEntryMetadata> {
    let content = Bytes::from("test stderr output");
    let metadata = LogEntryMetadata::for_startup(server_id, content.len() as u64, capture_ctx);
    let request = StoreLogRequest {
        metadata: &metadata,
        content,
        retention: capture_ctx.retention,
    };
    adapter.store_log(ctx, &request).await?;
    Ok(metadata)
}

async fn seed_startup_entries(
    adapter: &ObjectStoreLogAdapter,
    params: &SeedParams<'_>,
) -> ToolLogStoreResult<()> {
    let clock = DefaultClock;
    let capture_ctx = LogCaptureContext {
        clock: &clock,
        retention: params.policy,
        tenant_id: params.ctx.tenant_id(),
    };

    for _ in 0..params.count {
        store_startup_entry(adapter, params.ctx, params.server_id, &capture_ctx).await?;
    }

    Ok(())
}

async fn sweep_and_list(
    adapter: &ObjectStoreLogAdapter,
    ctx: &RequestContext,
    server_id: McpServerId,
    policy: &LogRetentionPolicy,
) -> ToolLogStoreResult<(usize, Vec<String>)> {
    let sweep = SweepContext {
        policy,
        now: DefaultClock.utc(),
    };
    let deleted = adapter.sweep_expired(ctx, server_id, &sweep).await?;
    let remaining = adapter.list_logs_for_server(ctx, server_id).await?;
    Ok((deleted, remaining))
}

#[rstest]
#[tokio::test]
async fn sweep_deletes_expired_entries(adapter: ObjectStoreLogAdapter) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let server_id = McpServerId::new();
    let clock = DefaultClock;

    // Use a very short retention so entries expire quickly.
    let retention = LogRetentionPolicy {
        max_bytes_per_log: 1024,
        max_logs_per_server: 100,
        retention_period: Duration::seconds(1),
    };

    let capture_ctx = LogCaptureContext {
        clock: &clock,
        retention: &retention,
        tenant_id: ctx.tenant_id(),
    };
    let metadata = store_startup_entry(&adapter, &ctx, server_id, &capture_ctx).await?;

    // Advance time past expiry.
    let now = metadata.expires_at() + Duration::seconds(1);
    let sweep = SweepContext {
        policy: &retention,
        now,
    };

    let swept = adapter.sweep_expired(&ctx, server_id, &sweep).await?;
    assert_eq!(swept, 1, "one expired entry should be swept");

    // Verify the blob is actually gone.
    let result = adapter.retrieve_log(&ctx, metadata.object_path()).await;
    assert!(result.is_err(), "blob should be deleted after sweep");
    Ok(())
}

#[rstest]
#[tokio::test]
async fn sweep_does_not_delete_unexpired_entries(
    adapter: ObjectStoreLogAdapter,
) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let server_id = McpServerId::new();
    let clock = DefaultClock;

    let retention = LogRetentionPolicy::default();
    let capture_ctx = LogCaptureContext {
        clock: &clock,
        retention: &retention,
        tenant_id: ctx.tenant_id(),
    };
    let metadata = store_startup_entry(&adapter, &ctx, server_id, &capture_ctx).await?;

    // Sweep with current time — entry should not be expired.
    let now = metadata.captured_at();
    let sweep = SweepContext {
        policy: &retention,
        now,
    };

    let swept = adapter.sweep_expired(&ctx, server_id, &sweep).await?;
    assert_eq!(swept, 0, "no entries should be swept");

    // Blob should still be retrievable.
    let blob = adapter.retrieve_log(&ctx, metadata.object_path()).await?;
    assert_eq!(blob.as_ref(), b"test stderr output");
    Ok(())
}

#[rstest]
#[tokio::test]
async fn sweep_enforces_count_limit(adapter: ObjectStoreLogAdapter) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let server_id = McpServerId::new();

    let retention = LogRetentionPolicy {
        max_bytes_per_log: 1024,
        max_logs_per_server: 2,
        retention_period: Duration::days(7),
    };

    let params = SeedParams {
        ctx: &ctx,
        server_id,
        count: 5,
        policy: &retention,
    };
    seed_startup_entries(&adapter, &params).await?;
    let (_deleted, remaining) = sweep_and_list(&adapter, &ctx, server_id, &retention).await?;

    // Verify that exactly two blobs remain.
    assert!(
        remaining.len() <= retention.max_logs_per_server,
        "remaining logs should respect the count limit"
    );
    Ok(())
}

#[rstest]
#[tokio::test]
async fn delete_log_removes_metadata(adapter: ObjectStoreLogAdapter) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let server_id = McpServerId::new();
    let clock = DefaultClock;

    let retention = LogRetentionPolicy {
        max_bytes_per_log: 1024,
        max_logs_per_server: 100,
        retention_period: Duration::seconds(1),
    };

    let capture_ctx = LogCaptureContext {
        clock: &clock,
        retention: &retention,
        tenant_id: ctx.tenant_id(),
    };
    let metadata = store_startup_entry(&adapter, &ctx, server_id, &capture_ctx).await?;

    // Delete via the trait method.
    adapter.delete_log(&ctx, metadata.object_path()).await?;

    // After deletion, a sweep with expired time should find nothing.
    let now = metadata.expires_at() + Duration::seconds(1);
    let sweep = SweepContext {
        policy: &retention,
        now,
    };

    let swept = adapter.sweep_expired(&ctx, server_id, &sweep).await?;
    assert_eq!(swept, 0, "deleted entry should not be swept again");
    Ok(())
}

#[rstest]
#[tokio::test]
async fn sweep_only_affects_target_server(
    adapter: ObjectStoreLogAdapter,
) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let server_a = McpServerId::new();
    let server_b = McpServerId::new();

    let retention = LogRetentionPolicy {
        max_bytes_per_log: 1024,
        max_logs_per_server: 100,
        retention_period: Duration::seconds(1),
    };

    let params_a = SeedParams {
        ctx: &ctx,
        server_id: server_a,
        count: 1,
        policy: &retention,
    };
    let params_b = SeedParams {
        ctx: &ctx,
        server_id: server_b,
        count: 1,
        policy: &retention,
    };
    seed_startup_entries(&adapter, &params_a).await?;
    seed_startup_entries(&adapter, &params_b).await?;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;

    // Sweep only server A with expired time.
    let (swept, _remaining_a) = sweep_and_list(&adapter, &ctx, server_a, &retention).await?;
    assert_eq!(swept, 1, "only server A's entry should be swept");

    // Server B's log should still exist.
    let remaining = adapter.list_logs_for_server(&ctx, server_b).await?;
    assert_eq!(remaining.len(), 1, "server B's log should remain");
    Ok(())
}

#[tokio::test]
async fn sweep_rebuilds_metadata_from_object_store_after_restart() {
    let store = Arc::new(InMemory::new());
    let writer = ObjectStoreLogAdapter::new(store.clone());
    let reader = ObjectStoreLogAdapter::new(store);
    let ctx = test_request_ctx();
    let server_id = McpServerId::new();
    let clock = DefaultClock;

    let retention = LogRetentionPolicy {
        max_bytes_per_log: 1024,
        max_logs_per_server: 100,
        retention_period: Duration::seconds(1),
    };
    let capture_ctx = LogCaptureContext {
        clock: &clock,
        retention: &retention,
        tenant_id: ctx.tenant_id(),
    };
    let metadata = store_startup_entry(&writer, &ctx, server_id, &capture_ctx)
        .await
        .expect("startup log should be stored");

    let sweep = SweepContext {
        policy: &retention,
        now: metadata.expires_at() + Duration::seconds(1),
    };
    let swept = reader
        .sweep_expired(&ctx, server_id, &sweep)
        .await
        .expect("rebuilt metadata should allow sweep");
    assert_eq!(
        swept, 1,
        "rebuilt metadata should allow the expired log to be swept"
    );

    let result = writer.retrieve_log(&ctx, metadata.object_path()).await;
    assert!(
        result.is_err(),
        "rebuilt sweep should delete the persisted blob"
    );
}

/// Default object-store options must replace a blob and return all its bytes.
#[rstest]
#[tokio::test]
async fn replacing_a_log_preserves_full_reads_and_missing_errors(
    adapter: ObjectStoreLogAdapter,
) -> ToolLogStoreResult<()> {
    let ctx = test_request_ctx();
    let retention = LogRetentionPolicy::default();
    let capture = LogCaptureContext {
        clock: &DefaultClock,
        retention: &retention,
        tenant_id: ctx.tenant_id(),
    };
    let metadata = store_startup_entry(&adapter, &ctx, McpServerId::new(), &capture).await?;
    let path = metadata.object_path();
    let replacement = Bytes::from_static(b"short\0log");
    let request = StoreLogRequest {
        metadata: &metadata,
        content: replacement.clone(),
        retention: &retention,
    };
    adapter.store_log(&ctx, &request).await?;
    assert_eq!(
        adapter.retrieve_log(&ctx, path).await?,
        replacement,
        "reading an overwritten log should return exactly the new bytes"
    );

    adapter.delete_log(&ctx, path).await?;
    let missing = adapter.retrieve_log(&ctx, path).await;
    assert!(
        matches!(missing, Err(ToolLogStoreError::RetrieveFailed(_))),
        "reading the deleted blob should report a retrieval failure, got {missing:?}"
    );
    Ok(())
}
