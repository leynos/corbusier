//! Exercise best-effort writes through public routing and storage methods.

use super::test_helpers::{
    TestBundle, bundle, register_start_discover, setup_success_result, test_request_ctx,
};
use crate::tool_registry::{
    domain::{McpServerId, ToolCallRequest, ToolRegistryDomainError},
    ports::{MockToolCatalogRepository, MockToolLogStore, ToolCatalogError, ToolLogStoreError},
    services::{ServicePorts, ToolDiscoveryRoutingService, ToolDiscoveryRoutingServiceError},
};
use eyre::Result;
use mockable::DefaultClock;
use rstest::rstest;
use serde_json::json;
use std::io;
use std::sync::{Arc, Mutex};
use tracing::instrument::WithSubscriber;

/// Per-test sink for the formatted warning stream used by the binary.
#[derive(Clone, Default)]
struct Warnings(Arc<Mutex<Vec<u8>>>);

impl io::Write for Warnings {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .map_err(|_| io::Error::other("poisoned warning buffer"))?
            .write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Warnings {
    fn subscriber(&self) -> impl tracing::Subscriber + Send + Sync + 'static {
        let writer = self.clone();
        tracing_subscriber::fmt()
            .with_env_filter("info")
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish()
    }

    fn verify(&self, event: &str) -> Result<()> {
        let buffer = self
            .0
            .lock()
            .map_err(|_| eyre::eyre!("poisoned warning buffer"))?;
        let text = std::str::from_utf8(&buffer)?;
        let count = text
            .lines()
            .filter(|line| line.contains("WARN") && line.contains(event))
            .count();
        eyre::ensure!(count == 1, "expected one {event} warning, received {count}");
        eyre::ensure!(
            !text.contains("sensitive"),
            "warning exposed a sensitive value"
        );
        Ok(())
    }
}

#[rstest]
#[case::rejected(false, "rejected")]
#[case::completed(true, "completed")]
#[tokio::test]
async fn audit_failure_preserves_call_outcome(
    bundle: TestBundle,
    #[case] valid: bool,
    #[case] phase: &str,
) -> Result<()> {
    let ctx = test_request_ctx();
    let service = bundle.discovery;
    register_start_discover(&bundle.host, &bundle.lifecycle, &service, &ctx).await?;
    setup_success_result(&bundle.host)?;
    let entries = service.list_catalog(&ctx).await?;
    let mut catalog = MockToolCatalogRepository::new();
    catalog
        .expect_find_by_tool_name()
        .once()
        .return_once(move |_, _| Ok(entries));
    catalog.expect_record_audit().once().return_once(|_, _| {
        Err(ToolCatalogError::persistence(
            "write",
            "sensitive adapter error",
        ))
    });
    let routing = ToolDiscoveryRoutingService::new(
        ServicePorts {
            catalog: Arc::new(catalog),
            registry: service.registry,
            host: service.host,
            governance: service.governance,
            log_store: service.log_store,
        },
        service.retention_policy,
        service.clock,
    );
    let params = if valid {
        json!({"path":"sensitive path"})
    } else {
        json!({})
    };
    let request = ToolCallRequest::new("read_file", params, &DefaultClock);
    let warnings = Warnings::default();
    let result = routing
        .call_tool(&ctx, &request)
        .with_subscriber(warnings.subscriber())
        .await;
    if valid {
        assert!(
            result?.outcome().is_success(),
            "the tool result must survive a failed audit"
        );
    } else {
        assert!(
            matches!(
                result,
                Err(ToolDiscoveryRoutingServiceError::Domain(
                    ToolRegistryDomainError::SchemaValidationFailed { .. }
                ))
            ),
            "the caller must retain the schema rejection"
        );
    }
    warnings.verify(&format!(
        "event=\"tool_registry.audit_write_failed\" phase=\"{phase}\""
    ))
}

#[rstest]
#[tokio::test]
async fn automatic_sweep_failure_preserves_the_stored_log(bundle: TestBundle) -> Result<()> {
    let service = bundle.discovery;
    let ctx = test_request_ctx();
    let server = McpServerId::new();
    let mut logs = MockToolLogStore::new();
    logs.expect_store_log().once().returning(|_, _| Ok(()));
    logs.expect_sweep_expired()
        .times(2)
        .returning(|_, _, _| Err(ToolLogStoreError::DeleteFailed("sensitive path".to_owned())));
    let routing = ToolDiscoveryRoutingService::new(
        ServicePorts {
            catalog: service.catalog,
            registry: service.registry,
            host: service.host,
            governance: service.governance,
            log_store: Arc::new(logs),
        },
        service.retention_policy,
        service.clock,
    );
    let warnings = Warnings::default();
    let stderr = bytes::Bytes::from_static(b"sensitive stderr");
    let stored = routing
        .store_startup_stderr(&ctx, server, stderr)
        .with_subscriber(warnings.subscriber())
        .await?;
    assert_eq!(
        stored.server_id(),
        server,
        "return metadata for the stored log"
    );
    warnings.verify("event=\"tool_registry.retention_sweep_failed\"")?;
    let result = routing.sweep_expired_logs(&ctx, server).await;
    assert!(
        matches!(
            result,
            Err(ToolDiscoveryRoutingServiceError::LogStore(
                ToolLogStoreError::DeleteFailed(_)
            ))
        ),
        "an explicit sweep must still return its error"
    );
    Ok(())
}
