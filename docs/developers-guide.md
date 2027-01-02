# Developer's Guide

This guide collects the main documents for contributors working on Whitaker.

Start here:

- [Whitaker user's guide](whitaker-users-guide.md) for installation and
  consumer-facing configuration
- [User's guide](users-guide.md) for the broader Corbusier project context
- [Documentation style guide](documentation-style-guide.md) for Markdown
  conventions used in this repository
- [Roadmap](roadmap.md) for current delivery sequencing and scope

For architecture and implementation details, read the relevant ADRs and
execplans under [`docs/`](.).

## Tooling

## Maintainer requirements

This section records internal development requirements that contributors must
apply when changing Corbusier. The canonical agent instructions remain in
[`AGENTS.md`](../AGENTS.md); this guide summarizes the requirements that affect
day-to-day implementation choices.

The following sections intentionally mirror the development rules added to
`AGENTS.md`:

- Internal tooling and build gates are documented in
  [quality gates](#quality-gates), [additional tools](#additional-tools), and
  [dependency audit](#dependency-audit).
- Dependency-management requirements are documented in
  [dependency management](#dependency-management).
- Error-handling expectations are documented in
  [error handling](#error-handling).
- Observability and instrumentation rules are documented in
  [observability](#observability).
- Abstraction, port, and helper policy is documented in
  [abstractions, ports, and helpers](#abstractions-ports-and-helpers).

### Quality gates

Run the repository gates before committing code changes:

```sh
make check-fmt
make lint
make test
```

`make check-fmt` validates Rust formatting, `make lint` runs the workflow
contracts, `make interrogate` (Python docstring coverage over `scripts` and
`tests`; it needs `uv`), documentation generation, Clippy, Whitaker, the
spelling policy, `yamllint --strict` over every Git-tracked YAML file, and
`actionlint`, with warnings denied, and `make test` runs the workspace test
suite through nextest.

Cognitive complexity is not gated by Clippy. Clippy's `cognitive_complexity`
scores code after macro expansion, so it counts branching a macro generated,
and neither `Cargo.toml` nor `clippy.toml` enables it. Whitaker's experimental
`macro_aware_cognitive_complexity` gates it at `max_complexity = 9`,
CodeScene's ceiling. `dylint.toml` opts in with
`experimental = ["macro_aware_cognitive_complexity"]` in its `[whitaker]`
table. Fix a finding by extracting named helpers, never by raising the
threshold. A Whitaker suite installed before the lint existed (v0.2.12 or
earlier) does not register it and silently leaves the gate inactive, so rerun
`whitaker-installer` to refresh the suite after updating a checkout.

Documentation changes should also run:

```sh
make markdownlint
make nixie
```

The YAML linters need yamllint 1.38.0, actionlint 1.7.12 and shellcheck 0.11.0,
the versions CI installs through the shared `install-yaml-lint` action. Run the
targets from the repository root: yamllint resolves `.yamllint.yml`, which
extends the estate base `.yamllint-estate.yml` (copied verbatim, never edited
here), against the working directory. `.github/actionlint.yaml` declares the
`ubicloud-*` runner labels. `tests/yaml_lint_contract/` judges the Makefile and
workflow wiring against fixtures and then the real files, and its `boundary`
module runs the targets with stand-in tools to prove the tracked-files list and
that a tool failure fails the target.

Run `make fmt` after documentation changes to apply Rust and Markdown
formatting, but review formatter output before committing. Markdown formatter
defects that affect this repository are tracked upstream in
[`leynos/mdtablefix`](https://github.com/leynos/mdtablefix).

`make fmt` and `make check-fmt` run `mdtablefix` (version 0.6.1, the same
release CI installs); install it once with
`cargo install --locked mdtablefix --version 0.6.1`. `make fmt` also runs
`markdownlint-cli2`, which CI provides through its GitHub action; locally
install it with `bun install -g markdownlint-cli2` (or `npm install -g`).

### Abstractions, ports, and helpers

Before adding a new abstraction, hexagonal port, or extracted helper, sweep the
repository for an existing equivalent. If a new abstraction is still needed,
document its intended scope, ownership boundary, permitted call-sites, and
composition rules in the relevant design or maintainer document.

Use [`contents.md`](contents.md) to choose the right documentation destination.
Substantive architectural decisions belong in an ADR or the relevant design
document, not only in code comments.

#### Slash-command execution scope

`CommandScope` is a module-private, copyable borrowed view over the parsed
command name and validated parameters. `SlashCommandService::execute` creates
it after validation and passes it to template rendering, tool-call planning,
and expansion helpers. Keep it within that execution flow: it owns neither
value and is not a cross-module abstraction.

#### Hexadecimal digest rendering

`src/hex.rs` owns the crate's only hexadecimal encoder. `to_lower_hex` renders
every byte as two lowercase digits, and `to_lower_hex_prefix` renders at most a
requested number of leading bytes for callers that want a truncated digest
suffix. Both are `pub(crate)`: identifier rendering is an implementation
detail, not part of the public contract.

Call these instead of `format!("{:x}", digest)` or a hand-rolled nibble loop.
`sha2` 0.11 returns `hybrid_array::Array<u8, _>` from `finalize` and `digest`,
and that type does not implement `core::fmt::LowerHex`, so `{:x}` does not
compile; `&digest` coerces to `&[u8]` through `Deref`, so the encoder accepts a
finalized digest directly. The encoder holds no digest knowledge — callers
hash, then encode. Prefer `to_lower_hex_prefix` over indexing or slicing a
digest, because `clippy::indexing_slicing` and `clippy::string_slice` are
denied.

### Dependency management

Cargo dependencies must use explicit SemVer-compatible caret requirements such
as `some-crate = "1.2.3"`. Avoid wildcard requirements and open-ended
inequality requirements because they make builds unpredictable. Use tilde
requirements only when patch-level locking is required for a documented reason.

When adding a dependency, update the relevant design or developer documentation
if the dependency changes architecture, runtime behaviour, operator workflow,
or contributor tooling. Run the dependency audit gate when the change affects
Rust or frontend dependency surfaces:

```sh
make audit
```

### Error handling

Use semantic error enums for library and domain errors that callers may
inspect, retry, or map to an HTTP status. Derive `std::error::Error` with
`thiserror` for those cases. Reserve opaque reports such as `eyre::Report` for
application boundaries, logs, and top-level task entry points.

Tests should prefer `.expect(...)` over `.unwrap()` for clearer diagnostics.
Production code and shared fixtures should return `Result` and propagate errors
with `?` instead of panicking. Keep the `expect_used` lint strict, and remember
that test-only lint allowances do not apply to helpers outside `#[cfg(test)]` or
`#[test]`.

Fallible `rstest` fixtures should be consumed by tests that return `Result`, so
fixture setup errors can be propagated with `?`.

### Observability

Use `tracing` for application diagnostics. Prefer structured
`tracing::{trace, debug, info, warn, error}` events and spans over `println!`,
`eprintln!`, or direct `log` macros. Include stable identifiers, state, and
error context as structured fields so subscribers can filter and correlate
events without parsing message text.

Instrument request handling, command execution, retries, background jobs, and
other meaningful work units with `#[tracing::instrument]` or explicit spans. Do
not hold `Span::enter()` guards across `.await`; use `Instrument::instrument`
or scoped synchronous spans instead.

Emit metrics through the `metrics` crate where usage, uptake, failure, or
mitigation metrics are required. Use low-cardinality labels and avoid user
input, request identifiers, raw paths with unbounded parameters, or raw error
strings as labels. Libraries may emit `metrics` and `tracing` instrumentation,
but applications own global exporter and subscriber initialization.

### Additional tools

Common local tools include `mbake` for Makefile validation, `shellcheck` for
shell scripts, `difft` for structural diffs, `srgn` for structural search,
`hyperfine` for benchmarking, and system inspection tools such as `strace`,
`ltrace`, `gdb`, `lldb`, `lsof`, `htop`, `iotop`, and `ncdu`. Prefer repository
`make` targets when they exist, and use direct tool invocations for diagnosis
or focused checks that do not have a Makefile wrapper.

### Frontend task slice tooling

The repository-owned frontend lives under `frontend-pwa/`. The task slice uses
an explicit port-and-adapter boundary, so route components do not import
transport code directly.

- `TaskGatewayProvider` provides a `TaskSliceGateway` implementation to React
  components. Mount it through `AppProviders` for application and route tests
  unless a unit test is exercising the context boundary directly.
- `useTaskGateway` retrieves the current gateway and throws
  `Task gateway provider is missing.` when no provider is mounted. Hook and
  route tests should assert this failure mode when they bypass `AppProviders`.
- `TaskNotFound` renders the localized task-detail not-found state and links
  back to `/tasks/new`. It contains no data fetching; `TaskDetailPage` owns the
  gateway error mapping.
- `createFixtureTaskGateway` is the default local and test adapter. It keeps
  task state in memory, serializes queued operations over that shared state,
  and supports fixture-first development. The HTTP gateway is also available as
  an opt-in mode for the browser flow described below.

Run `make frontend-e2e` to exercise the browser paths. Playwright starts the
fixture app on port 4173 for the `chromium` project and an HTTP-mode app on
port 4174 for `http-chromium`, with `VITE_TASK_GATEWAY_MODE=http` and
`VITE_CORBUSIER_API_BASE_URL=/api/v1`. The HTTP flow intercepts API requests
with Playwright, so it needs no live backend. The fixture remains the default
gateway mode. Roadmap item 4.4.2 is complete; live task UI work remains in
pending item 4.4.3.

The shipped `4.4.1` slice boundary is recorded in
[`corbusier-design.md`](corbusier-design.md#713-repository-owned-frontend-workspace-boundary).
The Whitaker user's guide remains a tooling guide for the Rust lint runner and
does not describe these frontend-only APIs.

### Frontend linting

`make frontend-lint` runs Biome and then Oxlint in `frontend-pwa`. Oxlint uses
the recommended Unicorn profile and the pinned `ai-deslop` plugin with
type-aware rules enabled. The exact versions and the one rule conflict are
recorded in [ADR 013](adrs/adr-0013-frontend-linting-strategy.md).

Runtime schemas belong at input boundaries. Frontend transport responses and
tooling configuration are parsed before callers rely on their shape; keep
unchecked shape tests and type assertions out of these paths.

The lint command supplements the existing Biome checks. Run
`make frontend-typecheck`, `make frontend-docs-check`, and `make frontend-test`
for the separate TypeScript, TypeDoc, and behavioural validation gates.

The semantic command regression suite creates temporary project fixtures and
copies the script under test into each fixture. Its setup helpers belong only
to that suite; production scripts do not depend on them. The audit command
tests provide a temporary `bun` executable through the child process's path to
exercise exit and signal handling without changing the parent environment.

The HTTP task gateway unit tests use a file-local envelope replacement helper
for cases that vary one JSON field. It creates a fresh response for each test,
while callers state their expected results. Keep it in that test module; other
adapter and command tests use their own fixtures.

### TypeScript type checking for tests

`frontend-pwa/tsconfig.test.json` extends the base `tsconfig.json` and widens
the checked surface to include `src/`, `tests/`, `vite.config.ts`,
`vitest.config.ts`, `vitest.a11y.config.ts`, and `playwright.config.ts`. The
`make frontend-typecheck` target runs `bun run typecheck`, which executes both
`tsc --noEmit` for application types and
`tsc --project tsconfig.test.json --noEmit` for test and tooling types.

The separate test pass is required because tests and test configuration use
different inclusion patterns and ambient types from the production application
sources, while still depending on the application `src/` tree.

Vitest includes `.test.mjs` files under `src/` alongside TypeScript tests.

`make frontend-docs-check` runs `bun run docs:check` inside `frontend-pwa`:
TypeDoc's `notDocumented` validation over `frontend-pwa/src`
(`frontend-pwa/typedoc.json`), requiring a JSDoc block on every exported
declaration, treating validation warnings as errors, and emitting no
documentation artefacts. The `en-gb` message catalogue is tagged `@internal` so
its keys stay out of the documented surface. The frontend CI path runs this
gate after `frontend-typecheck`; the Rust documentation gate is unaffected.

`frontend-pwa/tests/types/jest-axe.d.ts` provides ambient TypeScript
declarations for the `jest-axe` package because the package does not ship
bundled types. It exports `AxeRunner`, `configureAxe`, `axe`, and
`toHaveNoViolations`; the test-scoped validation keeps those declarations
checked alongside the accessibility test setup.

`frontend-pwa/tests/setup-vitest-a11y.ts` registers `toHaveNoViolations` on both
`@vitest/expect`'s `Assertion<T>` and `vitest`'s `Assertion<T>` interfaces.
Tests that call `axe(container)` and then
`expect(results).toHaveNoViolations()` rely on this setup file being listed in
the accessibility Vitest configuration's `setupFiles`.

## The build standard

Development, test, lint, and typecheck builds use the parallel `rustc` frontend
(`-Zthreads=8`) and, on Linux, the `mold` linker (`-Clink-arg=-fuse-ld=mold`).
These are defaults in `.cargo/config.toml`, which Cargo discovers on its own,
so a bare `cargo build` gets them. `mold` ships for Linux only, so the linker
flag lives in a Linux-only table and macOS and Windows keep their platform
linker. Cargo selects one `rustflags` source rather than merging them, so every
source repeats the same flags apart from the linker.

An assigned `RUSTFLAGS` replaces the configuration's flags, so the Makefile
recipes that set it compose the standard's flags onto any inherited value (CI's
`setup-rust` exports one). Two builds are deliberately excluded: coverage
assigns `RUSTFLAGS` without the fast flags, because a measurement should not
depend on them, and the release recipe and workflow keep the platform linker,
because they assign `RUSTFLAGS` (even an empty value displaces the
configuration). Cargo has no per-profile `rustflags`, so a direct
`cargo build --release` takes the configuration's flags unless `RUSTFLAGS` is
assigned too.

On Linux, install `mold` before building: the configuration names it, so a
build without it fails at link time. CI installs it through `setup-rust`'s
`install-mold` input. `tests/build_standard_contract.rs` holds the standard. It
reads the configuration sources, the commands `make -n` prints for each
development target on a Linux host and a macOS host (each keeping the caller's
own `RUSTFLAGS`) and for the release target (the coverage exclusion is checked
in the workflow steps) on a Linux host, and the `setup-rust` steps of the CI
workflows (each must pass `install-mold`), so a flag lost through a recipe or
workflow edit fails there. The decision is recorded in
[ADR 012](adrs/adr-0012-rust-build-standard.md).

### Development build footprint

`[profile.dev]` in `Cargo.toml` sets `incremental = false` and `debug = 0`, and
`.cargo/config.toml` sets the native `[unstable] embed-metadata = false` key
(available from the 2026-07-31 nightlies). To debug, set
`CARGO_PROFILE_DEV_DEBUG=true`; to rebuild incrementally, set
`CARGO_INCREMENTAL=1`. `tests/build_footprint_contract.rs` parses all three
settings.

### Parsing string-backed types

String-backed domain types (roles, statuses, identifiers and the like) parse
through `std::str::FromStr`, so call `value.parse::<T>()` or
`T::from_str(text)` with `std::str::FromStr` in scope. They previously
implemented `TryFrom<&str>`; the current Clippy pedantic group (`TryFrom<str>`
could be `FromStr`) asks for the standard parsing trait, and the call sites
moved with it. Types that convert from owned `String` values keep
`TryFrom<String>`.

### Cranelift

LLVM is the default codegen backend here, and Cranelift is disabled and opt-in
only. Review is due 14 May 2027 under the
[concordat ADR-0004](https://github.com/leynos/concordat/blob/main/docs/adrs/adr-0004-cranelift-is-not-part-of-the-rust-build-standard.md).
The `[profile.dev] codegen-backend = "cranelift"` selection in
`.cargo/config.toml` is commented out, so it is disabled. Opting in is a
persistent change: uncommenting it also needs `SELECTED` set to `true` in
`tests/build_standard_support/cranelift.rs`. The `[unstable] codegen-backend`
key, the component and the `cranelift: 'true'` Whitaker input stay. Cranelift
does not unwind, so no test may rely on a caught panic under it. An inherited
`CARGO_PROFILE_DEV_CODEGEN_BACKEND` can still select Cranelift for ordinary
builds. The coverage action clears it and `CARGO_PROFILE_TEST_CODEGEN_BACKEND`,
and forces LLVM when Cranelift is selected, because instrumentation needs LLVM.

## Frontend task slice APIs

### HTTP API test helpers

Rust HTTP API integration tests share helpers in
`tests/http_api_test_helpers.rs`.

- `HttpApiAuth` creates JSON Web Tokens (JWTs) and matching request contexts
  for Actix HTTP API tests.
- `BearerToken` is a raw bearer-token string wrapper produced by
  `HttpApiAuth`. It does not validate token syntax or claims; validation is
  performed by the HTTP auth layer under test.

### Markdown linting

Markdown linting uses
[`markdownlint-cli2`](https://github.com/DavidAnson/markdownlint-cli2). Run the
linting target with:

```shell
make markdownlint
```

The `MDLINT` variable resolves the executable automatically:

1. If `markdownlint-cli2` is found on `PATH`, that executable is used.
2. Otherwise, `MDLINT` resolves to `$HOME/.bun/bin/markdownlint-cli2`, the
   path a global `bun install -g markdownlint-cli2` creates; no existence check
   is made, so the shell reports the missing command when the target runs.

Override the resolved path explicitly if needed:

```shell
MDLINT=/path/to/markdownlint-cli2 make markdownlint
```

Install via Bun (recommended if Bun is already in use):

```shell
bun install --global markdownlint-cli2
```

Or via npm:

```shell
npm install --global markdownlint-cli2
```

### Spelling policy

The lint and Markdown gates enforce British English in the Oxford `-ize` style
through `typos-config-builder gate`. Run it on its own with `make spelling`.
Every run regenerates `typos.toml` from the live shared dictionary and the
repository overlay, then checks the maintained Markdown, so the generated file
is never drift-checked in continuous integration.

`TYPOS_CONFIG_BUILDER_VERSION` in the `Makefile` pins the
`typos-config-builder` release the gate runs (currently `v0.1.3`). Raise it
together with the regenerated `typos.toml`, never on its own.

Add repository-only proper names or quoted upstream terms to
`typos.local.toml`, which holds the en-GB-oxendict overlay; never edit
generated entries in `typos.toml` by hand.

### `TaskGatewayProvider` and `useTaskGateway`

Defined in `frontend-pwa/src/task_slice/application/task-gateway-context.tsx`.

`TaskGatewayProvider` injects a `TaskSliceGateway` implementation into React
context. Wrap the component tree with it in tests and in `AppProviders` to
supply the gateway:

```tsx
<TaskGatewayProvider gateway={myGateway}>
  <App />
</TaskGatewayProvider>
```

`useTaskGateway` retrieves the gateway from context. Call it inside any
component that belongs to the task slice. It throws with the message
`"Task gateway provider is missing."` if no provider ancestor is present.

### `TaskNotFound`

Defined in `frontend-pwa/src/task_slice/ui/task-not-found.tsx`.

Presentational component rendered by the task-detail route when the gateway
reports a `not_found` error. It displays a localized heading, body text, and a
navigation link back to `/tasks/new`. It carries no data-fetching or
error-boundary logic.

## Test utilities

### `BearerToken` (Rust integration tests)

Defined in `tests/http_api_test_helpers.rs`.

A newtype wrapper around `String` that represents a bearer token produced by
`HttpApiAuth::token()`. Use `BearerToken::as_str()` to obtain a `&str` suitable
for passing to `with_bearer`:

```rust
let token = BearerToken(auth.token()?);
let request = with_bearer(TestRequest::get().uri("/api/v1/tasks"), token.as_str());
```

Using `BearerToken` rather than a bare `&str` reduces string-argument
saturation and makes the intended role of each parameter unambiguous at call
sites.

### Process-wide environment and working directory

Rust tests must not change the process-wide environment or working directory,
because that forces the runner to serialize them. `clippy.toml` disallows
`std::env::set_var`, `std::env::remove_var` and `std::env::set_current_dir`.
Inject an environment object, or isolate the change to a subprocess
(`Command::env`, `Command::current_dir`). The PostgreSQL cluster fixture uses
`pgtestkit`'s documented shared fixture and exposes no environment-mutating
helper such as `EnvVarGuard`; tests that need an explicit environment use
`pgtestkit`'s injected-environment constructors.

### PostgreSQL test cluster (`tests/postgres/cluster`)

The PostgreSQL tests run on an embedded cluster provided by `pgtestkit` 0.9.1
as a dev-dependency; CI has no database service. The branch ships 0.9.1, which
removes the YAML parser dependency and its `serde-saphyr`/`smallvec` 2.x chain
from the lockfile. `pgtestkit` owns the privileged worker lifecycle through its
sibling `pg_worker` binary, replacing the retired local worker and the
in-process `postgresql_embedded` path.

`tests/postgres/cluster` exposes the shared cluster through
`pgtestkit::fixtures::shared_cluster_handle` on a scoped OS thread. The
synchronous constructor builds and owns a runtime, so calling it on a dedicated
thread keeps it clear of any active Tokio runtime. Each test cluster gets its
own data directory under the user's pgtestkit root, while the PostgreSQL
installation tree is shared; pgtestkit's setup lock serializes installation
only, so tests run at the default nextest parallelism without a serial test
group. There is no local `PG_DATA_DIR` or `PG_RUNTIME_DIR` pinning, port
reservation, or stale-PID cleanup. Cross-process cluster sharing remains an
upstream limitation
(<https://github.com/leynos/pg-embed-setup-unpriv/issues/517>); each test
process currently bootstraps its own cluster and creates its own template.

Per-test isolation uses the library template helpers: `ensure_template` calls
`ClusterHandle::ensure_template_exists` with the repository migrations, and
each test clones a temporary database with
`ClusterHandle::temporary_database_from_template`. The blocking
`postgres`-client helpers in `pgtestkit` 0.9.1 cannot run on a Tokio worker
thread, so tests call them through one shared `run_blocking` wrapper
(`tokio::task::spawn_blocking`). The temporary-database guard starts a
dedicated cleanup thread before creating the database and hands it to that
thread from `Drop`, which waits for synchronous cleanup to finish. Both are
interim adaptations to the missing async database API in upstream issue
<https://github.com/leynos/pg-embed-setup-unpriv/issues/515>; remove them once
that issue ships. The guard relies on the library's `Drop` implementation and
does not call the consuming `drop_database` or `force_drop` methods.

Worker and library versions are checked from `Cargo.lock` rather than assumed:

- `make prepare-pg-worker` installs the pinned release archive with
  `cargo binstall --strategies crate-meta-data,quick-install pgtestkit@<version>`
  into an explicit install root (`PGTESTKIT_INSTALL_ROOT`, resolved from
  `CARGO_INSTALL_ROOT`, then `CARGO_HOME`, then `~/.cargo`), which places both
  `pgtestkit` and the matching `pg_worker` in that root's `bin` directory. It
  writes `.pgtestkit-install` beside those installed binaries with format
  version `2`, the locked version, and the SHA-256 digest of each binary, then
  runs the check again. The stamp is therefore bound to what binstall
  installed, not to whichever pair an earlier `PATH` directory happens to
  shadow. Because `pg_worker` has no version query in 0.9.1
  ([upstream #522](https://github.com/leynos/pg-embed-setup-unpriv/issues/522)),
  that stamp records that both files came from the same release install.
- `make check-pgtestkit-tools` verifies that `.pgtestkit-install` declares stamp
  format `2`, that `pgtestkit --version` matches the locked version, that the
  selected `pg_worker` is an executable sibling of `pgtestkit` (from
  `PG_EMBEDDED_WORKER` or `PATH`), and that both binaries still match the
  digests in the stamp. Format `2` rejects legacy stamps that an earlier recipe
  could have written from a shadowing `PATH` pair, so `make prepare-pg-worker`
  reinstalls instead of trusting them.
- `make test` depends on `check-pgtestkit-tools` and passes the resolved
  worker path to the test process through `PG_EMBEDDED_WORKER`. This stops the
  library's lookup from preferring a stale `target/debug/pg_worker` beside the
  test executable over the verified worker. CI caches the binaries, the install
  stamp, and the PostgreSQL binary cache under a `pgtestkit-v2-...` key so a
  repaired stamp can be saved, runs both make targets before coverage, and
  never builds a worker from source.

The embedded PostgreSQL installation is warmed through `PG_BINARY_CACHE_DIR`
with `make warm-postgres`, which runs the `pgtestkit` setup binary against a
throwaway runtime and data directory whose parent is made traversable for the
unprivileged worker. The binary selection and runtime preflight are documented
in the [pgtestkit users' guide](pgtestkit-users-guide.md). Ubuntu 24.04 is the
supported CI image and requires `libxml2`, `libgssapi-krb5-2`, `libc-bin` and
`tzdata`; current archives on Ubuntu 26.04 lack `libxml2.so.2` and fail the
preflight. Diesel links against the system `libpq`, so CI also installs
`libpq-dev`.

The cluster fixtures continue to cover the time-zone regression: a connection
that sets `TimeZone=UTC` succeeds on a fresh installation because the bundled
time-zone data is extracted correctly. `timezone_tests` asserts this through
the public cluster fixture without repairing any installed data.

## Dependency audit

The workspace ships a unified dependency-vulnerability gate. Run it with:

```sh
make audit
```

`make audit` runs both `make audit-node` (Bun/Node.js) and `make rust-audit`
(Cargo) in sequence. Either sub-target may be invoked individually.

`rust-audit` requires `cargo-audit` to be installed. Install it with:

```sh
cargo binstall cargo-audit
```

`cargo-audit` is installed automatically in CI via the workflow at
`.github/workflows/ci.yml`.

Neither half of the gate may be silenced casually. An advisory with no
reachable fixed release is suppressed only through the mechanism for its
ecosystem, and only alongside a document that records the rationale, the
exposure, and the trigger for re-review:

- Node.js advisories are suppressed by an entry in
  `frontend-pwa/security/audit-exceptions.json`, which requires an expiry date
  and is enforced by `frontend-pwa/scripts/run-audit.mjs`. The minimatch
  entries there cite their tracking issue
  (<https://github.com/leynos/corbusier/issues/323>) as the current example.
- Rust advisories are suppressed by an `ignore` entry in `.cargo/audit.toml`
  with a dated block (see
  [clearing a Rust advisory](#clearing-a-rust-advisory)), paired with a
  dependency-policy exception document under `docs/`. See
  [Dependency policy exception: h2 empty DATA frames](dependency-policy-exception-h2-empty-data-frames.md)
  for the current example.

`make audit` runs both halves and reports both. They used to be Make
prerequisites, so a failing `audit-node` stopped the target before `rust-audit`
ran, and 24 frontend advisories masked RUSTSEC-2026-0258 for weeks. One failure
must not hide another, so `scripts/run_audits.py` runs each half, prints a
per-half summary, and exits with the worse of the two statuses.

### Clearing a Rust advisory

`cargo-audit` takes a bare list of advisory identifiers in `.cargo/audit.toml`
and rejects any key it does not know, so an expiry date and a justification
cannot be fields of that file. They live in a fixed comment block above the
list:

```toml
# advisory: RUSTSEC-0000-0000
# expires-at: 2026-12-17
# justification: one or more lines saying why it cannot be cleared here.

[advisories]
ignore = ["RUSTSEC-0000-0000"]
```

`make audit-exceptions`, which `rust-audit` takes as a prerequisite, makes that
block load-bearing rather than decorative. It refuses an ignore that carries no
block, a block that names no expiry or no justification, an expiry that has
passed, and a block left behind for an advisory no longer ignored. The expiry
is inclusive through its own day. An entry is a deferral, not a fix, under the
same rule the frontend ledger applies.

Prefer clearing the advisory. An ignore is right only when no version inside
the resolved major fixes it and the remedy is upstream, which is the single
entry there today.

### Clearing a frontend advisory

`make audit-node` runs `frontend-pwa/scripts/run-audit.mjs`, which fails on any
advisory `bun audit` reports that the exception ledger at
`frontend-pwa/security/audit-exceptions.json` does not cover. Clear an advisory
in this order, and stop at the first step that works:

1. Refresh the lockfile. `bun update <package>` moves a transitive dependency
   inside the range its parent already allows, and changes no manifest.
2. Add or raise an entry in `overrides` in `frontend-pwa/package.json`. The
   floor named there is a security floor: it exists to keep the resolved
   version above the advisory's fixed version, so lowering one reopens the
   advisory it closed.
3. Only where neither works, add a ledger entry. Each carries an `expiresAt`
   date and a justification, and the gate fails once that date passes, so an
   accepted risk cannot sit there indefinitely. An entry is a deferral, not a
   fix.

Raising a declared dependency across a major version to clear an advisory is a
separate change with its own review; it is not part of clearing the advisory.

## Coverage publication and CodeScene

CodeScene belongs to one workflow, `.github/workflows/coverage-main.yml`, which
runs on a push to `main` and on `workflow_dispatch`. No pull-request lane talks
to CodeScene. The command-line tool calls CodeScene's API at job time, and that
API has changed shape without notice: on 2026-09-21 the service stopped
returning a gates configuration, and every pull-request lane that ran
`cs-coverage check` went red for a reason no change here could have caused. On
a push lane the same failure delays a coverage upload instead of blocking a
merge.

The pull-request lane in `ci.yml` still measures coverage. Its
`generate-coverage` step sets `with-ratchet: 'true'`, so a drop below the
baseline fails the pull request, and `publish-artefact: 'false'`, because
nothing reads the report as an artefact. The publisher writes the ratchet
baseline on each push to `main`, and pull requests compare against it.

The publisher's shape is load-bearing in four places:

- A step with the id `codescene-token` runs exactly
  `echo "available=${{ secrets.CS_ACCESS_TOKEN != '' }}" >> "$GITHUB_OUTPUT"`,
  with no `if:` and no `env`. The expression is evaluated before the shell
  runs, so the token enters no process and no `env`. The uploader is a
  composite action that hands its step's `env` to nested steps, so the upload
  receives the token only as its `access-token` input.
- The upload runs only when
  `steps.codescene-token.outputs.available == 'true' && github.ref == 'refs/heads/main'`.
  A dispatch can name any branch, and the uploader checks neither ref nor
  event, so the ref test is what stops a feature branch's coverage being
  published as `main`'s.
- The concurrency group is `coverage-main-${{ github.ref }}` with
  `cancel-in-progress: false`. Runs never overlap, and a newer trigger replaces
  an older pending run; no commit order is promised, since GitHub does not
  promise to start runs in trigger order. A manual re-run keeps its run id, so
  it republishes that commit's coverage but replaces no baseline saved under a
  run-keyed cache key. A dispatch that replaces a pending push uploads the same
  or a newer commit, but `generate-coverage` saves the ratchet baseline only on
  a push, so the baseline then stays one commit behind until the next push.
- Merges made by the Dependabot automerge workflow use `GITHUB_TOKEN`, which
  fires no push event, so the publisher does not run for them. This is a known
  exception: dispatch the publisher by hand when such a merge needs fresh
  coverage.

The shared-actions pins for `generate-coverage` and `upload-codescene-coverage`
must descend from `a5765019`. From that revision the uploader installs the
CodeScene CLI from a committed manifest and refuses the retired
`installer-checksum` input; earlier revisions install `latest`, which no longer
resolves. The `CODESCENE_CLI_SHA256` repository variable fed only that input
and is not read anywhere.

### Workflow contracts

`make test-workflow-contracts` holds the rule above against the workflow files.
It runs `cv005-contracts check`, the shared contract library in
`leynos/shared-actions` (`packages/cv005-contracts`), from a full commit named
by `CV005_CONTRACTS_REF` in the Makefile, and then the pytest modules under
`tests/workflow_contracts/`. A fix to the CodeScene rules is therefore a pin
bump. The target needs `uv`, which fetches the Python 3.13 the library runs
under. The repository's only parameter is `repository` in `.github/cv005.toml`.
The library's own suite proves each rule refuses the shape it exists to refuse,
so this repository keeps no copy of the readers or the refusal cases. It
refuses, anywhere in the closure a pull request reaches (every workflow started
by a pull-request event plus every local workflow those call, transitively), a
CodeScene action, a `cs-coverage` command, the token by any reference, the
`codescene.io` host in any scalar (a workflow-level `defaults.run.shell`
included), `secrets: inherit` into another repository, and a call to this
repository by ref. It also requires the pull-request lane to keep its
unconditional, ratcheted, unpublished coverage step, the publisher's triggers,
`main` push filter, `mode: upload`, token check and upload condition, the token
in no `env`, a full-SHA uploader pin with no `installer-checksum`, and the
concurrency group. The target runs as its own CI step before anything compiles,
and as a prerequisite of `make lint` and `make all`, so deleting the step does
not stop it running.

The pytest modules that remain:

- `workflow_loader.py` is the only parser. It refuses a mapping that declares a
  key twice, because PyYAML otherwise keeps the last value silently, and it
  reads `.yml` and `.yaml` in any case.
- `workflow_loader_test.py` proves the strict loader against constructed
  workflow files, including duplicate keys and upper-case extensions.
- `workflow_reading.py` reads triggers as a scalar, a sequence or a mapping,
  under both the `on` string key and the boolean YAML 1.1 makes of it, and
  refuses a workflow declaring both; it also reads jobs, steps and calls.
- `workflow_reading_test.py` proves those readings against constructed workflow
  trees that exercise each accepted and refused shape.
- `shared_actions_pin.py` reads every `leynos/shared-actions` reference and
  call across the workflows.
- `shared_actions_pin_test.py` requires every `leynos/shared-actions`
  reference, step or reusable workflow, to pin the same full commit SHA. The
  actions are developed together, so a tree pinning them at different commits
  runs a combination nobody has run. The owner and repository name are matched
  case-insensitively, as GitHub resolves them. A Dependabot group bump moves
  every reference together, so the rule costs nothing on that path.
- `interrogate_gate_test.py` proves the docstring-coverage gate in `make lint`
  keeps `interrogate` at a 100% threshold with a `MISSED`-row guard and that CI
  installs `uv` before `make lint`.
- `pgtestkit_fixture.py` copies the repository `Makefile` into a temporary
  project and runs it with a stub `cargo` executable. `fixture_project`,
  `run_make`, `write_shadow_pair`, `remove_shadow_pair`, `stamp_text`,
  `write_executable` and `sha256` build the shadowing `PATH` pair, install-root
  layout and format-2 stamp expectations.
- `pgtestkit_tools_test.py` proves the `check-pgtestkit-tools`,
  `prepare-pg-worker`, `test` and workflow-cache contracts against the
  `Makefile` and both workflow files, including release-archive installation,
  stamp verification, shadowed binaries and the supported Ubuntu image.
- `pgtestkit_guards_test.py` proves fixture isolation from inherited install
  and `CARGO` exports, worker selection during a combined
  `make prepare-pg-worker test`, warm-up permissions and the empty-cache guard,
  and tool-check rejection of external, mismatched and non-executable workers.

`make test-workflow-contracts` runs these modules with the others.

Each reading is proved against constructed trees in the `*_test.py` modules
beside it. The contracts load no Rust and need only `uv`; the Makefile pins
pytest and PyYAML and disables bytecode writing.

## Cancelling superseded pull-request runs

Every push to a pull request starts a fresh run of each gate. The run already
in flight is answering a question about a commit nobody will merge, and left
alone it holds a runner until it finishes, so the branch pays twice for one
answer. Every workflow a pull request can start therefore carries a concurrency
block:

```yaml
concurrency:
  group: ${{ github.workflow }}-${{ github.event.pull_request.number || github.run_id }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}
```

Two halves matter, and each fails in a way nothing else would notice.

- **The group keys on the pull request, and falls back to the run.** A
  constant group puts every open pull request in one queue, so the first push
  anywhere cancels the gates running everywhere else. Outside a pull request
  the number is empty and the group falls back to `github.run_id`. A shared
  fallback such as `github.ref` would let a third dispatch replace a pending
  second one that was meant to complete. The run id belongs in that fallback
  position alone: as the whole group it would match no predecessor and cancel
  nothing.
- **Cancellation is conditioned on the event.** A literal
  `cancel-in-progress: true` reads as the stricter setting and is a regression.
  A push to `main`, a schedule, and a dispatch have no successor waiting, and
  the run on `main` writes the warm cache and records the coverage that no
  later run repeats.

`pull_request_target` workflows are out of scope. They run against the base
repository to carry a token, and the ones here automate pull-request
housekeeping rather than building, so cancelling one mid-flight is a hazard
with no minutes to win.

## Running uv through the helper

Every `uv` call in the Makefile goes through `scripts/uv_gate.py`, a copy of
the helper in
[shared-actions](https://github.com/leynos/shared-actions/tree/main/uv_gate),
with one exception, which does not use the helper: the spelling baseline
requires typos-config-builder at a release tag to be called directly. The
helper cleans the environment, uses the global uv cache, runs offline first,
and goes online at most once, only when uv proves a cache entry, a managed
Python or a Git source is missing. The copy is vendored byte for byte and is
never edited in place: the concordat `uv-gate-baseline` rule audits its digest,
so the repository's file-length and scripting-stack conventions do not apply to
it. A caller's `UV=/path/to/uv` is honoured by putting that uv's directory on
`PATH`, so the executable must be named `uv`. A Git-sourced tool that is not
cached yet needs uv 0.11.28 or newer; with an older uv, running the tool once
with `uvx` warms the cache.

## Mutation testing

`.github/workflows/mutation-testing.yml` runs cargo-mutants daily over what
changed, and over everything when started by hand, through the shared
`shared-actions` workflow. It is informational: a surviving mutant points at a
test gap and blocks nothing.
