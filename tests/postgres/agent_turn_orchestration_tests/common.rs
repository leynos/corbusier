//! Shared fixtures and helpers for orchestration integration tests.

use std::sync::Arc;

use chrono::Duration;
use corbusier::agent_backend::{
    adapters::{
        memory::{InMemoryAgentRuntime, InMemoryToolRouter},
        postgres::{BackendPgPool, PostgresBackendRegistry, PostgresTurnSessionRepository},
    },
    domain::{BackendId, TurnExecutionResult, TurnSession, TurnSessionStatus},
    ports::AgentRuntimePort,
    services::{
        AgentTurnOrchestratorConfig, AgentTurnOrchestratorPorts, AgentTurnOrchestratorService,
        BackendRegistryService, RegisterBackendRequest,
    },
};
use corbusier::context::{CorrelationId, RequestContext, SessionId, TenantId, UserId};
use corbusier::message::domain::ConversationId;
use diesel::PgConnection;
use diesel::r2d2::ConnectionManager;
use mockable::DefaultClock;
use rstest::fixture;
use uuid::Uuid;

use crate::postgres::cluster::TemporaryDatabase;
use crate::postgres::helpers::{
    BoxError, PostgresCluster, TEMPLATE_DB, ensure_template, insert_conversation, postgres_cluster,
    temporary_database_from_template,
};

pub type TestOrchestrator = AgentTurnOrchestratorService<
    PostgresBackendRegistry,
    PostgresTurnSessionRepository,
    InMemoryAgentRuntime,
    InMemoryToolRouter,
    DefaultClock,
>;

pub type TestRegistryService = BackendRegistryService<PostgresBackendRegistry, DefaultClock>;

pub struct OrchestrationContext {
    pub cluster: PostgresCluster,
    pub ctx: RequestContext,
    pub backend_registry: Arc<PostgresBackendRegistry>,
    pub service: TestOrchestrator,
    pub registry_service: TestRegistryService,
    pub session_repository: Arc<PostgresTurnSessionRepository>,
    pub runtime: Arc<InMemoryAgentRuntime>,
    pub router: Arc<InMemoryToolRouter>,
    pub clock: Arc<DefaultClock>,
    pub temp_db: TemporaryDatabase,
}

async fn setup_context(cluster: PostgresCluster) -> Result<OrchestrationContext, BoxError> {
    let db = temporary_database_from_template(
        cluster,
        &format!("turn_orch_{}", Uuid::new_v4()),
        TEMPLATE_DB,
    )
    .await?;
    let manager = ConnectionManager::<PgConnection>::new(db.url().to_owned());
    let pool: BackendPgPool = diesel::r2d2::Pool::builder()
        .max_size(5)
        .build(manager)
        .map_err(|err| Box::new(err) as BoxError)?;

    let backend_registry = Arc::new(PostgresBackendRegistry::new(pool.clone()));
    let session_repository = Arc::new(PostgresTurnSessionRepository::new(pool));
    let runtime = Arc::new(InMemoryAgentRuntime::new());
    let router = Arc::new(InMemoryToolRouter::new());
    let clock = Arc::new(DefaultClock);
    let config = AgentTurnOrchestratorConfig::new(Duration::minutes(5))
        .map_err(|err| Box::new(err) as BoxError)?;

    let service = AgentTurnOrchestratorService::with_config(
        AgentTurnOrchestratorPorts {
            backend_registry: backend_registry.clone(),
            turn_sessions: session_repository.clone(),
            runtime: runtime.clone(),
            tool_router: router.clone(),
            clock: clock.clone(),
        },
        config,
    );

    let registry_service = BackendRegistryService::new(backend_registry.clone(), clock.clone());

    Ok(OrchestrationContext {
        cluster,
        ctx: RequestContext::new(
            TenantId::new(),
            CorrelationId::new(),
            UserId::new(),
            SessionId::new(),
        ),
        backend_registry,
        service,
        registry_service,
        session_repository,
        runtime,
        router,
        clock,
        temp_db: db,
    })
}

pub async fn ensure_conversation_exists(
    context: &OrchestrationContext,
    conversation_id: Uuid,
) -> Result<(), BoxError> {
    insert_conversation(
        context.cluster,
        context.temp_db.name(),
        ConversationId::from_uuid(conversation_id),
        &context.ctx,
    )
    .await
}

pub async fn register_backend(
    context: &OrchestrationContext,
    name: &str,
) -> Result<BackendId, BoxError> {
    let backend = context
        .registry_service
        .register(
            &context.ctx,
            RegisterBackendRequest::new(name, name, "1.0.0", "test-provider")
                .with_capabilities(true, true),
        )
        .await
        .map_err(|err| Box::new(err) as BoxError)?;
    Ok(backend.id())
}

