//! Unit tests for cluster bootstrap failure mapping and blocking helpers.

use super::{BoxError, PostgresCluster, run_blocking, shared_cluster_from, skip_error};
use std::io;

#[test]
fn failed_bootstrap_maps_to_skip_marker() {
    let error = shared_cluster_from(|| Err::<PostgresCluster, &str>("bootstrap refused"))
        .expect_err("failed bootstrap should return a skip marker error");
    let message = error.to_string();
    assert!(
        message.starts_with("SKIP-TEST-CLUSTER: failed to start PostgreSQL:"),
        "failed bootstrap should start with the skip marker: {message}"
    );
    assert!(
        message.contains("bootstrap refused"),
        "failed bootstrap should preserve the underlying error: {message}"
    );
}

#[test]
fn panicking_bootstrap_maps_to_skip_marker() {
    let error = shared_cluster_from(|| -> Result<PostgresCluster, &str> {
        std::panic::resume_unwind(Box::new("bootstrap panicked"))
    })
    .expect_err("panicking bootstrap should return a skip marker error");
    let message = error.to_string();
    assert!(
        message.starts_with("SKIP-TEST-CLUSTER: failed to start PostgreSQL:"),
        "panicking bootstrap should start with the skip marker: {message}"
    );
    assert!(
        message.contains("cluster bootstrap thread panicked"),
        "panicking bootstrap should explain the thread panic: {message}"
    );
}

#[test]
fn skip_error_prefixes_bootstrap_failures() {
    let error = skip_error(&"disk unavailable");
    assert_eq!(
        error.to_string(),
        "SKIP-TEST-CLUSTER: failed to start PostgreSQL: disk unavailable",
        "skip_error should wrap the cause with the cluster skip marker"
    );
}

#[tokio::test]
async fn run_blocking_propagates_operation_error() {
    let result: Result<(), BoxError> =
        run_blocking(|| Err(Box::new(io::Error::other("blocking operation failed")) as BoxError))
            .await;
    let error = result.expect_err("run_blocking should propagate the operation error");
    assert!(
        error.to_string().contains("blocking operation failed"),
        "run_blocking should preserve the operation error: {error}"
    );
}

#[tokio::test]
async fn run_blocking_maps_panics_to_join_errors() {
    let result: Result<(), BoxError> = run_blocking(|| -> Result<(), BoxError> {
        std::panic::resume_unwind(Box::new("blocking operation panicked"))
    })
    .await;
    let error = result.expect_err("run_blocking should map a panicking task to an error");
    assert!(
        error.downcast_ref::<tokio::task::JoinError>().is_some(),
        "run_blocking should return the spawn_blocking join error: {error}"
    );
}
