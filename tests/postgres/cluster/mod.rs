//! Cluster lifecycle helpers for `PostgreSQL` integration tests.
//!
//! The embedded cluster is provided by the `pgtestkit` library's documented
//! fixtures. Each test process starts one shared cluster handle, while
//! `pgtestkit` gives every cluster its own data directory and setup lock, so
//! tests do not serialize on a process-wide test group.
//!
//! The database and template helpers in `pgtestkit` 0.9.1 are blocking. Tests
//! run inside a Tokio runtime, so they call those helpers through the shared
//! [`run_blocking`] wrapper. The temporary-database guard is also dropped on a
//! dedicated OS thread because its blocking cleanup opens a `postgres` client
//! whose runtime cannot be started from a Tokio worker thread. Both shims are
//! tracked by [upstream issue #515](https://github.com/leynos/pg-embed-setup-unpriv/issues/515),
//! which proposes async database helpers and an async drop path.
#[cfg(test)]
mod bootstrap_tests;
#[cfg(test)]
mod cleanup_tests;
#[cfg(test)]
mod timezone_tests;

use pgtestkit::fixtures::shared_cluster_handle;
use rstest::fixture;
use std::future::Future;
use std::io;
use std::sync::mpsc;
use std::thread::JoinHandle;

/// Error type shared by the `PostgreSQL` integration test helpers.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Shared `PostgreSQL` cluster handle used by integration tests.
pub type PostgresCluster = &'static pgtestkit::ClusterHandle;

/// Runs a blocking `pgtestkit` database operation away from the async runtime.
///
/// The blocking `postgres` client used by `pgtestkit` 0.9.1 starts a runtime
/// internally, so calling these helpers directly from a Tokio worker thread
/// panics. This wrapper is the single seam until upstream issue #515 ships
/// async database and template helpers.
///
/// # Parameters
///
/// - `operation`: The blocking database operation to run on the blocking pool.
///
/// # Returns
///
/// The value returned by `operation`.
///
/// # Errors
///
/// Returns any error produced by `operation`, or a join error if the blocking
/// task is cancelled.
pub async fn run_blocking<T, F>(operation: F) -> Result<T, BoxError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, BoxError> + Send + 'static,
{
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(|err| Box::new(err) as BoxError)?
}

/// RAII guard for a temporary test database.
///
/// The guard owns a `pgtestkit::TemporaryDatabase` and a cleanup thread started
/// before the database is created. `Drop` hands the database to that thread and
/// waits for it to finish, so cleanup neither runs on a Tokio worker thread nor
/// depends on spawning a thread during a potentially panicking drop. Until
/// upstream issue #515 provides an async drop path, callers must rely on `Drop`
/// rather than calling the library's consuming drop methods.
pub struct TemporaryDatabase {
    inner: Option<pgtestkit::TemporaryDatabase>,
    cleanup: CleanupWorker,
}

/// One-shot OS thread that drops a temporary database off the test runtime.
struct CleanupWorker {
    sender: mpsc::Sender<pgtestkit::TemporaryDatabase>,
    handle: Option<JoinHandle<()>>,
}

impl CleanupWorker {
    /// Starts the cleanup thread before any database exists to hand to it.
    fn spawn() -> io::Result<Self> {
        Self::spawn_with(|task| {
            std::thread::Builder::new()
                .name("pgtestkit-temp-db-drop".to_owned())
                .spawn(task)
        })
    }

    /// Starts a cleanup worker through an injected thread spawner.
    fn spawn_with<F>(spawn_thread: F) -> io::Result<Self>
    where
        F: FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    {
        let (sender, receiver) = mpsc::channel();
        let task: Box<dyn FnOnce() + Send> = Box::new(move || {
            if let Ok(inner) = receiver.recv() {
                drop_temporary_database(inner);
            }
        });
        let handle = spawn_thread(task)?;
        Ok(Self {
            sender,
            handle: Some(handle),
        })
    }
}

/// Drops a value on the cleanup thread and reports a panic.
fn drop_temporary_database<T>(inner: T) {
    let dropped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(inner)));
    if dropped.is_err() {
        tracing::warn!("temporary database cleanup thread panicked");
    }
}

impl TemporaryDatabase {
    const fn new(inner: pgtestkit::TemporaryDatabase, cleanup: CleanupWorker) -> Self {
        Self {
            inner: Some(inner),
            cleanup,
        }
    }

    /// Returns the database name.
    ///
    /// # Returns
    ///
    /// The name of the temporary database.
    #[must_use]
    pub fn name(&self) -> &str {
        self.inner
            .as_ref()
            .map_or("", pgtestkit::TemporaryDatabase::name)
    }

