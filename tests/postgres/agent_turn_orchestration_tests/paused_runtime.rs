//! Test runtime wrapper that deterministically pauses session creation.
//!
//! The concurrent orchestration test needs the first call to hold its session
//! reservation before the second call runs. This wrapper blocks inside
//! `create_session` until the test releases it and reports early failure or
//! timeout instead of letting the test wait forever.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use corbusier::agent_backend::{
    adapters::memory::InMemoryAgentRuntime,
    domain::{
        AgentBackendRegistration, RuntimeSessionId, TurnExecutionRequest, TurnExecutionResult,
    },
    ports::{AgentRuntimePort, AgentRuntimeResult},
    services::{AgentTurnOrchestrationError, ExecuteAgentTurnRequest, ExecuteAgentTurnResponse},
};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use uuid::Uuid;

use super::common::{OrchestrationContext, orchestrator_with_runtime};
use crate::postgres::helpers::BoxError;

/// How long the test waits for the first call to reach session creation.
const ENTRY_TIMEOUT: Duration = Duration::from_secs(10);

/// Runtime wrapper that pauses session creation so a concurrent call can race
/// the reservation deterministically.
pub struct PausedSessionRuntime {
    inner: Arc<InMemoryAgentRuntime>,
    entered_create_session: Arc<Notify>,
    release_create_session: Arc<Notify>,
}

impl PausedSessionRuntime {
    /// Creates a paused runtime delegating all work to `inner`.
    pub fn new(inner: Arc<InMemoryAgentRuntime>) -> Self {
        Self {
            inner,
            entered_create_session: Arc::new(Notify::new()),
            release_create_session: Arc::new(Notify::new()),
        }
    }

    /// Returns the notification fired when session creation starts.
    pub fn entered_create_session(&self) -> Arc<Notify> {
        Arc::clone(&self.entered_create_session)
    }

    /// Returns the notification that releases a paused session creation.
    pub fn release_create_session(&self) -> Arc<Notify> {
        Arc::clone(&self.release_create_session)
    }
}

#[async_trait]
impl AgentRuntimePort for PausedSessionRuntime {
    async fn create_session(
        &self,
        backend: &AgentBackendRegistration,
        conversation_id: Uuid,
    ) -> AgentRuntimeResult<RuntimeSessionId> {
        self.entered_create_session.notify_one();
        self.release_create_session.notified().await;
        self.inner.create_session(backend, conversation_id).await
    }

    async fn teardown_session(
        &self,
        backend: &AgentBackendRegistration,
        runtime_session_id: &RuntimeSessionId,
    ) -> AgentRuntimeResult<()> {
        self.inner
            .teardown_session(backend, runtime_session_id)
            .await
    }

    async fn execute_turn(
        &self,
        backend: &AgentBackendRegistration,
        runtime_session_id: &RuntimeSessionId,
        request: &TurnExecutionRequest,
    ) -> AgentRuntimeResult<TurnExecutionResult> {
        self.inner
            .execute_turn(backend, runtime_session_id, request)
            .await
    }
}

/// Races a second turn against the first while the first is paused in
/// `create_session`.
///
/// The first turn runs on a paused runtime and is released only after the
/// second turn has completed. Both outcomes are returned in request order.
///
/// # Parameters
///
/// - `context`: The shared orchestration test context.
/// - `requests`: The first turn request (paused runtime) and second request
///   (default runtime), in that order.
///
/// # Returns
///
/// The first and second turn outcomes after the first turn is released.
///
/// # Errors
///
/// Returns an error if either service cannot be built, the first call does
/// not reach session creation, or the first task cannot be joined.
pub async fn race_paused_session_creation(
    context: &OrchestrationContext,
    [first_request, second_request]: [ExecuteAgentTurnRequest; 2],
) -> Result<[Result<ExecuteAgentTurnResponse, AgentTurnOrchestrationError>; 2], BoxError> {
    let paused_runtime = Arc::new(PausedSessionRuntime::new(context.runtime.clone()));
    let entered_create_session = paused_runtime.entered_create_session();
    let release_create_session = paused_runtime.release_create_session();
    let first_service = orchestrator_with_runtime(context, Arc::clone(&paused_runtime))?;
    let second_service = orchestrator_with_runtime(context, context.runtime.clone())?;
    let first_ctx = context.ctx.clone();
    let mut first_task =
        tokio::spawn(async move { first_service.execute_turn(&first_ctx, first_request).await });
    wait_for_session_creation(
        &entered_create_session,
        &release_create_session,
        &mut first_task,
    )
    .await?;
    let second_result = second_service
        .execute_turn(&context.ctx, second_request)
        .await;
    release_create_session.notify_one();
    let first_result = first_task.await.map_err(|err| Box::new(err) as BoxError)?;
    Ok([first_result, second_result])
}

