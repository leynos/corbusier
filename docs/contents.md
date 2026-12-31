# Documentation contents

This index lists the long-lived project documentation for Corbusier. Use it as
the first stop when choosing which document to read or update.

## Index

- [Documentation contents](contents.md) identifies the documentation set and
  keeps navigation stable as files are added, renamed, or removed.
- [Repository layout](repository-layout.md) explains the purpose and ownership
  boundaries of the major paths in the repository.
- [Documentation style guide](documentation-style-guide.md) defines the
  spelling, Markdown, diagram, roadmap, RFC, and ADR conventions used by this
  project.
- [Users' guide](users-guide.md) explains user-facing Corbusier behaviour and
  runtime expectations.
- [Developers' guide](developers-guide.md) explains maintainer workflows,
  quality gates, local services, and implementation conventions.
- [Task preview guide](../frontend-pwa/README.md) covers frontend setup,
  gateway selection, and browser tests.
- [Roadmap](roadmap.md) tracks planned delivery work, dependencies, and
  acceptance criteria.

## Architecture and design

- [Corbusier design](corbusier-design.md) is the primary system design document
  for the orchestration platform.
- [Corbusier API design](corbusier-api-design.md) describes the HTTP API,
  contracts, and integration surface.
- [Local Kubernetes preview design](local-k8s-preview-design.md) describes the
  local preview environment for development and validation.
- [Podbot conformance design for agents, MCP wires, and hooks](podbot-conformance-design-for-agents-mcp-wires-and-hooks.md)
  records the interoperability contract with Podbot.
- [Podbot migration review checklist](podbot-migration-review-checklist.md)
  supports review of migration work against the Podbot contract.

## Decision records

- [ADR 001: Runtime boundary between Corbusier and Podbot](adrs/adr-0001-runtime-boundary-between-corbusier-and-podbot.md)
  records ownership of runtime responsibilities.
- [ADR 002: Workspace runtime model and source policy](adrs/adr-0002-workspace-runtime-model-and-source-policy.md)
  records workspace source and execution policy.
- [ADR 003: MCP wire model and tool plane ownership](adrs/adr-0003-mcp-wire-model-and-tool-plane-ownership.md)
  records MCP transport and tool-plane boundaries.
- [ADR 004: Canonical MCP source taxonomy and legacy transport migration](adrs/adr-0004-canonical-mcp-source-taxonomy-and-legacy-transport-migration.md)
  records source taxonomy and migration handling.
- [ADR 005: Hook execution contract and control channel semantics](adrs/adr-0005-hook-execution-contract-and-control-channel-semantics.md)
  records hook control-channel behaviour.
- [ADR 006: Durable runtime state and audit model](adrs/adr-0006-durable-runtime-state-and-audit-model.md)
  records persistence and audit expectations.
- [ADR 007: Prompt, skill, and bundle document model](adrs/adr-0007-prompt-skill-and-bundle-document-model.md)
  records document model ownership.
- [ADR 008: Prompt validation semantics and capability dispositions](adrs/adr-0008-prompt-validation-semantics-and-capability-dispositions.md)
  records validation and capability-disposition behaviour.
- [ADR 009: Security and privilege boundary defaults](adrs/adr-0009-security-and-privilege-boundary-defaults.md)
  records default security boundaries.
- [ADR 010: Migration and coexistence strategy](adrs/adr-0010-migration-and-coexistence-strategy.md)
  records migration and coexistence policy.
- [ADR 011: Corbusier and Frankie review adapter role segregation](adrs/adr-0011-corbusier-frankie-review-adapter-role-segregation.md)
  records adapter responsibility boundaries.
- [ADR 012: Rust build standard](adrs/adr-0012-rust-build-standard.md) records
  the development build flags and release-build boundary.
- [ADR 013: Frontend linting strategy](adrs/adr-0013-frontend-linting-strategy.md)
  records frontend lint tools, selected rules, and the narrow plugin conflict.

## Guides and reference material

- [Complexity antipatterns and refactoring strategies](complexity-antipatterns-and-refactoring-strategies.md)
  describes maintainability risks and refactoring responses.
- [Dependency policy exception: Actix v2a](dependency-policy-exception-actix-v2a.md)
  records the documented dependency-policy exception.
- [h2 advisory exception](dependency-policy-exception-h2-empty-data-frames.md)
  records the audited suppression of RUSTSEC-2026-0258. records the time-bound
  suppression of GHSA-vfj7-8cjw-p6xm.
- [Ortho config users' guide](ortho-config-users-guide.md) documents Ortho
  configuration usage.
- [pgtestkit users' guide](pgtestkit-users-guide.md) explains the embedded
  PostgreSQL test harness and local setup constraints.
- [pgtestkit v0.9.0 migration guide](pgtestkit-v0-9-0-migration-guide.md)
  records the upgrade from v0.8.0 to v0.9.0.
- [pgtestkit v0.9.0 documentation provenance](pgtestkit-v0-9-0-provenance.md)
  records the pinned upstream revision and vendoring tool revision.
- [pgtestkit v0.9.0 adoption](postmortems/pgtestkit-v0-9-0-adoption.md)
  records the harness migration evidence, measurements, and upstream findings.
- [Reliable testing in Rust via dependency injection](reliable-testing-in-rust-via-dependency-injection.md)
  describes testability patterns for Rust code.
- [Roadmap writing guide](roadmap-writing-guide.md) documents roadmap structure
  and task-writing conventions.
- [rstest-bdd users' guide](rstest-bdd-users-guide.md) documents behavioural
  testing conventions.
- [Rust doctest DRY guide](rust-doctest-dry-guide.md) explains doctest reuse
  patterns.
- [Rust testing with rstest fixtures](rust-testing-with-rstest-fixtures.md)
  documents fixture-based testing practices.
- [Scripting standards](scripting-standards.md) defines conventions for project
  scripts.
- [Whitaker users' guide](whitaker-users-guide.md) explains local Whitaker
  linting setup and usage.

## Planning directories

- [Execution plans](execplans/) contains living implementation plans for
  non-trivial changes.
- [Requests for Comments](rfcs/) contains proposed technical changes that need
  review before acceptance.