pub fn other_tenant_context(ctx: &RequestContext) -> RequestContext {
    RequestContext::new(
        TenantId::new(),
        ctx.correlation_id(),
        ctx.user_id(),
        ctx.session_id(),
    )
}

/// Builds an orchestrator service that uses the supplied runtime.
///
/// # Parameters
///
/// - `context`: The shared orchestration test context.
/// - `runtime`: The runtime the orchestrator should exercise.
///
/// # Returns
///
/// An orchestrator service wired to the context's repositories and clock.
///
/// # Errors
///
/// Returns an error if the fixed test session TTL is rejected.
pub fn orchestrator_with_runtime<RT>(
    context: &OrchestrationContext,
    runtime: Arc<RT>,
) -> Result<
    AgentTurnOrchestratorService<
        PostgresBackendRegistry,
        PostgresTurnSessionRepository,
        RT,
        InMemoryToolRouter,
        DefaultClock,
    >,
    BoxError,
>
where
    RT: AgentRuntimePort,
{
    let config = AgentTurnOrchestratorConfig::new(Duration::minutes(5))
        .map_err(|err| Box::new(err) as BoxError)?;
    Ok(AgentTurnOrchestratorService::with_config(
        AgentTurnOrchestratorPorts {
            backend_registry: context.backend_registry.clone(),
            turn_sessions: context.session_repository.clone(),
            runtime,
            tool_router: context.router.clone(),
            clock: context.clock.clone(),
        },
        config,
    ))
}

/// Queues turn results for the in-memory runtime to return in order.
///
/// # Parameters
///
/// - `context`: The shared orchestration test context.
/// - `responses`: The assistant response strings to queue.
///
/// # Returns
///
/// `Ok(())` once every response is queued.
///
/// # Errors
///
/// Returns an error if the runtime rejects a queued response.
pub fn queue_turn_responses(
    context: &OrchestrationContext,
    responses: &[&str],
) -> Result<(), BoxError> {
    responses.iter().try_for_each(|response| {
        context
            .runtime
            .queue_turn_result(TurnExecutionResult::new(*response, Vec::new()))
            .map_err(|err| Box::new(err) as BoxError)
    })
}

/// Returns the active sessions for a backend and conversation slot.
///
/// # Parameters
///
/// - `context`: The shared orchestration test context.
/// - `backend_id`: The backend slot to match.
/// - `conversation_id`: The conversation slot to match.
///
/// # Returns
///
/// The active sessions matching the slot.
///
/// # Errors
///
/// Returns an error if the session repository cannot be queried.
pub fn active_sessions_for_slot(
    context: &OrchestrationContext,
    backend_id: BackendId,
    conversation_id: Uuid,
) -> Result<Vec<TurnSession>, BoxError> {
    Ok(context
        .session_repository
        .all_sessions()
        .map_err(|err| Box::new(err) as BoxError)?
        .into_iter()
        .filter(|session| {
            session.backend_id() == backend_id
                && session.conversation_id() == conversation_id
                && session.status() == TurnSessionStatus::Active
        })
        .collect())
}

/// Returns the only active session for a backend and conversation slot.
///
/// # Parameters
///
/// - `context`: The shared orchestration test context.
/// - `backend_id`: The backend slot to match.
/// - `conversation_id`: The conversation slot to match.
///
/// # Returns
///
/// The single active session matching the slot.
///
/// # Errors
///
/// Returns an error if the session repository cannot be queried or the slot
/// does not contain exactly one active session.
pub fn single_active_session(
    context: &OrchestrationContext,
    backend_id: BackendId,
    conversation_id: Uuid,
) -> Result<TurnSession, BoxError> {
    let mut sessions = active_sessions_for_slot(context, backend_id, conversation_id)?;
    let session_count = sessions.len();
    if session_count != 1 {
        return Err(Box::new(std::io::Error::other(format!(
            "expected exactly one active session row for the slot, found {session_count}"
        ))) as BoxError);
    }
    sessions
        .pop()
        .ok_or_else(|| Box::new(std::io::Error::other("expected one active session")) as BoxError)
}

#[fixture]
pub async fn context(
    postgres_cluster: Result<PostgresCluster, BoxError>,
) -> Result<OrchestrationContext, BoxError> {
    let cluster = postgres_cluster?;
    ensure_template(cluster).await?;
    setup_context(cluster).await
}
