//! Port contracts for MCP server lifecycle orchestration.

mod catalog;
mod governance;
mod host;
mod log_store;
mod repository;

pub use catalog::{ToolCatalogError, ToolCatalogRepository, ToolCatalogResult};
pub use governance::{
    CompletedToolCall, PostToolCallArgs, ToolCallObservation, ToolExecutionGovernance,
    ToolGovernanceError, ToolGovernanceResult, ToolObservationArgs,
};
pub use host::{
    McpServerHost, McpServerHostError, McpServerHostResult, StartHostResult, ToolCallHostResult,
};
pub use log_store::{
    StoreLogRequest, SweepContext, ToolLogStore, ToolLogStoreError, ToolLogStoreResult,
};
pub use repository::{
    McpServerRegistryError, McpServerRegistryRepository, McpServerRegistryResult,
};

#[cfg(test)]
pub(crate) use catalog::MockToolCatalogRepository;
#[cfg(test)]
pub(crate) use log_store::MockToolLogStore;