    /// Returns the database URL.
    ///
    /// # Returns
    ///
    /// The connection URL for the temporary database.
    #[must_use]
    pub fn url(&self) -> &str {
        self.inner
            .as_ref()
            .map_or("", pgtestkit::TemporaryDatabase::url)
    }
}

impl Drop for TemporaryDatabase {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take()
            && let Err(error) = self.cleanup.sender.send(inner)
        {
            tracing::warn!(
                %error,
                "temporary database cleanup thread stopped before receiving the database"
            );
            // Dropping here could start a nested runtime on a panicking
            // Tokio thread and abort. Leaking the guard is safer.
            std::mem::forget(error.0);
        }
        if let Some(handle) = self.cleanup.handle.take()
            && handle.join().is_err()
        {
            tracing::warn!("temporary database cleanup thread panicked");
        }
    }
}

/// Creates a temporary database cloned from a template.
///
/// This is the async-test wrapper around `pgtestkit`'s blocking
/// `temporary_database_from_template` method, tracked by upstream issue #515.
///
/// # Parameters
///
/// - `cluster`: The shared cluster handle that owns the template.
/// - `db_name`: The name of the temporary database to create.
/// - `template`: The template database to clone.
///
/// # Returns
///
/// A guard that drops the temporary database when it goes out of scope.
///
/// # Errors
///
/// Returns an error if the template does not exist, the database cannot be
/// created, the cleanup thread cannot be started, or the blocking worker fails.
pub async fn temporary_database_from_template(
    cluster: PostgresCluster,
    db_name: &str,
    template: &str,
) -> Result<TemporaryDatabase, BoxError> {
    temporary_database_from_template_with(
        TemporaryDatabaseRequest {
            cluster,
            db_name,
            template,
        },
        CleanupWorker::spawn,
        run_blocking,
    )
    .await
}

/// Inputs for creating a temporary database from a template.
struct TemporaryDatabaseRequest<'a> {
    cluster: PostgresCluster,
    db_name: &'a str,
    template: &'a str,
}

/// Blocking operation that creates a temporary database and its cleanup guard.
type CreateTemporaryDatabase =
    Box<dyn FnOnce() -> Result<TemporaryDatabase, BoxError> + Send + 'static>;

async fn temporary_database_from_template_with<F, R, Fut>(
    request: TemporaryDatabaseRequest<'_>,
    spawn_cleanup: F,
    run: R,
) -> Result<TemporaryDatabase, BoxError>
where
    F: FnOnce() -> io::Result<CleanupWorker>,
    R: FnOnce(CreateTemporaryDatabase) -> Fut,
    Fut: Future<Output = Result<TemporaryDatabase, BoxError>>,
{
    let cleanup = spawn_cleanup().map_err(|err| Box::new(err) as BoxError)?;
    let TemporaryDatabaseRequest {
        cluster,
        db_name,
        template,
    } = request;
    let owned_db_name = db_name.to_owned();
    let owned_template = template.to_owned();
    // Wrap the raw guard before returning from the blocking task. If the
    // caller is cancelled after the task completes, Tokio drops the finished
    // result on a runtime thread, so it must already own the cleanup thread.
    let operation: CreateTemporaryDatabase = Box::new(move || {
        let inner = cluster
            .temporary_database_from_template(owned_db_name, owned_template)
            .map_err(|err| Box::new(err) as BoxError)?;
        Ok(TemporaryDatabase::new(inner, cleanup))
    });
    run(operation).await
}

/// Provides a `PostgreSQL` test cluster suitable for the current test runner.
///
/// The synchronous `pgtestkit` constructor builds and owns a runtime, so it is
/// called on a fresh scoped thread where no test runtime is active.
///
/// # Returns
///
/// A shared cluster handle for the test process.
///
/// # Errors
///
/// Returns a skip marker error when the cluster cannot start.
#[fixture]
pub fn postgres_cluster() -> Result<PostgresCluster, BoxError> {
    shared_cluster()
}

fn shared_cluster() -> Result<PostgresCluster, BoxError> {
    shared_cluster_from(shared_cluster_handle)
}

fn shared_cluster_from<F, E>(bootstrap: F) -> Result<PostgresCluster, BoxError>
where
    F: FnOnce() -> Result<PostgresCluster, E> + Send,
    E: std::fmt::Display + Send,
{
    let outcome = std::thread::scope(|scope| scope.spawn(bootstrap).join());
    match outcome {
        Ok(Ok(handle)) => Ok(handle),
        Ok(Err(error)) => Err(skip_error(&error)),
        Err(_) => Err(skip_error(&"cluster bootstrap thread panicked")),
    }
}

fn skip_error(error: &impl std::fmt::Display) -> BoxError {
    Box::new(io::Error::other(format!(
        "SKIP-TEST-CLUSTER: failed to start PostgreSQL: {error}"
    )))
}
