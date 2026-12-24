# Postmortem: adopting pgtestkit v0.9.0

## Executive summary

Corbusier adopted the published `pgtestkit` v0.9.0 crate as the embedded
`PostgreSQL` test harness and removed the local worker, local cluster
lifecycle, environment mutation, port reservation, pinned directory, and
template-locking machinery built around `pg-embed-setup-unpriv` 0.7.0. The
migration delivered every required removal while retaining the `PostgreSQL`
integration suite's per-test database isolation, UTC time-zone regression
coverage, and both privilege paths supported by the library; the
root-to-`nobody` branch was exercised under a rootless user namespace as
recorded below.

The library's documented fixtures, template cloning, binary cache, per-cluster
data directories, and setup lock removed roughly 1,700 lines of harness code.
The pre-removal benchmark recorded full lifecycles, but the retired in-process
path bypassed the library's binary-cache integration, so those timings do not
isolate worker-hop overhead; the explicit database start phases differed by
only a few milliseconds. Adoption exposed two library-level issues that
required small, explicitly documented shims or upstream follow-up: blocking
database helpers and the temporary-database drop path cannot run on a Tokio
worker thread (tracked by upstream #515), and the consuming drop methods run
cleanup twice in v0.9.0 (reported upstream as
[#542](https://github.com/leynos/pg-embed-setup-unpriv/issues/542)).

## Context and scope

The work implements
[Corbusier issue #330](https://github.com/leynos/corbusier/issues/330). The
repository previously depended on `pg-embed-setup-unpriv` 0.7.0 directly and on
`postgresql_embedded` 0.22.0, with a local `pg_worker` binary and a handwritten
`ManagedCluster` lifecycle in `tests/postgres/cluster`. The adoption is
downstream-only: it evaluates and consumes the published v0.9.0 release rather
than expanding the library's release scope.

The issue's fixed constraints were preserved:

- The package, Rust crate path (`pgtestkit`), and setup binary names changed;
  `pg_worker`, every `PG_*` environment variable, `.pg.toml`, and the cache and
  data layouts are unchanged from the library's documented compatibility
  contract.
- Integration tests still run against a real `PostgreSQL` server with per-test
  database isolation through template clones.
- Root and unprivileged execution remain supported by the library's worker
  path; the library is the only implementation of privilege handling.
- Worker and library versions are aligned by an explicit check rather than a
  convention.
- Tests must not mutate process-global environment state.
- Interrupted or repeated runs must not leave an orphaned postmaster or stale
  data directory that breaks the next run.

### Harness surface and requirements recorded before migration

The pre-migration harness consisted of:

- `src/bin/pg_worker.rs` and its tests, a local worker that decoded
  `WorkerPayload`, re-executed through `runuser`/`su`, applied process
  environment changes, and called `postgresql_embedded` lifecycle methods.
- `tests/postgres/cluster/mod.rs`, with `ManagedCluster`, an in-process
  `postgresql_embedded` path, a root worker path, a `OnceCell` singleton, an
  ad-hoc template lock, and a local `TemporaryDatabase` guard.
- `tests/postgres/cluster/env_utils.rs`, `shared_dir.rs`, `fs_utils`, and
  `worker_helpers.rs`, providing process-environment mutation through
  `EnvVarGuard`, port reservation through `resolve_pg_port`, `PG_DATA_DIR` and
  `PG_RUNTIME_DIR` pinning, stale postmaster PID cleanup, and a local worker
  operation wrapper around the hidden `worker_process_test_api` API.
- `tests/worker_locator.rs`, a bespoke `pg_worker` locator, and
  `tests/test_helpers/mod.rs`, the shared unsafe environment guard.
- Normal dependencies `pg-embed-setup-unpriv` 0.7.0 (with `diesel-support` and
  `async-api`), `postgresql_embedded` 0.22.0, `cap-std`, and target-specific
  `nix` and `camino`; dev-dependency `once_cell`; and a `nextest` test group
  that serialized all 128 `postgres` tests.

The required observable behaviours for adoption were:

- One cluster bootstrap per test process through the documented
  `pgtestkit::fixtures::shared_cluster_handle`, with per-cluster data
  directories and the library install/setup lock.
- Template provisioning through `ensure_template_exists`; temporary databases
  through `temporary_database_from_template` and its RAII guard.
- Worker discovery through `PATH` or `PG_EMBEDDED_WORKER` as documented in
  upstream #520, not a repository-specific locator.
- A reproducible worker provisioning path using the release archive's
  `pgtestkit` and `pg_worker` pair, installed with `cargo binstall` and checked
  against `Cargo.lock`.
- No `unsafe` environment assignment in tests, no hidden `test_support`
  internals, no local worker re-execution, and no residual `EnvVarGuard`.
- Representative workloads to measure and report: the 128-test `postgres`
  suite (historical baseline: 148.279 s on this host, issue #178 recorded 118
  tests and 136.9 s), the `coverage-main.yml` "Generate coverage" step
  (historically about 4 min 37 s in run 48964985849), the pull-request "Test
  and Measure Coverage" step (historically about 12 min 52 s in run
  48960577597), and `pg_worker` provisioning from source on a cache miss.

### Prerequisite verification

The prerequisite checks were recorded before code changes:

- crates.io `pgtestkit` 0.9.0 checksum:
  `be1bf85a822b7a7798c052977ab1936f4a7c945784401cb2a168e02ef46bd5b0`, published
  2026-12-17T16:37:18Z.
- Annotated tag `v0.9.0` (tag object `4092e89`) peels to commit
  `30f421f5ffa9647fd730bff33cf708223d4b7815`; the published crate source
  matches the checkout.
- Release archive `pgtestkit-x86_64-unknown-linux-gnu-v0.9.0.tgz` has SHA-256
  `75e9ceb43cde77e3eacffc6c10a7bee465716851a39e031b84e253ff35b7fe10` and
  contains both `pgtestkit` and `pg_worker`.
- `pgtestkit --version` prints `pgtestkit 0.9.0`. `pg_worker --version` fails
  with
  `InvalidArgs("unknown operation '--version'; expected setup, start,
  stop, cleanup, or cleanup-full")`
  (upstream #522), which is why the repository check verifies version through
  `pgtestkit --version`, co-location with the sibling `pg_worker`, and a stamp
  of both binaries' digests written by `make prepare-pg-worker`.

## Documentation assessment

The upstream guides were vendored at the release commit with provenance,
without hand edits:

- [pgtestkit users' guide](../pgtestkit-users-guide.md)
- [pgtestkit v0.9.0 migration guide](../pgtestkit-v0-9-0-migration-guide.md)
- [pgtestkit v0.9.0 documentation provenance](../pgtestkit-v0-9-0-provenance.md)

The v0.8.0 migration guide also informed the adoption: its runtime preflight
change requires `libxml2`, `libgssapi-krb5-2`, `libc-bin`, and `tzdata` on
Ubuntu 24.04, and makes Ubuntu 26.04 (`ubuntu-latest`) unsupported with the
current archives. The v0.9.0 guide documents the rename, public fixtures,
injected environments, worker prerequisites, binary cache, and setup-lock
behaviour accurately.

Sufficient and clear documentation:

- The package rename and the compatibility of `PG_*`, `.pg.toml`, cache, and
  data layouts are explicit in the v0.9.0 migration guide.
- The users' guide clearly states that a library dependency does not install
  `pg_worker`, how `PG_EMBEDDED_WORKER` and `PATH` select it, and how to
  install the matching worker with `cargo binstall pgtestkit@0.9.0`.
- The public `pgtestkit::fixtures` module and its `shared_cluster_handle`,
  `shared_test_cluster`, and related fixtures are documented.
- The users' guide explains the synchronous `TestCluster::new` runtime
  restriction for `#[tokio::test]` callers and the mutex/lock semantics for
  templates.
- The runtime preflight, supported host images, package list, binary cache
  fallbacks, and stale-data-directory handling are described with concrete
  commands and diagnostics.

Examples that were especially useful:

- The v0.9.0 migration guide's old-to-new name mapping made the crate, package,
  and binary rename mechanical to audit.
- The users' guide's `cargo binstall pgtestkit@<version>` example gave the
  worker provisioning command and the reason the library dependency alone is
  insufficient.
- The users' guide's configuration and `PG_*` compatibility sections
  confirmed that `.pg.toml`, cache, and data layouts did not need a custom
  migration.
- The runtime preflight package list and Ubuntu 24.04 support statement gave
  the exact CI packages and runner image to use.
- The template and `TemporaryDatabase` sections explained the intended
  RAII/template model, although their runtime restrictions required source
  inspection (below).

Gaps, ambiguities, and documentation findings:

- The async section only addresses lifecycle methods (`start_async` and
  `stop_async`). It does not state that the database and template helpers
  (`ensure_template_exists`, `temporary_database_from_template`, the connection
  helpers) and `TemporaryDatabase::drop` use a blocking `postgres` client and
  panic when called from a Tokio worker thread. Upstream #515 tracks async
  database helpers and an async drop path; the guide should document the
  blocking-helper restriction and `spawn_blocking` workaround until that ships.
- The `TemporaryDatabase` cleanup section says a failed implicit drop logs a
  warning, but does not describe the consuming `drop_database` and `force_drop`
  methods running cleanup twice in v0.9.0. This defect was found by source
  inspection and is reported upstream as
  [#542](https://github.com/leynos/pg-embed-setup-unpriv/issues/542).
- `pg_worker --version` is not usable in v0.9.0 (#522), so consumers cannot
  compare the worker's version directly. Sibling-binary checking has to be
  documented, or a version query added.
- The setup-only CLI is documented as not starting a server, but its setup
  lifecycle still requires `pg_worker`; unprivileged preparation can succeed
  without a worker and then fail at the lifecycle, while root preparation
  requires one up front. The missing-worker hint quality is tracked separately
  in #526.
- The supported-host table marks Ubuntu 26.04 unsupported with "None
  available", while the known gap is archive-version specific and newer
  archives bundle `libxml2.so.2` (#534). CI pins Ubuntu 24.04 for now.
- The ambient shared fixture's environment and worker staging behaviour
  (`injected_env` in the source) is not described in the guide; the explicit
  configuration path's ignoring of `PG_EMBEDDED_WORKER` is described. This is
  related to #520 and #521.
- The migration guide's recorder checklist item uses second-person wording
  ("your recorder"), which conflicts with this repository's documentation
  style. Vendored guides are preserved verbatim per the adoption requirements,
  so the wording was not edited locally; it should be corrected upstream.

## Harness requirements and migration decisions

The migration kept the existing `rstest` fixture names and test-owned context
structs so the 128 tests and their call sites stayed focused on domain
behaviour. The changes were:

- `pgtestkit` 0.9.0 is a dev-dependency only. `pg-embed-setup-unpriv` and
  `postgresql_embedded` were removed from normal dependencies. `cap-std` and
  `camino` moved to dev-dependencies; `once_cell`, `nix`, and the Unix target
  dependency table were removed. The resolved lock now has `pgtestkit` 0.9.0
  and a single `ortho_config` 0.12.0.
- `tests/postgres/cluster/mod.rs` now re-exports a `PostgresCluster` handle
  (`&'static pgtestkit::ClusterHandle`). `postgres_cluster()` calls the
  documented `pgtestkit::fixtures::shared_cluster_handle` on a fresh scoped OS
  thread; the synchronous constructor owns a Tokio runtime and is documented
  not to be used while a test runtime is active. The fixture preserves the
  `SKIP-TEST-CLUSTER: failed to start PostgreSQL: ...` error prefix so existing
  test failure handling remains unchanged.
- One shared `run_blocking` helper (`tokio::task::spawn_blocking`) wraps every
  blocking `pgtestkit` template, temporary-database, and helper operation. A
  thin `TemporaryDatabase` wrapper owns the library guard and moves it to a
  fresh OS thread for `Drop`, because the guard's blocking cleanup opens a
  `postgres` client whose internal runtime cannot be entered from a Tokio
  worker thread. Both shims are tied to upstream #515 in module documentation.
  The wrapper exposes only `name()` and `url()`; tests never call the consuming
  `drop_database` or `force_drop` methods, so cleanup runs exactly once through
  `Drop`.
- `tests/postgres/helpers.rs` keeps the pre-migrated template name
  (`corbusier_test_template_v20`), the migration runner, fixtures, and query
  helpers. `ensure_template` uses `ClusterHandle::ensure_template_exists` with
  the migration callback. `setup_repository` and the per-test contexts create
  temporary databases through the async wrapper. Drop ordering was made
  explicit by declaring temporary databases after repositories, pools, and
  services so connection pools close before `DROP DATABASE`.
- `resolve_pg_port`, `PG_DATA_DIR`/`PG_RUNTIME_DIR` pinning, stale PID cleanup,
  the local template mutex, `ManagedCluster`, `EnvVarGuard`, `worker_locator`,
  and the local worker were deleted. Nextest's single-slot `postgres` test
  group was removed; pgtestkit gives each cluster its own data directory and
  serializes only installation through its setup lock.
- Worker provisioning and version alignment are in the Makefile:
  `PGTESTKIT_VERSION` is read from `Cargo.lock`; `make prepare-pg-worker`
  installs `pgtestkit@<locked>` via
  `cargo binstall --strategies crate-meta-data,quick-install`, which installs
  both the setup binary and its sibling `pg_worker`; and
  `make check-pgtestkit-tools` verifies the `pgtestkit --version` output and
  that the selected `pg_worker` is an executable sibling of `pgtestkit`.
  `make test` depends on the check. `make warm-postgres` runs the setup-only
  CLI with throwaway runtime and data directories to populate
  `PG_BINARY_CACHE_DIR`.
- CI now installs the release archive through `make prepare-pg-worker` instead
  of building a worker from source, caches `pgtestkit`, `pg_worker`, and their
  `.pgtestkit-install` stamp together with `~/.cache/pg-embedded/binaries`
  under a `pgtestkit-v2-...` key so a repaired stamp can be saved, runs
  `make warm-postgres` before coverage, installs `libpq-dev` for Diesel's system
  `libpq` link, installs the runtime preflight packages, and runs
  `coverage-main.yml` on `ubuntu-24.04` because `ubuntu-latest` (26.04) lacks
  `libxml2.so.2`.

The mandatory removals from issue #330 are all complete.

<!-- markdownlint-disable MD058 -->
Table 1: Disposition of the mandatory-removal mechanisms from issue #330.
| Removal item                                                          | Outcome                                                                                          |
| --------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| Local `pg_worker`, `WorkerPayload`, re-exec                           | Deleted with its tests; library worker installed from the release archive.                       |
| `ManagedCluster` and both local lifecycle paths                       | Replaced by `shared_cluster_handle` and `ClusterHandle`.                                         |
| Local template/clone lock and `TemporaryDatabase`                     | Replaced by `ensure_template_exists`, `temporary_database_from_template`, and the guard wrapper. |
| Hidden `worker_process_test_api` and wrapper                          | Deleted with `worker_helpers.rs`.                                                                |
| Bespoke worker locator                                                | Deleted with `tests/worker_locator.rs`; discovery uses `PG_EMBEDDED_WORKER` or `PATH`.           |
| `EnvVarGuard` and unsafe environment mutation                         | Deleted; tests use injected library fixtures and no process-environment writes.                  |
| `PG_DATA_DIR`/`PG_RUNTIME_DIR` pinning                                | Deleted; per-cluster data directories and shared install tree are library-owned.                 |
| Port reservation via `resolve_pg_port`                                | Deleted; library port allocation is used.                                                        |
| Direct `postgresql_embedded` and `pg-embed-setup-unpriv` dependencies | Removed; `pgtestkit` is a dev-dependency only.                                                   |
<!-- markdownlint-enable MD058 -->

## Pre-removal lifecycle benchmark

The issue asked for measurements of the retired in-process path against the
library's worker path before deletion. A scratch harness in
`/home/leynos/scratch/pgtestkit-adoption-bench` used `pg-embed-setup-unpriv`
0.7.0 with `postgresql_embedded` 0.22.0 for the old path and `pgtestkit` 0.9.0
with the installed 0.9.0 `pg_worker` for the new path. Both ran the same
lifecycle: bootstrap/setup, start, create a template and apply the repository
migrations, clone a temporary database, run `SELECT current_database()`, drop
the clone, stop, and clean up. Each run used fresh data and install
directories; the warm runs copied a populated `19.0.0` binary cache, and the
cold runs started with an empty cache. However, the old path called
`postgresql_embedded` directly and bypassed `pg-embed-setup-unpriv`'s binary
cache integration, so the paths did not have equivalent cache behaviour and
their totals do not isolate worker-hop overhead. The host reported Rocky Linux
10 (kernel `6.12.0-211.62.1.el10_2.x86_64`), 24 logical CPUs, and 125 GiB RAM;
the runs used uid 1000 (unprivileged) while other agents shared the host and
compile admission had capacity four. The benchmark binary was a dev build with
`opt-level = 1`; root mode was not available on this host and was not measured.
The shared host load is a further limitation of these wall-clock figures and is
why interpretation relies on phase timings as well as totals.

<!-- markdownlint-disable MD058 -->
Table 2: Bootstrap and lifecycle phase timings before and after removing the
in-process harness.
| Mode                        | Run | Wall (s) | Setup (ms)              | Start (ms) | Template (ms) | Clone (ms) | Drop DB (ms) | Stop/shutdown (ms) | Peak descendant RSS (KB) |
| --------------------------- | --- | -------- | ----------------------- | ---------- | ------------- | ---------- | ------------ | ------------------ | ------------------------ |
| Old in-process, warm cache  | 1   | 3.301    | 2722.109                | 108.432    | 138.805       | 70.411     | 29.119       | 101.568            | 95212                    |
| Old in-process, warm cache  | 2   | 3.144    | 2533.203                | 109.319    | 164.538       | 77.645     | 34.853       | 101.721            | 95924                    |
| Old in-process, warm cache  | 3   | 2.705    | 2068.208                | 107.780    | 136.757       | 104.466    | 55.652       | 102.740            | 95268                    |
| New worker path, warm cache | 1   | 1.496    | 573 (start total 966)   | 111        | 178.786       | 78.164     | 32.467       | 165.355            | 91732                    |
| New worker path, warm cache | 2   | 1.624    | 650 (start total 1080)  | 115        | 178.406       | 80.276     | 31.391       | 169.422            | 91352                    |
| Old in-process, cold cache  | 1   | 2.566    | 2039.042                | 109.329    | 138.459       | 66.030     | 30.842       | 101.550            | 95480                    |
| New worker path, cold cache | 1   | 2.824    | 1964 (start total 2361) | 115        | 162.742       | 69.780     | 31.014       | 159.144            | 92656                    |
<!-- markdownlint-enable MD058 -->

Additional observations from the raw runs:

- The new path's warm `pgtestkit::bootstrap_for_tests_with_config_and_env`
  preparation alone took 1.771 ms and 1.892 ms in two runs.
- Every run reported `postmaster_running=false` and `data_dir_exists=false`
  after teardown. No `postgres` processes remained after the benchmark set.
- The old path did not populate the supplied `PG_BINARY_CACHE_DIR` (its cache
  directory remained 4.0 KiB while its install directory was 118 MB): the
  scratch old path called `postgresql_embedded` directly and bypassed
  `pg-embed-setup-unpriv`'s startup cache integration. The new cold run
  populated a 119 MB cache and a 118 MB install; its warm setup then dropped
  from 1964 ms to 573–650 ms. This cache benefit is a property of using the
  library's lifecycle rather than a worker-process overhead measurement.
- Old postmaster RSS was 25,804–26,072 KB and new postmaster RSS was
  25,940–26,060 KB, so the worker did not materially change database memory.
  Host process HWM was about 97–98 MB for the old in-process path and about
  9.2–9.3 MB for the new path because the test process no longer embeds the
  database runtime.
- The explicit start phases were close (old start 107.8–109.3 ms, new start
  111–115 ms), while warm setup totals differed mainly because only the new
  path used the binary cache. Host variation between warm repetitions (old
  setup 2068–2722 ms, new reported start total 966–1080 ms) is also larger than
  the few milliseconds separating the explicit start phases. These figures
  therefore do not isolate worker-hop overhead, and no upstream performance
  investigation was raised from them. Template and clone costs were similar
  across paths.

## Post-adoption verification and performance

### Local verification environment and commands

The post-adoption runs used the same Rocky Linux 10 host
(`6.12.0-211.62.1.el10_2.x86_64`, 24 logical CPUs, 125 GiB RAM, uid 1000) and
the pinned nightly toolchain (`rustc 1.102.0-nightly (852931e6d 2026-12-01)`,
Cargo `1.102.0-nightly`). `pgtestkit` resolved to 0.9.0 with checksum
`be1bf85a822b7a7798c052977ab1936f4a7c945784401cb2a168e02ef46bd5b0`; the
installed setup binary prints `pgtestkit 0.9.0` and its sibling `pg_worker`
passes `make check-pgtestkit-tools`.

The primary local test command was:

```shell
make test \
  PG_BINARY_CACHE_DIR=/home/leynos/scratch/pgtestkit-bench-run/warm-cache \
  TEST_FLAGS="--test postgres --no-fail-fast"
```

The warm cache was a copy of a populated `19.0.0` cache, and nextest ran with
the repository's default profile and no serial test group.

### Behavioural and failure-path results

- **PostgreSQL suite:** 112 tests run, 112 passed, 0 failed, 0 skipped in
  16.612 s wall time. The sum of individual test durations was 272.134 s,
  giving an average of about 16.4 test processes active concurrently on this
  24-CPU host; the longest single test took 3.187 s. The count includes the UTC
  time-zone regression test and excludes the 16 deleted harness unit tests
  (`env_utils`, `shared_dir`, and `worker_helpers`) that made up the
  pre-migration 128-test count.
- **Initial parallel failure and fix:** The first post-adoption suite run
  failed `concurrent_execute_turn_creates_single_active_session` because the
  second call arrived after the first call had activated its session and so
  legitimately reused it instead of returning `ActiveSessionConflict`. This
  latent timing race existed in the test but was hidden by the serial test
  group. The test now pauses the first call's runtime session creation on a
  `Notify` barrier so the second call deterministically races a committed
  reservation; it asserts the same single winner, single conflict, single
  active row, and matching session ID. The rerun passed all 112 tests. The
  repository-level reservation-conflict tests remain in place.
- **Fresh extraction cache and Diesel UTC connection:** With newly created
  empty `PG_BINARY_CACHE_DIR` and `PG_EMBED_ROOT` directories, the command
  `make test PG_BINARY_CACHE_DIR=<fresh> TEST_FLAGS="--test postgres
  postgres_connection_accepts_utc"`
  passed in 21.564 s. The run downloaded and extracted a 119 MB binary cache,
  installed a 118 MB PostgreSQL tree, ran `initdb`, applied the repository
  Diesel migrations through the template callback, and passed the
  `SET TIME ZONE 'UTC'` connection test. After the process exited, no
  `postgres` process remained and the cluster data directory was removed; only
  the documented `.lock`, `.pgpass`, and `.claim-guard` files remained under
  the root.
- **Worker absence and version drift:** With a `PATH` lacking `pgtestkit`,
  `make check-pgtestkit-tools` exits 2 with
  `pgtestkit not found; run: make prepare-pg-worker ...`. A fake
  `pgtestkit 0.8.0` exits 2 with the Cargo.lock 0.9.0 mismatch message. A
  `PG_EMBEDDED_WORKER` outside the setup binary's resolved directory exits 2
  with the sibling-path message. A missing `.pgtestkit-install` stamp exits 2
  with the missing-metadata message. With the real pair installed,
  `make prepare-pg-worker` exits 0 and reports that the pinned tools are
  already installed; `make warm-postgres` exits 0 against the warm cache.
- **Worker identity and binding:** `make test` exports the resolved
  `PG_EMBEDDED_WORKER` path, so a stale `target/debug/pg_worker` beside the
  test executable cannot shadow the verified `PATH` worker; the workflow
  contract test models pgtestkit's lookup order with a stale local worker and a
  valid `PATH` worker. `make prepare-pg-worker` installs through an explicit
  `cargo binstall --root` and writes `.pgtestkit-install` beside those
  installed binaries with format version `2`, the locked version, and SHA-256
  digests of both. Replacing `pg_worker` in the same directory makes
  `make check-pgtestkit-tools` exit 2 with the metadata-mismatch message, and
  the next `make prepare-pg-worker` reinstalls the release pair and rewrites
  the stamp. A separate fixture puts a fake `pgtestkit 0.9.0` and stale sibling
  in an earlier `PATH` directory while binstall installs into another root;
  `make prepare-pg-worker` stamps only the install-root pair, fails because
  `PATH` still selects the shadowing pair, and passes once that shadowing pair
  is removed. Another fixture places a matching pre-format legacy stamp beside
  that shadowing pair: `make check-pgtestkit-tools` rejects the missing format
  marker, `make prepare-pg-worker` installs and stamps the root pair instead of
  skipping, and the check passes after the shadowing pair is removed.
- **Shutdown and cleanup:** Repeated local runs, including the full 112-test
  parallel suite and the fresh-root test, left no `postgres` processes and no
  cluster data directories. Exited processes leave their per-cluster `.lock` and
  `.pgpass` files until the next bootstrap, as documented; subsequent
  bootstraps removed the previous process's files.
- **Interrupted run:** A direct sequential run of the compiled `postgres` test
  binary used a unique `PG_EMBED_ROOT` under `/tmp/pgtestkit-interrupt-verify`
  and the warm cache. While a live postmaster PID `2233003` was recorded in
  `data/2232563-1797713410945729959-0/postmaster.pid`, the test process was
  force-killed with `SIGKILL`. Immediately after the kill, `ps` showed the
  postmaster as a defunct process and `postmaster.pid` had been removed, while
  the data directory and its per-process `.lock` and `.pgpass` files remained.
  After a bounded wait, no `postgres` or `pg_worker` process remained for that
  root; the orphan watcher had stopped the server. Re-running
  `postgres::cluster::timezone_tests::postgres_connection_accepts_utc` against
  the same root and cache passed (1 passed in 0.83 s), removed the stale
  `2232563-...` data directory, and left only the new exited process's `.lock`
  and `.pgpass` files and `.claim-guard`; no postmaster remained.
- **Privilege modes:** Unprivileged execution was exercised throughout. The
  root-to-`nobody` branch was exercised on the same Rocky Linux 10 host through
  `podman unshare`, which provided euid 0 in a rootless user namespace with a
  mapped subordinate UID for `nobody` (UID 65534 in the namespace). With
  `PG_EMBED_ROOT=/tmp/pgtestkit-root-verify/embed`, a warm copied cache, and
  `PG_EMBEDDED_WORKER=/tmp/pgtestkit-root-verify/bin/pg_worker`, the test
  `postgres::cluster::timezone_tests::postgres_connection_accepts_utc` passed 1
  test in 2.09 s. `ps` inside the namespace recorded the `pg_worker` and
  `postgres` processes as UID 65534 (`nobody`); after the run no `postgres` or
  `pg_worker` process remained, the cluster data directory was removed, and the
  shared install tree remained. This is a rootless user-namespace root path,
  not a host-wide root login; no host-wide root login was available on the
  uid-1000 development host. No library gap was found in either run.

### Performance comparison and interpretation

- The pre-migration serial suite ran 128 tests in 148.279 s (1.158 s per test
  sequentially). The post-adoption parallel suite ran 112 tests in 16.612 s
  wall time with about 16.4-way average concurrency. The suite includes 16
  fewer harness-only unit tests and is no longer serialized, so the wall-time
  difference measures the combined effect of deleting the harness and restoring
  parallelism, not a like-for-like library speedup. It demonstrates that the
  per-cluster data-directory design removes the old single-slot bottleneck
  without port or lock errors.
- The pre-removal lifecycle benchmark (table above) does not isolate worker
  overhead: the retired in-process path bypassed the library's binary-cache
  integration, so it spent 2068-2722 ms in setup against 573-650 ms for the new
  path, a difference attributable to cache behaviour rather than the worker
  hop. The explicit start phases were similar (107.8-109.3 ms old versus
  111-115 ms new), while postmaster RSS was unchanged at about 26 MB. The new
  warm path took 1.496-1.624 s wall versus 2.705-3.301 s for the old path, but
  that total also includes the cache difference. The fresh-cache run's extra
  time is dominated by downloading/extracting a 119 MB cache and installing the
  118 MB tree; warm setup then drops to 573-650 ms.
- Resource observations: `/var/tmp/pg-embed-1000` held a 546 MB shared install
  tree and per-process slots; the default binary cache under
  `~/.cache/pg-embedded/binaries` was 380 MB before this work, and each fresh
  cache/install pair measured 119 MB/118 MB. No leftover postmaster or cluster
  data directory was found after teardown.
- **Unmeasured or limited:** CI lane durations and worker-install time on the
  GitHub-hosted runners are recorded in the pull-request run rather than from
  this loaded developer host. Host-wide root performance, cold network time
  under CI bandwidth, and long-running suite memory across multi-core hosts
  other than this one remain unmeasured.

### Local gate results

All local commit gates were run sequentially from the migrated worktree on the
same host and host toolchain:

- `make fmt` and `make check-fmt` pass (Rust formatting and `mdtablefix`).
- `make lint` exits 0. It runs `make interrogate` (196 definitions, 100%
  documented), `make test-workflow-contracts` (43 passed, including the
  `pgtestkit_tools_test.py` cases, the separate shadowing/install-root fixture,
  and the legacy-stamp rejection case), `make yamllint`, `make actionlint`,
  `cargo doc --no-deps`,
  `cargo clippy --all-targets --all-features -- -D warnings`,
  `whitaker --all -- --all-targets --all-features`, and `make spelling` (the
  generated `typos.toml` was unchanged).
- `make markdownlint` and `make nixie` pass.
- `make test` exits 0 with the default `TEST_FLAGS`
  (`--all-targets --all-features`) and the warm binary cache: 1132 tests across
  23 binaries, 1132 passed, 0 failed, 1 skipped (a pre-existing `#[ignore]`
  test in `src/message/tests/models_tests.rs`), 23.191 s wall time on the
  repaired target directory; the `make test` command exported the verified
  `PG_EMBEDDED_WORKER` path. The 112 `postgres` tests that actually connected to
  `PostgreSQL` are the suite recorded above.
- After the full run no `postgres` process remained; `/var/tmp/pg-embed-1000`
  contained only the shared install tree and per-process `.lock` and `.pgpass`
  files for exited processes, with no cluster data directories.

## API flexibility

`pgtestkit` 0.9.0 exposes several independent composition levels, which suited
the repository's test architecture:

- `PgEnvCfg` and `TestBootstrapConfig` are public data/builders for version
  requirements, data and runtime directories, binary cache, worker binary,
  cleanup mode, timeouts, and runtime preflight. They allow a caller to control
  the environment without process mutation.
- `bootstrap_for_tests_with_env`, `bootstrap_for_tests_with_config_and_env`,
  `TestCluster::new_with_*_env`, and the `start_async_*` family accept an
  injected `MapEnv` through the re-exported `pgtestkit::ortho_config` types.
  `pgtestkit::fixtures` re-exports the documented fixtures instead of requiring
  the hidden `test_support` module.
- `ClusterHandle` is `Send + Sync` and separates lifecycle ownership from the
  database helper surface. `TestClusterConnection` exposes host, port,
  superuser, password, `.pgpass`, metadata snapshot, and database URL
  construction without exposing internal settings types.
- `ensure_template_exists` accepts a setup callback that receives the database
  name, so repository migrations remain owned by this crate. The callback's
  return type is `BootstrapResult<()>`, which was sufficient with a small
  `eyre::Report` conversion from the Diesel migration error.
- `TemporaryDatabase` stores only the database name and URLs, so the guard does
  not borrow the cluster and can outlive a connection helper call.
- The optional `async-api` and `diesel-support` features are off by default;
  the crate builds with only the features a consumer needs, and the dev-only
  dependency did not add a normal runtime dependency.

Boundaries that constrained the design:

- `TestCluster` is `!Send` because its guard owns a runtime, so it does not fit
  a long-lived shared fixture across async tasks or `rstest` timeouts. The
  shared `ClusterHandle` does fit, and `TestCluster` remains useful for a
  dedicated cluster in a synchronous test.
- The shared singleton supports one initialized cluster configuration per
  process. Supplying a different explicit `TestBootstrapConfig` through
  `shared_cluster_handle_with` reports a configuration conflict rather than
  creating a second cluster; tests with incompatible requirements need separate
  processes or a separate `TestCluster`.
- The public shared-cluster API has ambient `shared_cluster_handle()` and
  configuration-driven `shared_cluster_handle_with(config)`, but no public
  shared-cluster constructor taking an injected environment (`_in` helpers are
  hidden). The ambient fixture still reads process environment internally for
  worker staging and configuration, although tests themselves no longer mutate
  it. The explicit `TestCluster`/bootstrap constructors provide the
  injected-environment seam when a test needs it.
- The async API covers cluster lifecycle only in v0.9.0. Database and template
  helpers and temporary-database cleanup remain blocking, so an async suite
  needs the shared `spawn_blocking` and drop-offload seam documented in
  [upstream #515](https://github.com/leynos/pg-embed-setup-unpriv/issues/515).
- There is no public cache warm-up function and no cross-process shared
  cluster; see
  [upstream #519](https://github.com/leynos/pg-embed-setup-unpriv/issues/519)
  and
  [upstream #517](https://github.com/leynos/pg-embed-setup-unpriv/issues/517).

## API ergonomics

- **Discoverability and naming.** The v0.9.0 migration guide and users' guide
  make the rename to `pgtestkit` clear, and `pgtestkit::fixtures` is an obvious
  public entry point. The difference between `TestCluster`, `ClusterHandle`,
  and the shared fixtures is explained. Less discoverable details required
  source inspection: the shared fixture's ambient worker staging, the blocking
  runtime behaviour of database helpers, and the duplicate cleanup in the
  consuming drop methods.
- **Provisioning.** `cargo binstall pgtestkit@<version>` is a one-command
  install that supplies both binaries, and the release archive's `pg_worker` is
  matching. The guide clearly states that the library dependency does not
  install the worker. Version alignment is awkward because `pg_worker` has no
  version query, which forced the sibling-directory check described in
  [upstream #522](https://github.com/leynos/pg-embed-setup-unpriv/issues/522).
  The setup-only CLI's worker requirement at the setup lifecycle, rather than
  at unprivileged preparation, is another ergonomic rough edge
  ([upstream #526](https://github.com/leynos/pg-embed-setup-unpriv/issues/526)).
- **Connecting.** `connection().database_url(name)` produces URLs accepted by
  both Diesel and the blocking `postgres` client; metadata accessors and the
  `.pgpass` path are straightforward. Per-cluster ephemeral ports remove the
  repository's old port-reservation code entirely.
- **Injecting configuration.** `PgEnvCfg`, `TestBootstrapConfig`, `MapEnv`, and
  the `*_with_env` constructors are coherent and avoid unsafe process
  environment writes. `with_worker_binary` and `with_runtime_preflight` are
  clear builder names. The absent public shared-with-env constructor is a minor
  asymmetry with the per-cluster constructors.
- **Cleanup.** `ensure_template_exists` and `temporary_database_from_template`
  express the intended template and RAII model well. In 0.9.0, however, direct
  cleanup calls run twice
  ([upstream #542](https://github.com/leynos/pg-embed-setup-unpriv/issues/542)),
  and `TemporaryDatabase::Drop` panics in an async runtime because it enters a
  blocking client runtime
  ([upstream #515](https://github.com/leynos/pg-embed-setup-unpriv/issues/515)).
  The migration therefore relies only on `Drop`, offloaded to a fresh OS
  thread, and does not call the consuming methods.
- **Error handling.** `BootstrapError` preserves a `color_eyre::Report` and
  classifies failures with `BootstrapErrorKind`; this is useful for diagnostics
  and retry decisions. In this repository, converting Diesel migration errors
  into the template callback's `BootstrapResult<()>` required an explicit
  `eyre::Report::new` bridge because the helpers return the crate's opaque
  report type rather than a generic error. The bridge is small and keeps the
  error chain.
- **Testing fit.** The documented `rstest` fixtures, `shared_cluster_handle`,
  `ClusterHandle`, and `MapEnv` fit the repository's `rstest`/`rstest-bdd` test
  layout; the existing fixtures keep their names and return `Result`. Nextest's
  process-per-test model works with per-cluster data directories and removed
  the serial test group, at the cost of per-process bootstrap/template work
  while #517 remains open. `rstest` timeout attributes cannot be used with the
  `!Send` `TestCluster`, but the shared handle avoids that constraint.
- **Before and after.** The old fixture required a local `ManagedCluster`,
  `EnvVarGuard`, port resolution, pinned `PG_DATA_DIR`/`PG_RUNTIME_DIR`,
  `OnceCell`, and a local template mutex before a test could call
  `cluster.temporary_database_from_template(...).await?`. The new fixture is a
  single `postgres_cluster` result over `&'static ClusterHandle`, and tests use
  the library API through one named helper:

  ```rust
  // Before: local ManagedCluster lifecycle and template mutex.
  let (temp_db, repo) = setup_repository(cluster).await?;

  // After: documented pgtestkit template and clone APIs through the shared seam.
  ensure_template(cluster).await?;
  let temp_db = temporary_database_from_template(
      cluster,
      &format!("test_{}", Uuid::new_v4()),
      TEMPLATE_DB,
  )
  .await?;
  ```

  The test-visible code stayed almost unchanged; `setup_repository` and the
  context structs encapsulate the new seam so domain tests do not need to know
  about runtime offloading or the retired local harness.

## Engineering outcomes

### Code and dependency changes

Harness and infrastructure source changes (excluding vendored guides and the
lockfile):

- Removed 1,757 lines from deleted local worker, cluster, environment, port,
  template, and locator modules: `src/bin/pg_worker.rs` (371),
  `src/bin/pg_worker/tests.rs` (299), `src/worker.rs` (57),
  `tests/postgres/cluster/env_utils.rs` (277),
  `tests/postgres/cluster/shared_dir.rs` (159),
  `tests/postgres/cluster/worker_helpers.rs` (324),
  `tests/postgres/cluster/fs_utils/mod.rs` (101), `tests/test_helpers/mod.rs`
  (66), and `tests/worker_locator.rs` (103).
- The rewritten `tests/postgres/cluster/mod.rs` is 155 lines, down from 383;
  `tests/postgres/helpers.rs` is 271 lines, down from 281. The migration was
  net negative across harness code even after adding the blocking and drop
  shims and the worker Makefile targets.
- Removed normal dependencies `pg-embed-setup-unpriv`, `postgresql_embedded`,
  `cap-std` (moved to dev-dependencies), and target-specific `nix` and
  `camino`; removed dev-dependency `once_cell`. Added `pgtestkit` 0.9.0 as a
  dev-dependency. `camino` remains a dev-dependency for existing file-contract
  tests, and `cap-std` remains a dev-dependency for the same tests.
- `ortho_config` moved from 0.9.0 to 0.12.0 in the lock through `pgtestkit`;
  `json5` and `ortho_l10n` were added to the lock, and the
  `pg-embed-setup-unpriv` package disappeared. `postgresql_embedded` 0.22.0
  remains in the lock as a transitive dependency of `pgtestkit`, not as a
  direct dependency. The feature-forcing behaviour noted in #531 was observed:
  `pgtestkit` enables its format features and resolves `json5` in this
  repository even though the application does not configure JSON5.

### Migration effort and difficulties

The largest engineering effort was understanding runtime and drop semantics
that are not visible from the primary API signatures:

- The synchronous `TestCluster` constructors create and own a Tokio runtime, so
  the shared fixture must run on a non-runtime OS thread to avoid nested
  runtime panics.
- `pgtestkit` 0.9.0's database and template helpers use a blocking `postgres`
  client that starts its own current-thread runtime, and its
  `TemporaryDatabase::Drop` calls the same path. Tokio worker threads and
  current-thread test runtimes mark the thread as entered, so these calls panic
  unless moved to `spawn_blocking` or a fresh OS thread. This was confirmed
  from the `postgres` client source and the Tokio runtime entry semantics, and
  handled by the two shared shims.
- The library's consuming `drop_database` and `force_drop` methods invoke
  cleanup in `Drop` after doing it explicitly. Avoiding those methods and
  relying on a single `Drop` was necessary for correct cleanup; the defect is
  reported upstream as
  [#542](https://github.com/leynos/pg-embed-setup-unpriv/issues/542).
- Because `pg_worker --version` fails in v0.9.0 (#522), version alignment uses
  the setup binary's version, sibling co-location and executable checks, and a
  format-`2` `.pgtestkit-install` stamp recording the locked version and
  SHA-256 digests of both binaries after the release install. `make test` also
  exports the verified worker path as `PG_EMBEDDED_WORKER`, because with that
  override unset the library resolves `CARGO_BIN_EXE_pg_worker` or a stale
  `target/debug/pg_worker` beside the test executable instead of the verified
  worker on `PATH`.
- Removing `pg-embed-setup-unpriv` removed its bundled `pq-sys` link path for
  Diesel, so CI needed `libpq-dev` and the documentation needed to state that
  Diesel now links the system `libpq`.
- Runtime preflight requirements forced the `coverage-main` runner from
  `ubuntu-latest` to `ubuntu-24.04` and explicit runtime packages in both
  workflows.
- Removing the serial test group exposed a timing-dependent assertion in
  `concurrent_execute_turn_creates_single_active_session`: a second call that
  arrived after activation could legitimately reuse the active session instead
  of conflict. The test now uses a small paused-runtime barrier with a bounded
  wait and early task-completion check so the reservation conflict is
  deterministic and a first-call failure is reported promptly.
- No new upstream abstractions or speculative local APIs were added: the only
  local abstractions are the shared blocking seam and the guard wrapper, each
  documented against an open upstream issue.

### Retained debt and limits

- The blocking seam and drop-offload wrapper remain until upstream #515
  provides async database/template helpers and an async drop path.
- Cross-process cluster sharing is not provided by v0.9.0 (#517). Under
  nextest's process-per-test model, each test process still bootstraps its own
  cluster and creates its own template; the suite no longer serializes tests,
  but it pays per-process bootstrap work.
- Worker version alignment relies on `pgtestkit --version`, sibling checking,
  and the install stamp's binary digests until #522 provides a worker version
  query.
- The warm-up target uses the setup-only CLI, which requires a worker for its
  setup lifecycle even though it does not start a server (#526); it therefore
  depends on `check-pgtestkit-tools` first.
- Root privilege execution was exercised only through a rootless user
  namespace (`podman unshare`), which reaches pgtestkit's root-to-`nobody`
  branch; a host-wide root login was not available on the uid-1000 development
  host.
- CI coverage timings could only be compared after the change reached the
  remote lane; see the post-adoption section for what was observed and what
  remains unverified.

## Upstream recommendations

Each recommendation states the observed problem and evidence, the affected
surface, a minimal reproduction or command, impact and priority, a non-overfit
direction, and the tracking issue.

### [#542](https://github.com/leynos/pg-embed-setup-unpriv/issues/542): make consuming temporary-database drop methods single-shot

- **Observed problem:** `TemporaryDatabase::drop_database(self)` calls
  `self.try_drop()` and then drops `self`, whose `Drop` implementation calls
  `try_drop()` again; `force_drop(self)` terminates connections and drops the
  database explicitly, then `Drop` calls `try_drop()` a second time. The second
  attempt always targets an already-dropped database (or, if another database
  with the same name is created concurrently, could drop that one), and logs a
  spurious warning on the normal success path.
- **Evidence:** `src/cluster/temporary_database.rs` in `pgtestkit` 0.9.0:
  `drop_database` returns `self.try_drop()` without preventing `Drop`;
  `force_drop` returns `Ok(())` after `batch_execute` and still runs
  `Drop::drop`; `Drop::drop` unconditionally calls `self.try_drop()`.
- **Affected surface:** `ClusterHandle::connection()` /
  `TestClusterConnection` / `TestCluster` temporary-database guards and their
  public `drop_database` and `force_drop` methods; documentation in the users'
  guide's "Automatic cleanup with TemporaryDatabase" section.
- **Minimal reproduction:** With a cluster running, create any temporary
  database, then call `temp.drop_database()?` and observe the duplicate admin
  connection and `failed to drop temporary database` warning from the implicit
  `Drop`. The same double attempt occurs with `temp.force_drop()?`.
- **Impact and priority:** Low-to-medium bug. The common path still returns
  success and the warning is harmless, but it performs an extra admin
  connection and `DROP DATABASE` attempt, and a concurrent name reuse could be
  destructive.
- **Non-overfit direction:** Make consuming cleanup single-shot (for example,
  hold the guard in an `Option` and clear it in `drop_database`/`force_drop`,
  or consume with `ManuallyDrop`/equivalent), add a test that observes a single
  admin connection or no duplicate drop error, and cover both explicit methods.
  Coordinate with the async drop design in #515.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/542>.

### #515: add async database and template helpers, and document blocking restrictions

- **Observed problem:** `ensure_template_exists`,
  `temporary_database_from_template`, `TemporaryDatabase::Drop`, and the
  connection helpers use a blocking `postgres` client whose internal
  `Runtime::block_on` panics when called from a Tokio worker or current-thread
  test runtime. The async API only covers cluster lifecycle.
- **Evidence:** The migration required a shared `spawn_blocking` wrapper
  (`run_blocking`) and a fresh OS thread for `TemporaryDatabase::Drop`; direct
  calls from `#[tokio::test]` worker threads panic with "Cannot start a runtime
  from within a runtime". The users' guide's async section documents only
  `start_async`/`stop_async`.
- **Affected surface:** `ClusterHandle`/`TestClusterConnection` template and
  temporary-database methods, `TemporaryDatabase` cleanup, and the users' guide
  async section.
- **Minimal reproduction:** In a `#[tokio::test]` (or multi-thread runtime
  worker), call `handle.temporary_database_from_template("x", "template")` or
  drop a `TemporaryDatabase` guard and observe the nested-runtime panic.
- **Impact and priority:** Medium; every async adopter needs the same
  workaround, and the failure is a panic rather than a typed error.
- **Non-overfit direction:** Add async counterparts for template creation and
  temporary database creation/drop (with explicit `drop_async`), make template
  setup callbacks async-capable or clearly blocking, and document the blocking
  helper restriction plus the `spawn_blocking` pattern until the async API is
  available.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/515>.

### #522: expose a version query for pg_worker or document sibling checking

- **Observed problem:** The release archive contains both `pgtestkit` and
  `pg_worker`, but `pg_worker --version` and `--help` fail with
  `InvalidArgs("unknown operation ...")`. Consumers cannot compare the worker's
  version to the library version directly.
- **Evidence:** Running `pg_worker --version` against the 0.9.0 release binary
  returns the invalid-arguments error; `pgtestkit --version` prints
  `pgtestkit 0.9.0`. This repository's `check-pgtestkit-tools` therefore checks
  the setup binary version and requires `pg_worker` to be an executable sibling
  in the same resolved directory, as also suggested by #522.
- **Affected surface:** `pg_worker` CLI, release archive contents, worker
  provisioning documentation, and consumer CI checks.
- **Minimal reproduction:** Run `pg_worker --version`; observe exit failure.
- **Impact and priority:** Low documentation/ergonomics issue with a practical
  safety consequence: a stale worker on `PATH` or `PG_EMBEDDED_WORKER` cannot
  be detected by a version string.
- **Non-overfit direction:** Add a `--version` query to `pg_worker` matching
  the setup binary, or document the sibling-directory check and make the
  release archive's co-location guarantee explicit.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/522>.

### #517 and #519: cross-process sharing and a reusable cache warm-up helper

- **Observed problem:** Under nextest's per-test process model, each process
  bootstraps a cluster and creates a template. v0.9.0 does not share a cluster
  across processes; the library provides per-cluster data directories and
  installation locking but no cross-process shared handle. The setup-only CLI
  is the only documented way to warm the binary cache, and it requires a
  throwaway data and runtime directory setup.
- **Evidence:** The pre-migration `nextest` single-slot group was removed and
  the suite passes with per-process clusters, but each process still pays
  bootstrap/template cost. `make warm-postgres` in this repository wraps the
  CLI with temporary directories and an assertion on `PG_BINARY_CACHE_DIR`.
- **Affected surface:** shared-cluster fixtures, binary cache integration, and
  nextest/Docker CI patterns.
- **Minimal reproduction:** Run a multi-test `postgres` binary under nextest
  and observe separate data-directory slots and template creation per process.
- **Impact and priority:** Medium performance/ergonomics issue for large
  nextest suites; no correctness failure.
- **Non-overfit direction:** Investigate a supported cross-process shared
  cluster with explicit ownership/cleanup, and export a reusable warm-cache
  helper that does not require callers to invent throwaway paths.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/517>
  and <https://github.com/leynos/pg-embed-setup-unpriv/issues/519>.

### #526 and #520: worker requirements for setup-only CLI and non-inherited PATH

- **Observed problem:** The setup-only `pgtestkit` CLI does not start a server,
  yet its setup lifecycle requires `pg_worker`. Preparation differs by
  privilege: unprivileged preparation selects in-process mode and can succeed
  without a worker, whereas root preparation on platforms that support
  privilege dropping reports a missing worker up front. When no worker is
  found, the diagnostic depends on that path, and the guide's prerequisite does
  not cover non-login launchers that do not inherit `PATH` or make the
  missing-worker hint actionable.
- **Evidence:** The release archive supplies `pg_worker`; this repository's
  warm target runs `check-pgtestkit-tools` first, which separately requires an
  executable sibling `pg_worker` in the setup binary's resolved directory, and
  CI installs both binaries into the same `~/.cargo/bin` directory. The
  upstream guide's CLI section notes `run()` prepares the installation but does
  not spell out the lifecycle worker requirement and failure hint. Source
  inspection of v0.9.0 and v0.9.1 shows `determine_execution_mode` requires a
  worker for root preparation on platforms that support privilege dropping and
  selects in-process mode for unprivileged preparation without one;
  `setup_postgres_only` then calls `require_worker`, which rejects in-process
  mode when a lifecycle operation runs. Running the v0.9.1 CLI as an
  unprivileged user with a stripped `PATH` reports the lifecycle
  `pg_worker binary not found` error, which says that every cluster lifecycle
  operation requires a worker.
- **Affected surface:** `pgtestkit` CLI, troubleshooting documentation, and
  worker discovery.
- **Minimal reproduction:** As root on a platform that supports privilege
  dropping, run `pgtestkit` with no `PG_EMBEDDED_WORKER` and no `pg_worker` on
  a stripped `PATH`; preparation reports the missing-worker error. As an
  unprivileged user, the same command passes preparation and then reports the
  lifecycle `pg_worker binary not found` error. Starting a server later
  requires a worker in either mode.
- **Impact and priority:** Low documentation/ergonomics.
- **Non-overfit direction:** Document the CLI's lifecycle worker requirement,
  the root-versus-unprivileged preparation distinction, and the
  non-inherited-PATH setup (or make the CLI avoid the worker when no lifecycle
  operation is needed) and improve the missing-worker error.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/526>
  and <https://github.com/leynos/pg-embed-setup-unpriv/issues/520>.

### #531: gate ortho_config format features behind pgtestkit features

- **Observed problem:** `pgtestkit` 0.9.0 forces `ortho_config`'s JSON5, YAML,
  and TOML format features, so the lock resolves `json5` and `ortho_l10n` even
  for repositories that only use the environment configuration path.
- **Evidence:** The migration's lock update added `json5` 1.3.8 and
  `ortho_l10n` 0.12.0 while updating `ortho_config` from 0.9.0 to 0.12.0; no
  project code uses JSON5.
- **Affected surface:** `pgtestkit` Cargo features and transitive dependency
  footprint.
- **Minimal reproduction:** Resolve a project depending only on `pgtestkit`
  0.9.0 and inspect `Cargo.lock` for `json5` and `ortho_l10n`.
- **Impact and priority:** Low-to-medium dependency-footprint issue; no
  behavioural defect observed.
- **Non-overfit direction:** Gate format features behind `pgtestkit`'s own
  feature flags and use only the environment-source features by default.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/531>.

### #534: archive-version-specific Ubuntu 26.04 gap

- **Observed problem:** The guide's supported-host table marks Ubuntu 26.04
  unsupported with "None available", but the missing `libxml2.so.2` problem
  depends on the PostgreSQL archive version; newer 18.6.1+ bundles include the
  library. The repository's CI moved `coverage-main` from `ubuntu-latest` to
  `ubuntu-24.04` to match the documented supported image.
- **Evidence:** The vendored guide's "Supported host images" section and
  upstream #534; runtime preflight failure on Ubuntu 26.04 archives lacking
  `libxml2.so.2`.
- **Affected surface:** Host compatibility docs and release archive content.
- **Minimal reproduction:** Run the runtime preflight against a bundled
  PostgreSQL archive on Ubuntu 26.04.
- **Impact and priority:** Low documentation issue; actionable for consumers
  choosing runner images.
- **Non-overfit direction:** Document the archive-version dependency per
  supported host or publish archives with consistent runtime dependencies.
- **Tracking:** <https://github.com/leynos/pg-embed-setup-unpriv/issues/534>.

### Upstream issues consulted but not raised again

Issues [#516](https://github.com/leynos/pg-embed-setup-unpriv/issues/516)
(constructor retries and slot-contention typing),
[#518](https://github.com/leynos/pg-embed-setup-unpriv/issues/518)
(incompatible reused data-directory diagnosis),
[#521](https://github.com/leynos/pg-embed-setup-unpriv/issues/521)
(`ensure_worker_env` removal),
[#523](https://github.com/leynos/pg-embed-setup-unpriv/issues/523) (resolver
smallvec RC),
[#524](https://github.com/leynos/pg-embed-setup-unpriv/issues/524) (upgrade
index), and [#525](https://github.com/leynos/pg-embed-setup-unpriv/issues/525)
(`hash_directory` exposure) were reviewed during the migration. The adoption
did not require new workarounds for them beyond the documented fixture and
worker checks above.

## Addendum: branch ships v0.9.1

The branch now ships `pgtestkit` v0.9.1. The v0.9.0 measurements and findings
above remain the historical adoption record. v0.9.1 removes the YAML
configuration parser, which drops `serde-saphyr` and `smallvec` 2.x from
`Cargo.lock`, exposes JSON5 and TOML as crate features, adds
injected-environment shared-cluster constructors, and repairs binary cache
entries missing UTC time-zone files. The blocking database and
temporary-database cleanup shims remain because upstream #515 is not part of
v0.9.1. The v0.9.0 measurements above are the historical evidence of record for
this branch. The root check was repeated on v0.9.1 on 2026-12-24 through
`podman unshare` against the current test binary: with the locked 0.9.1
`pg_worker` and a warm copied `19.0.0` cache,
`postgres::cluster::timezone_tests::postgres_connection_accepts_utc` passed 1
test in 1.10 s. `ps` inside the namespace recorded the `pg_worker` and
`postgres` processes as UID 65534 (`nobody`); after the run no `postgres` or
`pg_worker` process remained, the cluster data directory was removed, and the
shared install tree remained. The interrupted-run and benchmark results were
not repeated on v0.9.1 and remain unverified, with the benchmark not isolating
worker overhead.

## Related issues and closure

- [Corbusier #330](https://github.com/leynos/corbusier/issues/330) is the
  adoption issue; this postmortem and the pull request are linked from it.
- [Corbusier #7](https://github.com/leynos/corbusier/issues/7) tracks the
  original `pg-embedded-setup-unpriv` integration and can be closed once the
  migration merges.
- [Corbusier #176](https://github.com/leynos/corbusier/issues/176) covers the
  broader ambient-environment boundary. This migration removes the PostgreSQL
  worker and test environment mutation; the remaining application-startup sites
  stay tracked there.
- [Corbusier #177](https://github.com/leynos/corbusier/issues/177) tracks
  prebuilt worker installation and version alignment. This migration delivers
  the `pgtestkit` release-archive install and `check-pgtestkit-tools` check;
  the issue should be updated to reference the renamed package.
- [Corbusier #178](https://github.com/leynos/corbusier/issues/178) tracks
  serializing bootstraps rather than tests and using shared cluster/template
  APIs; it can be closed once the migration merges and the suite passes.
- [Corbusier #310](https://github.com/leynos/corbusier/issues/310) was closed
  as not planned after tracking the transitive `ortho_config` upgrade; this
  migration delivers `ortho_config` 0.12.0 through `pgtestkit`.
