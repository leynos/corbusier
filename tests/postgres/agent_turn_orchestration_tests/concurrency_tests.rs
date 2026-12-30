//! Concurrency behaviour tests for orchestrated agent turns against `PostgreSQL`.

use std::time::Duration as StdDuration;

use corbusier::agent_backend::{
    domain::{BackendId, TurnExecutionRequest, TurnSession},
    ports::TurnSessionRepositoryError,
    services::{AgentTurnOrchestrationError, ExecuteAgentTurnRequest},
};
use rstest::rstest;
use uuid::Uuid;

use super::common::{
    OrchestrationContext, context, ensure_conversation_exists, queue_turn_responses,
    register_backend, single_active_session,
};
use super::paused_runtime::race_paused_session_creation;
use crate::postgres::helpers::BoxError;

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn postgres_serializes_concurrent_calls_for_same_session_key(
    #[future] context: Result<OrchestrationContext, BoxError>,
) -> Result<(), BoxError> {
    let ctx = context.await?;
    let backend_id = register_backend(&ctx, "claude_code_sdk").await?;
    let conversation_id = Uuid::new_v4();
    ensure_conversation_exists(&ctx, conversation_id).await?;
    queue_turn_responses(&ctx, &["first", "second"])?;

    // Give the other future a chance to enter the runtime if locking regresses.
    for _ in 0..2 {
        ctx.runtime
            .queue_execute_delay(StdDuration::from_millis(100))
            .map_err(|err| Box::new(err) as BoxError)?;
    }

    let first_request = ExecuteAgentTurnRequest::new(
        backend_id,
        TurnExecutionRequest::new(conversation_id, "1", Vec::new()),
    );
    let second_request = ExecuteAgentTurnRequest::new(
        backend_id,
        TurnExecutionRequest::new(conversation_id, "2", Vec::new()),
    );

    let (first_result, second_result) = tokio::join!(
        ctx.service.execute_turn(&ctx.ctx, first_request),
        ctx.service.execute_turn(&ctx.ctx, second_request)
    );

    let first_response = first_result.map_err(|err| Box::new(err) as BoxError)?;
    let second_response = second_result.map_err(|err| Box::new(err) as BoxError)?;
    assert_eq!(first_response.session_id(), second_response.session_id());
    let reused_count = [
        first_response.reused_session(),
        second_response.reused_session(),
    ]
    .into_iter()
    .filter(|is_reused| *is_reused)
    .count();
    assert_eq!(
        reused_count, 1,
        "expected exactly one concurrent call to reuse the created session"
    );

    let created_sessions = ctx
        .runtime
        .created_session_ids()
        .map_err(|err| Box::new(err) as BoxError)?;
    assert_eq!(created_sessions.len(), 1);

    let active_session = single_active_session(&ctx, backend_id, conversation_id)?;
    assert_eq!(active_session.turn_count(), 2, "both turns must complete");
    let records = ctx
        .runtime
        .execution_records()
        .map_err(|err| Box::new(err) as BoxError)?;
    let [first, second] = records.as_slice() else {
        return Err(std::io::Error::other("expected exactly two runtime executions").into());
    };
    for record in [first, second] {
        assert_eq!(
            &record.runtime_session_id,
            active_session.runtime_session_handle(),
            "both executions must belong to the reused session"
        );
        assert!(
            record.started_at < record.completed_at,
            "each turn must span a non-empty interval"
        );
    }
    assert!(
        first.completed_at <= second.started_at || second.completed_at <= first.started_at,
        "runtime executions for the same session must not overlap"
    );
    Ok(())
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_execute_turn_creates_single_active_session(
    #[future] context: Result<OrchestrationContext, BoxError>,
) -> Result<(), BoxError> {
    let ctx = context.await?;
    let backend_id = register_backend(&ctx, "concurrent_test_backend").await?;
    let conversation_id = Uuid::new_v4();
    ensure_conversation_exists(&ctx, conversation_id).await?;
    queue_turn_responses(&ctx, &["response-a", "response-b"])?;

    let first_request = ExecuteAgentTurnRequest::new(
        backend_id,
        TurnExecutionRequest::new(conversation_id, "first turn", Vec::new()),
    );
    let second_request = ExecuteAgentTurnRequest::new(
        backend_id,
        TurnExecutionRequest::new(conversation_id, "second turn", Vec::new()),
    );
    let results = race_paused_session_creation(&ctx, [first_request, second_request]).await?;
    let success_count = results.iter().filter(|result| result.is_ok()).count();
    assert_eq!(
        success_count, 1,
        "expected exactly one concurrent execute_turn call to win the reservation race"
    );
    let conflict_count = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                Err(AgentTurnOrchestrationError::SessionRepository(
                    TurnSessionRepositoryError::ActiveSessionConflict { .. }
                ))
            )
        })
        .count();
    assert_eq!(
        conflict_count, 1,
        "expected exactly one concurrent execute_turn call to fail with an active-session conflict"
    );
    let winning_response = results
        .iter()
        .find_map(|result| result.as_ref().ok())
        .ok_or_else(|| Box::new(std::io::Error::other("expected a successful turn")) as BoxError)?;
    let active_session = single_active_session(&ctx, backend_id, conversation_id)?;
    assert_eq!(
        active_session.id(),
        winning_response.session_id(),
        "Active session ID should match the successful turn session"
    );

    Ok(())
}

