//! Regression tests for tenant-scoped in-memory host state.

use super::InMemoryMcpServerHost;
use crate::context::{CorrelationId, RequestContext, SessionId, TenantId, UserId};
use crate::tool_registry::{
    domain::{McpServerName, McpServerRegistration, McpTransport, ToolCallRequest},
    ports::McpServerHost,
};
use mockable::DefaultClock;
use serde_json::json;

fn request_context() -> RequestContext {
    RequestContext::new(
        TenantId::new(),
        CorrelationId::new(),
        UserId::new(),
        SessionId::new(),
    )
}

fn server(name: &str) -> McpServerRegistration {
    McpServerRegistration::new(
        McpServerName::new(name).expect("server name should be valid"),
        McpTransport::stdio("mcp-server").expect("transport should be valid"),
        &DefaultClock,
    )
}

#[tokio::test]
async fn same_named_servers_keep_tool_results_in_their_tenant_scope() {
    let host = InMemoryMcpServerHost::new();
    let tenant_a = request_context();
    let tenant_b = request_context();
    let server_a = server("workspace_tools");
    let server_b = server("workspace_tools");
    let tool = ToolCallRequest::new("read_file", json!({}), &DefaultClock);

    host.start(&tenant_a, &server_a)
        .await
        .expect("tenant A server should start");
    host.start(&tenant_b, &server_b)
        .await
        .expect("tenant B server should start");
    host.start(&tenant_a, &server_b)
        .await
        .expect("second same-named tenant A server should start");
    host.set_tool_call_result(
        &tenant_a,
        server_a.id(),
        "read_file",
        json!({"tenant": "a"}),
    )
    .expect("tenant A result should be configured");
    host.set_tool_call_result(
        &tenant_a,
        server_b.id(),
        "read_file",
        json!({"tenant": "a", "server": "b"}),
    )
    .expect("second tenant A server result should be configured");
    host.set_tool_call_result(
        &tenant_b,
        server_a.id(),
        "read_file",
        json!({"tenant": "b"}),
    )
    .expect("tenant B result for the shared server identity should be configured");
    host.set_tool_call_stderr(
        &tenant_a,
        server_a.id(),
        "read_file",
        bytes::Bytes::from("tenant A server A"),
    )
    .expect("tenant A server A stderr should be configured");
    host.set_tool_call_stderr(
        &tenant_a,
        server_b.id(),
        "read_file",
        bytes::Bytes::from("tenant A server B"),
    )
    .expect("tenant A server B stderr should be configured");
    host.set_tool_call_stderr(
        &tenant_b,
        server_a.id(),
        "read_file",
        bytes::Bytes::from("tenant B server A"),
    )
    .expect("tenant B server A stderr should be configured");

    let result_a = host
        .call_tool(&tenant_a, &server_a, &tool)
        .await
        .expect("tenant A tool call should succeed");
    let result_b = host
        .call_tool(&tenant_b, &server_a, &tool)
        .await
        .expect("tenant B tool call should succeed");
    let result_a_second_server = host
        .call_tool(&tenant_a, &server_b, &tool)
        .await
        .expect("second same-named tenant A tool call should succeed");

    assert_eq!(
        result_a.content,
        json!({"tenant": "a"}),
        "same-named server in tenant A must retain its own configured result"
    );
    assert_eq!(
        result_a_second_server.content,
        json!({"tenant": "a", "server": "b"}),
        "same-named servers in one tenant must retain separate results"
    );
    assert_eq!(
        result_b.content,
        json!({"tenant": "b"}),
        "the same server identity must retain separate results across tenants"
    );
    assert_eq!(
        result_a.stderr_output,
        Some(bytes::Bytes::from("tenant A server A")),
        "tenant A server A must retain its configured stderr"
    );
    assert_eq!(
        result_a_second_server.stderr_output,
        Some(bytes::Bytes::from("tenant A server B")),
        "same-named servers in one tenant must retain separate stderr"
    );
    assert_eq!(
        result_b.stderr_output,
        Some(bytes::Bytes::from("tenant B server A")),
        "the same server identity must retain separate stderr across tenants"
    );
    assert_eq!(
        host.tool_call_count(&tenant_a, server_a.id(), "read_file")
            .expect("tenant A server A count should be available"),
        1,
        "tenant A server A call count should be isolated"
    );
    assert_eq!(
        host.tool_call_count(&tenant_a, server_b.id(), "read_file")
            .expect("tenant A server B count should be available"),
        1,
        "tenant A server B call count should be isolated"
    );
    assert_eq!(
        host.tool_call_count(&tenant_b, server_a.id(), "read_file")
            .expect("tenant B server A count should be available"),
        1,
        "tenant B server A call count should be isolated"
    );
}
