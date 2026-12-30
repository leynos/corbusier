//! Tests for temporary-database cleanup thread hand-off and failure paths.

use super::{
    BoxError, CleanupWorker, PostgresCluster, TemporaryDatabase, TemporaryDatabaseRequest,
    drop_temporary_database, postgres_cluster, run_blocking, temporary_database_from_template,
    temporary_database_from_template_with,
};
use crate::postgres::helpers::{TEMPLATE_DB, ensure_template};
use rstest::rstest;
use std::io;
use std::sync::{Arc, Mutex, mpsc};
use uuid::Uuid;

async fn database_exists(cluster: PostgresCluster, name: &str) -> Result<bool, BoxError> {
    let owned_name = name.to_owned();
    run_blocking(move || {
        cluster
            .database_exists(owned_name)
            .map_err(|error| Box::new(error) as BoxError)
    })
    .await
}

#[test]
fn cleanup_worker_spawn_failure_is_returned() {
    let error = CleanupWorker::spawn_with(|_| Err(io::Error::other("spawn refused")))
        .err()
        .expect("CleanupWorker::spawn_with should return a thread spawn error");
    assert_eq!(
        error.to_string(),
        "spawn refused",
        "CleanupWorker::spawn_with should expose the thread spawn failure"
    );
}

struct PanicOnDrop;

impl Drop for PanicOnDrop {
    fn drop(&mut self) {
        std::panic::resume_unwind(Box::new("cleanup panic"));
    }
}

#[derive(Clone)]
struct SharedLog(Arc<Mutex<Vec<u8>>>);

impl io::Write for SharedLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut buffer = self
            .0
            .lock()
            .map_err(|_| io::Error::other("log lock poisoned"))?;
        buffer.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn drop_temporary_database_logs_panic_and_contains_it() {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer_buffer = Arc::clone(&buffer);
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || SharedLog(Arc::clone(&writer_buffer)))
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        drop_temporary_database(PanicOnDrop);
    });
    let output = buffer
        .lock()
        .expect("captured log buffer should not be poisoned")
        .clone();
    let text = String::from_utf8_lossy(output.as_slice());
    assert!(
        text.contains("temporary database cleanup thread panicked"),
        "panic during cleanup should be logged: {text}"
    );
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn dropping_guard_removes_database(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<(), BoxError> {
    let cluster = postgres_cluster?;
    ensure_template(cluster).await?;
    let db_name = format!("drop_guard_{}", Uuid::new_v4());
    let guard = temporary_database_from_template(cluster, &db_name, TEMPLATE_DB).await?;
    let name = guard.name().to_owned();
    assert_eq!(
        name, db_name,
        "the guard should expose the newly created database name"
    );
    assert!(
        database_exists(cluster, &name).await?,
        "the temporary database should exist while the guard is alive"
    );
    drop(guard);
    assert!(
        !database_exists(cluster, &name).await?,
        "dropping the guard should remove the temporary database"
    );
    Ok(())
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn spawn_failure_returns_before_database_creation(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<(), BoxError> {
    let cluster = postgres_cluster?;
    let db_name = format!("spawn_failure_{}", Uuid::new_v4());
    let result = temporary_database_from_template_with(
        TemporaryDatabaseRequest {
            cluster,
            db_name: &db_name,
            template: TEMPLATE_DB,
        },
        || Err(io::Error::other("cleanup thread spawn refused")),
        run_blocking,
    )
    .await;
    let error = result
        .err()
        .expect("a cleanup worker spawn failure should abort template creation");
    assert!(
        error.to_string().contains("cleanup thread spawn refused"),
        "spawn failure should propagate from template creation: {error}"
    );
    assert!(
        !database_exists(cluster, &db_name).await?,
        "spawn failure should return before a database guard is created"
    );
    Ok(())
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn cancelled_creation_removes_completed_database(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<(), BoxError> {
    let cluster = postgres_cluster?;
    ensure_template(cluster).await?;
    let db_name = format!("cancelled_create_{}", Uuid::new_v4());
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let owned_name = db_name.clone();
    let task = tokio::spawn(async move {
        temporary_database_from_template_with(
            TemporaryDatabaseRequest {
                cluster,
                db_name: &owned_name,
                template: TEMPLATE_DB,
            },
            CleanupWorker::spawn,
            move |operation| {
                let handle = tokio::task::spawn_blocking(operation);
                async move {
                    while !handle.is_finished() {
                        tokio::task::yield_now().await;
                    }
                    assert!(
                        ready_tx.send(()).is_ok(),
                        "cancellation test receiver should still be listening"
                    );
                    // Stay pending so the caller is cancelled while holding the
                    // finished blocking result instead of receiving it.
                    std::future::pending::<Result<TemporaryDatabase, BoxError>>().await
                }
            },
        )
        .await
    });
    ready_rx
        .await
        .expect("blocking creation should finish before cancellation");
    assert!(
        database_exists(cluster, &db_name).await?,
        "blocking creation should have created the database before cancellation"
    );
    task.abort();
    let outcome = task.await;
    assert!(
        outcome.is_err(),
        "aborting the creation task should cancel it"
    );
    assert!(
        !database_exists(cluster, &db_name).await?,
        "discarding a completed creation result should remove the database"
    );
    Ok(())
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn cleanup_handoff_failure_leaks_guard_on_caller_thread(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<(), BoxError> {
    let cluster = postgres_cluster?;
    ensure_template(cluster).await?;
    let db_name = format!("handoff_failure_{}", Uuid::new_v4());
    let raw = run_blocking(move || {
        cluster
            .temporary_database_from_template(db_name, TEMPLATE_DB)
            .map_err(|error| Box::new(error) as BoxError)
    })
    .await?;
    let (sender, receiver) = mpsc::channel();
    drop(receiver);
    let cleanup = CleanupWorker {
        sender,
        handle: None,
    };
    let guard = TemporaryDatabase::new(raw, cleanup);
    let name = guard.name().to_owned();
    drop(guard);
    assert!(
        database_exists(cluster, &name).await?,
        "a failed hand-off should leak the guard instead of dropping it on the runtime"
    );
    run_blocking(move || {
        cluster
            .drop_database(name)
            .map_err(|error| Box::new(error) as BoxError)
    })
    .await?;
    Ok(())
}