/// Waits until the first call enters the paused `create_session` method.
///
/// The wait also watches the first task so an early error is reported instead
/// of blocking until the deadline, and aborts the task after releasing the
/// barrier if the deadline expires.
///
/// # Parameters
///
/// - `entered_create_session`: Notification fired when session creation starts.
/// - `release_create_session`: Notification that unblocks a paused session.
/// - `first_task`: The spawned first `execute_turn` call.
///
/// # Returns
///
/// `Ok(())` once the first call is paused inside session creation.
///
/// # Errors
///
/// Returns the first call's error if it finishes before session creation, or a
/// timeout error if the entry deadline expires.
pub async fn wait_for_session_creation<T, E>(
    entered_create_session: &Notify,
    release_create_session: &Notify,
    first_task: &mut JoinHandle<Result<T, E>>,
) -> Result<(), BoxError>
where
    E: std::error::Error + Send + Sync + 'static,
{
    wait_for_session_creation_with_timeout(
        entered_create_session,
        release_create_session,
        first_task,
        ENTRY_TIMEOUT,
    )
    .await
}

async fn wait_for_session_creation_with_timeout<T, E>(
    entered_create_session: &Notify,
    release_create_session: &Notify,
    first_task: &mut JoinHandle<Result<T, E>>,
    timeout: Duration,
) -> Result<(), BoxError>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let entered = tokio::select! {
        () = entered_create_session.notified() => true,
        joined = &mut *first_task => {
            release_create_session.notify_one();
            return Err(early_completion_error(joined));
        }
        () = sleep(timeout) => false,
    };
    if !entered {
        release_create_session.notify_one();
        first_task.abort();
        if let Err(error) = first_task.await {
            tracing::debug!(%error, "first execute_turn task ended after abort");
        }
        return Err(Box::new(io::Error::other(
            "timed out waiting for first execute_turn call to start session creation",
        )));
    }
    Ok(())
}

fn early_completion_error<T, E>(joined: Result<Result<T, E>, tokio::task::JoinError>) -> BoxError
where
    E: std::error::Error + Send + Sync + 'static,
{
    match joined {
        Ok(Ok(_)) => Box::new(io::Error::other(
            "first execute_turn completed before runtime session creation",
        )),
        Ok(Err(error)) => Box::new(error),
        Err(error) => Box::new(error),
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests for the session-creation wait helper error branches.

    use super::wait_for_session_creation_with_timeout;
    use std::io;
    use std::time::Duration;
    use tokio::sync::Notify;

    const WAIT_TIMEOUT: Duration = Duration::from_secs(5);
    const RELEASE_TIMEOUT: Duration = Duration::from_millis(100);

    #[tokio::test]
    async fn early_success_returns_error_and_releases_barrier() {
        let entered = Notify::new();
        let release = Notify::new();
        let mut task = tokio::spawn(async { Ok::<(), io::Error>(()) });
        let error =
            wait_for_session_creation_with_timeout(&entered, &release, &mut task, WAIT_TIMEOUT)
                .await
                .expect_err("early completion should return an error");
        assert!(
            error
                .to_string()
                .contains("completed before runtime session creation"),
            "early success should explain that the first task completed: {error}"
        );
        let released = tokio::time::timeout(RELEASE_TIMEOUT, release.notified());
        assert!(
            released.await.is_ok(),
            "early completion should release the paused runtime"
        );
    }

    #[tokio::test]
    async fn early_error_is_propagated_and_releases_barrier() {
        let entered = Notify::new();
        let release = Notify::new();
        let mut task =
            tokio::spawn(async { Err::<(), _>(io::Error::other("session creation failed")) });
        let error =
            wait_for_session_creation_with_timeout(&entered, &release, &mut task, WAIT_TIMEOUT)
                .await
                .expect_err("an early task error should return an error");
        assert!(
            error.to_string().contains("session creation failed"),
            "early failure should preserve the task error: {error}"
        );
        let released = tokio::time::timeout(RELEASE_TIMEOUT, release.notified());
        assert!(
            released.await.is_ok(),
            "an early task error should release the paused runtime"
        );
    }

    #[tokio::test]
    async fn timeout_releases_and_aborts_task() {
        let entered = Notify::new();
        let release = Notify::new();
        let mut task = tokio::spawn(std::future::pending::<Result<(), io::Error>>());
        let error = wait_for_session_creation_with_timeout(
            &entered,
            &release,
            &mut task,
            Duration::from_millis(20),
        )
        .await
        .expect_err("timing out should return an error");
        assert!(
            error.to_string().contains("timed out waiting"),
            "timeout should explain the missing session creation: {error}"
        );
        let released = tokio::time::timeout(RELEASE_TIMEOUT, release.notified());
        assert!(
            released.await.is_ok(),
            "timeout should release the paused runtime"
        );
        assert!(
            task.is_finished(),
            "timeout should abort and await the first task"
        );
    }
}