#[rstest]
#[tokio::test(flavor = "multi_thread")]
async fn postgres_serializes_concurrent_calls_with_different_backends_same_conversation(
    #[future] context: Result<OrchestrationContext, BoxError>,
) -> Result<(), BoxError> {
    let ctx = context.await?;
    let backend_1 = register_backend(&ctx, "backend_alpha").await?;
    let backend_2 = register_backend(&ctx, "backend_beta").await?;
    let conversation_id = Uuid::new_v4();
    ensure_conversation_exists(&ctx, conversation_id).await?;
    queue_turn_responses(&ctx, &["turn_1", "turn_2"])?;
    ctx.runtime
        .queue_execute_delay(StdDuration::from_millis(100))
        .map_err(|err| Box::new(err) as BoxError)?;
    ctx.runtime
        .queue_execute_delay(StdDuration::from_millis(100))
        .map_err(|err| Box::new(err) as BoxError)?;

    let request_1 = ExecuteAgentTurnRequest::new(
        backend_1,
        TurnExecutionRequest::new(conversation_id, "req_1", Vec::new()),
    );
    let request_2 = ExecuteAgentTurnRequest::new(
        backend_2,
        TurnExecutionRequest::new(conversation_id, "req_2", Vec::new()),
    );

    let (result_1, result_2) = tokio::join!(
        ctx.service.execute_turn(&ctx.ctx, request_1),
        ctx.service.execute_turn(&ctx.ctx, request_2)
    );

    let response_1 = result_1.map_err(|err| Box::new(err) as BoxError)?;
    let response_2 = result_2.map_err(|err| Box::new(err) as BoxError)?;

    assert_ne!(
        response_1.session_id(),
        response_2.session_id(),
        "different backends should create different sessions"
    );

    let created_sessions = ctx
        .runtime
        .created_session_ids()
        .map_err(|err| Box::new(err) as BoxError)?;
    assert_eq!(
        created_sessions.len(),
        2,
        "expected 2 runtime sessions (one per backend)"
    );

    assert_distinct_backend_sessions(&ctx, backend_1, backend_2, conversation_id)?;

    let execution_records = ctx
        .runtime
        .execution_records()
        .map_err(|err| Box::new(err) as BoxError)?;
    let first_record = execution_records
        .iter()
        .find(|record| record.backend_id == backend_1)
        .expect("Expected runtime execution record for backend_1");
    let second_record = execution_records
        .iter()
        .find(|record| record.backend_id == backend_2)
        .expect("Expected runtime execution record for backend_2");
    assert!(
        first_record.completed_at <= second_record.started_at
            || second_record.completed_at <= first_record.started_at,
        "expected different backends sharing a conversation to execute without overlap under conversation-scoped execution locks"
    );

    Ok(())
}

fn assert_distinct_backend_sessions(
    context: &OrchestrationContext,
    backend_1: BackendId,
    backend_2: BackendId,
    conversation_id: Uuid,
) -> Result<(), BoxError> {
    let all_sessions = context
        .session_repository
        .all_sessions()
        .map_err(|err| Box::new(err) as BoxError)?;
    let conversation_sessions: Vec<_> = all_sessions
        .into_iter()
        .filter(|session| session.conversation_id() == conversation_id)
        .collect();
    let session_count = conversation_sessions.len();
    if session_count != 2 {
        return Err(Box::new(std::io::Error::other(format!(
            "expected 2 sessions for the conversation (one per backend), found {session_count}"
        ))) as BoxError);
    }

    let backend_ids: std::collections::HashSet<_> = conversation_sessions
        .iter()
        .map(TurnSession::backend_id)
        .collect();
    let backend_count = backend_ids.len();
    if backend_count != 2 {
        return Err(Box::new(std::io::Error::other(format!(
            "expected sessions for 2 distinct backends, found {backend_count}"
        ))) as BoxError);
    }
    if !backend_ids.contains(&backend_1) {
        return Err(Box::new(std::io::Error::other("expected session for backend_1")) as BoxError);
    }
    if !backend_ids.contains(&backend_2) {
        return Err(Box::new(std::io::Error::other("expected session for backend_2")) as BoxError);
    }
    Ok(())
}
