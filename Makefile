.PHONY: help all clean test typecheck build release lint yamllint actionlint fmt check-fmt markdownlint spelling test-workflow-contracts audit-exceptions audit-exceptions-test audit-commands-test nixie local-k8s-up local-k8s-down local-k8s-status local-k8s-logs frontend-install frontend-dev frontend-lint frontend-typecheck frontend-docs-check frontend-test frontend-test-a11y frontend-localizability frontend-semantic frontend-e2e audit audit-node rust-audit interrogate check-pgtestkit-tools prepare-pg-worker warm-postgres

TARGET ?= corbusier

CARGO ?= $(shell command -v cargo 2>/dev/null || printf '%s/.cargo/bin/cargo' "$$HOME")
WHITAKER ?= $(shell command -v whitaker 2>/dev/null || \
	if [ -x "$$HOME/.local/share/whitaker/whitaker" ]; then \
		printf '%s/.local/share/whitaker/whitaker' "$$HOME"; \
	elif [ -x "$$HOME/.local/bin/whitaker" ]; then \
		printf '%s/.local/bin/whitaker' "$$HOME"; \
	else \
		printf '%s/.cargo/bin/whitaker' "$$HOME"; \
	fi)
# `make fmt` and `make check-fmt` call mdtablefix directly. `--git` selects the
# Markdown files Git tracks and `--include-untracked` adds the untracked files
# Git does not ignore, so a new document is formatted before it is staged.
# Both modes need mdtablefix 0.6.0 or later; CI pins the version at the
# install-mdtablefix step.
MDTABLEFIX ?= mdtablefix
MDTABLEFIX_SELECT = --git --include-untracked
MDTABLEFIX_RULES = --wrap --renumber --breaks --ellipsis --fences
BUN ?= bun
BUILD_JOBS ?=
RUST_FLAGS ?= -D warnings
RUSTDOC_FLAGS ?=
CARGO_FLAGS ?= --all-targets --all-features
CLIPPY_FLAGS ?= $(CARGO_FLAGS) -- $(RUST_FLAGS)
TEST_FLAGS ?= $(CARGO_FLAGS)
MDLINT ?= $(shell command -v markdownlint-cli2 2>/dev/null || printf '%s' "$$HOME/.bun/bin/markdownlint-cli2")
NIXIE ?= nixie
TYPOS_CONFIG_BUILDER_VERSION ?= v0.1.3
TYPOS_CONFIG_BUILDER := uv tool run --python 3.14 --from \
	"git+https://github.com/leynos/typos-config-builder.git@$(TYPOS_CONFIG_BUILDER_VERSION)" \
	typos-config-builder
# The workflow contracts are pytest modules with one YAML dependency. Both are
# pinned, and bytecode is not written: a mutation run that edits a module can
# otherwise execute a stale `.pyc` whose mtime and size match the edit.
WORKFLOW_PYTEST ?= PYTHONDONTWRITEBYTECODE=1 $(UV_GATE) tool --python 3.14 --from 'pytest==9.0.2' --with pyyaml==6.0.3 -- pytest
# The validator for dated Rust audit exceptions. A variable so the command
# tests can stand in for it and prove `rust-audit` runs it first.
AUDIT_EXCEPTIONS ?= $(UV_GATE) script -- scripts/rust_audit_exceptions.py
# The audit-exception rule's tests need pytest alone.
AUDIT_PYTEST ?= PYTHONDONTWRITEBYTECODE=1 $(UV_GATE) tool --python 3.14 --from 'pytest==9.0.2' -- pytest
FRONTEND_DIR ?= frontend-pwa
FRONTEND_INSTALL_FLAGS ?=

# Every uv call goes through the vendored helper, which cleans the environment,
# uses the global uv cache, runs offline first and goes online at most once. See
# https://github.com/leynos/shared-actions/tree/main/uv_gate for the contract.
# Called directly: typos-config-builder at a release tag, which the spelling
# baseline requires.
UV_GATE ?= python3 scripts/uv_gate.py
UV ?= uv
# The helper finds uv on PATH, so a caller's UV=/path/to/uv is honoured by putting
# that uv's directory first on PATH for every recipe.
export PATH := $(if $(findstring /,$(UV)),$(patsubst %/,%,$(dir $(UV))):)$(PATH)
YAMLLINT ?= yamllint
ACTIONLINT ?= actionlint
# The CV-005 CodeScene contracts live in shared-actions and run from a full
# commit, so a fix is a pin bump. `.github/cv005.toml` holds this repository's
# only parameters.
CV005_CONTRACTS_REF ?= 88977798a5c3bae1549afb99642529488c665276
CV005_CONTRACTS = $(UV_GATE) tool --python 3.13 --from 'git+https://github.com/leynos/shared-actions@$(CV005_CONTRACTS_REF)\#subdirectory=packages/cv005-contracts' -- cv005-contracts
# The development build standard (concordat rule `rust-build-defaults`):
# the parallel rustc frontend and, on Linux, the mold linker. An assigned
# RUSTFLAGS replaces every `rustflags` table in .cargo/config.toml, so each
# recipe that sets it composes these onto any inherited value (CI's
# setup-rust exports one), except coverage, which stays on LLVM and the
# platform linker.
BUILD_HOST_OS := $(shell uname -s)
STANDARD_RUSTFLAGS := -Zthreads=8$(if $(filter Linux,$(BUILD_HOST_OS)), -Clink-arg=-fuse-ld=mold)

# The embedded PostgreSQL harness version is read from Cargo.lock so the
# installed pgtestkit and its sibling pg_worker cannot drift from the library.
PGTESTKIT_VERSION := $(shell awk '$$0 == "name = \"pgtestkit\"" { found = 1; next } found && /^version = / { gsub(/"/, "", $$3); print $$3; exit }' Cargo.lock)
# pgtestkit 0.9.1's pg_worker has no version query (upstream issue #522), so
# prepare-pg-worker records the locked version and the digests of both
# binaries in a stamp beside them. check-pgtestkit-tools rejects a sibling
# that no longer matches that release install. Format 2 invalidates legacy
# stamps that an earlier recipe could have written from a shadowing PATH pair.
PGTESTKIT_STAMP_NAME := .pgtestkit-install
PGTESTKIT_STAMP_FORMAT := 2
# cargo-binstall defaults its root to CARGO_INSTALL_ROOT, then CARGO_HOME, then
# ~/.cargo. Resolve the same root explicitly so the stamp records the binaries
# binstall actually installed rather than a pair earlier on PATH that shadows it.
PGTESTKIT_INSTALL_ROOT ?= $(if $(CARGO_INSTALL_ROOT),$(CARGO_INSTALL_ROOT),$(if $(CARGO_HOME),$(CARGO_HOME),$(HOME)/.cargo))
PGTESTKIT_WORKER_SELECTED = $(if $(strip $(PG_EMBEDDED_WORKER)),$(strip $(PG_EMBEDDED_WORKER)),$(shell command -v pg_worker 2>/dev/null || true))
# pgtestkit resolves CARGO_BIN_EXE_pg_worker and a target/debug/pg_worker beside
# the test executable when PG_EMBEDDED_WORKER is unset. Passing the verified
# PATH worker in PG_EMBEDDED_WORKER binds tests to it instead of letting a
# stale local worker win. Both variables expand at use so a combined
# `make prepare-pg-worker test` resolves the newly installed worker.
PGTESTKIT_WORKER = $(shell set -eu; selected="$(strip $(PGTESTKIT_WORKER_SELECTED))"; \
	if [ -z "$$selected" ]; then exit 0; fi; \
	dir="$$(cd "$$(dirname "$$selected")" 2>/dev/null && pwd -P)" || exit 0; \
	printf '%s/%s\n' "$$dir" "$$(basename "$$selected")")
PG_BINARY_CACHE_DIR ?= $(HOME)/.cache/pg-embedded/binaries

build: target/debug/$(TARGET) ## Build debug binary
release: target/release/$(TARGET) ## Build release binary

all: check-fmt lint test test-workflow-contracts ## Perform a comprehensive check of code

clean: ## Remove build artifacts
	$(CARGO) clean
	rm -f .typos-oxendict-base.json .typos-oxendict-base.toml

test: check-pgtestkit-tools ## Run tests with warnings treated as errors
	PG_EMBEDDED_WORKER="$(PGTESTKIT_WORKER)" PG_BINARY_CACHE_DIR="$(PG_BINARY_CACHE_DIR)" RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(RUST_FLAGS) $(STANDARD_RUSTFLAGS)" $(CARGO) nextest run $(TEST_FLAGS) $(BUILD_JOBS)

check-pgtestkit-tools: ## Verify pgtestkit and its sibling pg_worker match Cargo.lock
	@set -eu; \
	expected="$(PGTESTKIT_VERSION)"; \
	if [ -z "$$expected" ]; then \
		echo "pgtestkit is missing from Cargo.lock" >&2; \
		exit 1; \
	fi; \
	setup="$$(command -v pgtestkit 2>/dev/null || true)"; \
	if [ -z "$$setup" ]; then \
		echo "pgtestkit not found; run: make prepare-pg-worker (or cargo binstall pgtestkit@$$expected)" >&2; \
		exit 1; \
	fi; \
	actual="$$("$$setup" --version 2>/dev/null || true)"; \
	if [ "$$actual" != "pgtestkit $$expected" ]; then \
		echo "pgtestkit version mismatch: Cargo.lock requires pgtestkit $$expected, found '$$actual'; run: make prepare-pg-worker" >&2; \
		exit 1; \
	fi; \
	worker="$${PG_EMBEDDED_WORKER:-}"; \
	if [ -z "$$worker" ]; then \
		worker="$$(command -v pg_worker 2>/dev/null || true)"; \
		if [ -z "$$worker" ]; then \
			echo "pg_worker not found; run: make prepare-pg-worker" >&2; \
			exit 1; \
		fi; \
	fi; \
	worker_dir="$$(cd "$$(dirname "$$worker")" 2>/dev/null && pwd -P || true)"; \
	setup_dir="$$(cd "$$(dirname "$$setup")" 2>/dev/null && pwd -P || true)"; \
	if [ "$$worker_dir" != "$$setup_dir" ] || [ "$$(basename "$$worker")" != "pg_worker" ]; then \
		echo "pg_worker resolves to $$worker, not beside $$setup; set PG_EMBEDDED_WORKER to $$setup_dir/pg_worker or remove the stale worker from PATH" >&2; \
		exit 1; \
	fi; \
	if [ ! -x "$$worker" ]; then \
		echo "pg_worker not executable at $$worker; run: make prepare-pg-worker" >&2; \
		exit 1; \
	fi; \
	stamp="$$setup_dir/$(PGTESTKIT_STAMP_NAME)"; \
	if [ ! -f "$$stamp" ]; then \
		echo "pgtestkit install metadata missing at $$stamp; run: make prepare-pg-worker" >&2; \
		exit 1; \
	fi; \
	if ! grep -qx "format=$(PGTESTKIT_STAMP_FORMAT)" "$$stamp"; then \
		echo "pgtestkit install metadata at $$stamp has an unsupported format; run: make prepare-pg-worker" >&2; \
		exit 1; \
	fi; \
	hash_file() { \
		if command -v sha256sum >/dev/null 2>&1; then \
			sha256sum "$$1" | awk '{print $$1}'; \
		else \
			shasum -a 256 "$$1" | awk '{print $$1}'; \
		fi; \
	}; \
	setup_sha="$$(hash_file "$$setup")"; \
	worker_sha="$$(hash_file "$$worker")"; \
	if ! grep -qx "version=$$expected" "$$stamp" || \
		! grep -qx "pgtestkit_sha256=$$setup_sha" "$$stamp" || \
		! grep -qx "pg_worker_sha256=$$worker_sha" "$$stamp"; then \
		echo "pgtestkit install metadata at $$stamp does not match $$setup and $$worker; run: make prepare-pg-worker" >&2; \
		exit 1; \
	fi

prepare-pg-worker: ## Install the pinned pgtestkit release with its matching pg_worker
	@if $(MAKE) --no-print-directory check-pgtestkit-tools >/dev/null 2>&1; then \
		echo "pgtestkit $(PGTESTKIT_VERSION) and sibling pg_worker are already installed"; \
	else \
		set -eu; \
		expected="$(PGTESTKIT_VERSION)"; \
		if [ -z "$$expected" ]; then \
			echo "pgtestkit is missing from Cargo.lock" >&2; \
			exit 1; \
		fi; \
		if ! command -v cargo-binstall >/dev/null 2>&1; then \
			echo "cargo-binstall is required to install pgtestkit $$expected" >&2; \
			exit 1; \
		fi; \
		install_root="$(PGTESTKIT_INSTALL_ROOT)"; \
		if [ -d "$$install_root" ]; then \
			install_root="$$(cd "$$install_root" && pwd -P)"; \
		else \
			mkdir -p "$$install_root"; \
			install_root="$$(cd "$$install_root" && pwd -P)"; \
		fi; \
		cargo binstall --no-confirm --force --root "$$install_root" \
			--strategies crate-meta-data,quick-install "pgtestkit@$$expected"; \
		setup="$$install_root/bin/pgtestkit"; \
		worker="$$install_root/bin/pg_worker"; \
		if [ ! -x "$$setup" ]; then \
			echo "pgtestkit was not installed at $$setup; check the cargo-binstall install root" >&2; \
			exit 1; \
		fi; \
		actual="$$("$$setup" --version 2>/dev/null || true)"; \
		if [ "$$actual" != "pgtestkit $$expected" ]; then \
			echo "installed pgtestkit at $$setup does not report pgtestkit $$expected (found '$$actual')" >&2; \
			exit 1; \
		fi; \
		if [ ! -x "$$worker" ]; then \
			echo "pg_worker was not installed at $$worker; check the pgtestkit release archive" >&2; \
			exit 1; \
		fi; \
		setup_dir="$$(cd "$$install_root/bin" && pwd -P)"; \
		hash_file() { \
			if command -v sha256sum >/dev/null 2>&1; then \
				sha256sum "$$1" | awk '{print $$1}'; \
			else \
				shasum -a 256 "$$1" | awk '{print $$1}'; \
			fi; \
		}; \
		setup_sha="$$(hash_file "$$setup")"; \
		worker_sha="$$(hash_file "$$worker")"; \
		stamp="$$setup_dir/$(PGTESTKIT_STAMP_NAME)"; \
		tmp_stamp="$$stamp.tmp"; \
		printf 'format=%s\nversion=%s\npgtestkit_sha256=%s\npg_worker_sha256=%s\n' \
			"$(PGTESTKIT_STAMP_FORMAT)" "$$expected" "$$setup_sha" "$$worker_sha" > "$$tmp_stamp"; \
		mv "$$tmp_stamp" "$$stamp"; \
		$(MAKE) --no-print-directory check-pgtestkit-tools; \
	fi

warm-postgres: check-pgtestkit-tools ## Download embedded PostgreSQL binaries into PG_BINARY_CACHE_DIR
	@set -eu; \
	tmp="$$(mktemp -d)"; \
	trap 'rm -rf "$$tmp"' EXIT HUP INT TERM; \
	chmod 0755 "$$tmp"; \
	PG_BINARY_CACHE_DIR="$(PG_BINARY_CACHE_DIR)" \
		PG_RUNTIME_DIR="$$tmp/runtime" PG_DATA_DIR="$$tmp/data" \
		pgtestkit; \
	if [ ! -d "$(PG_BINARY_CACHE_DIR)" ] || [ -z "$$(ls -A "$(PG_BINARY_CACHE_DIR)")" ]; then \
		echo "PG_BINARY_CACHE_DIR is empty after warm-up: $(PG_BINARY_CACHE_DIR)" >&2; \
		exit 1; \
	fi

typecheck: ## Run cargo type checks across the workspace
	RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(RUST_FLAGS) $(STANDARD_RUSTFLAGS)" $(CARGO) check $(CARGO_FLAGS) $(BUILD_JOBS)

target/%/$(TARGET): ## Build binary in debug or release mode
	$(if $(findstring release,$(@)),RUSTFLAGS="$${RUSTFLAGS-}",RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(STANDARD_RUSTFLAGS)") $(CARGO) build $(BUILD_JOBS) $(if $(findstring release,$(@)),--release) --bin $(TARGET)

# `test-workflow-contracts` is a prerequisite here as well as a CI step of its
# own, so deleting the step does not stop the contracts running.
# Interrogate measures docstring presence over every Python file the repository
# owns. Add a new Python directory to INTERROGATE_TARGETS. No `--python` pin: a
# managed interpreter would be downloaded, and a PyO3 build could link it.
INTERROGATE_VERSION ?= 1.7.0
INTERROGATE_TARGETS ?= scripts tests
# Level 2 prints a MISSED row per undocumented definition, which the
# `interrogate` target fails on: the rounded percentage alone passes a lone gap.
INTERROGATE_FLAGS ?= -vv --fail-under 100
INTERROGATE = $(UV_GATE) tool --from 'interrogate==$(INTERROGATE_VERSION)' -- interrogate

# Interrogate rounds its percentage to one decimal, so `--fail-under 100` alone
# passes a lone gap in a large repository; fail on any MISSED row as well.
interrogate: ## Enforce complete Python docstring coverage
	@report="$$($(INTERROGATE) $(INTERROGATE_FLAGS) $(INTERROGATE_TARGETS))"; \
	  status=$$?; \
	  printf '%s\n' "$$report"; \
	  test "$$status" -eq 0 || exit "$$status"; \
	  if printf '%s\n' "$$report" | grep -q '| *MISSED *|'; then \
	    printf '%s\n' 'interrogate: undocumented definitions remain; see the MISSED rows above' >&2; \
	    exit 1; \
	  fi

lint: interrogate test-workflow-contracts audit-commands-test yamllint actionlint ## Run Clippy and the Whitaker Dylint suite with warnings denied
	RUSTDOCFLAGS="$(RUSTDOC_FLAGS)" RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(STANDARD_RUSTFLAGS)" $(CARGO) doc --no-deps
	RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(STANDARD_RUSTFLAGS)" $(CARGO) clippy $(CLIPPY_FLAGS)
	PATH="$(dir $(CARGO)):$(dir $(WHITAKER)):$$PATH" RUSTFLAGS="$${RUSTFLAGS:+$$RUSTFLAGS }$(RUST_FLAGS) $(STANDARD_RUSTFLAGS)" $(WHITAKER) --all -- $(CARGO_FLAGS)
	+$(MAKE) spelling

# yamllint reads `.yamllint.yml`, which extends `.yamllint-estate.yml`, and
# resolves that path against the working directory, so it runs from the root.
yamllint: ## Lint every tracked YAML file strictly
	git ls-files -z '*.yml' '*.yaml' | xargs -0 -r $(YAMLLINT) --strict --

actionlint: ## Lint the GitHub Actions workflows, including their shell scripts
	$(ACTIONLINT)

fmt: ## Format Rust and Markdown sources
	$(CARGO) fmt --all
	$(MDTABLEFIX) --in-place $(MDTABLEFIX_SELECT) $(MDTABLEFIX_RULES)
	@unset FORCE_COLOR; $(MDLINT) --fix "**/*.md"

check-fmt: ## Verify formatting
	$(CARGO) fmt --all -- --check
	$(MDTABLEFIX) --check $(MDTABLEFIX_SELECT) $(MDTABLEFIX_RULES)

markdownlint: ## Lint Markdown files
	$(MDLINT) '**/*.md'
	+$(MAKE) spelling

spelling: ## Enforce en-GB-oxendict spelling in Markdown prose
	$(TYPOS_CONFIG_BUILDER) gate --repository .

test-workflow-contracts: ## Assert what the workflow files must say
	$(CV005_CONTRACTS) check --repository .
	$(WORKFLOW_PYTEST) --doctest-modules tests/workflow_contracts -q

nixie: ## Validate Mermaid diagrams
	$(NIXIE) --no-sandbox

local-k8s-up: ## Create local k3d preview environment
	$(UV_GATE) script -- scripts/local_k8s.py up

local-k8s-down: ## Delete local k3d preview environment
	$(UV_GATE) script -- scripts/local_k8s.py down

local-k8s-status: ## Show local preview environment status
	$(UV_GATE) script -- scripts/local_k8s.py status

local-k8s-logs: ## Tail application logs from preview environment
	$(UV_GATE) script -- scripts/local_k8s.py logs

frontend-install: ## Install frontend workspace dependencies and browser tooling
	cd $(FRONTEND_DIR) && $(BUN) install $(FRONTEND_INSTALL_FLAGS)
	cd $(FRONTEND_DIR) && $(BUN) x playwright install chromium

frontend-dev: ## Run the frontend development server
	cd $(FRONTEND_DIR) && $(BUN) run dev --host 127.0.0.1 --port 4173

frontend-lint: ## Lint the frontend workspace
	cd $(FRONTEND_DIR) && $(BUN) run lint

frontend-typecheck: ## Type-check the frontend workspace
	cd $(FRONTEND_DIR) && $(BUN) run typecheck

frontend-docs-check: ## Run the zero-tolerance TypeDoc documentation gate over frontend-pwa/src
	cd $(FRONTEND_DIR) && $(BUN) run docs:check

frontend-test: ## Run frontend unit and component tests
	cd $(FRONTEND_DIR) && $(BUN) run test

frontend-test-a11y: ## Run frontend accessibility-focused component tests
	cd $(FRONTEND_DIR) && $(BUN) run test:a11y

frontend-localizability: ## Run frontend heuristic localizability checks
	cd $(FRONTEND_DIR) && $(BUN) run localizability:lint

frontend-semantic: ## Run semantic frontend linting and styling checks
	cd $(FRONTEND_DIR) && $(BUN) run semantic:lint

frontend-e2e: ## Run frontend browser-path tests
	cd $(FRONTEND_DIR) && $(BUN) run e2e

# Both halves always run and both report. As Make prerequisites the first
# failure stopped the target, so 24 frontend advisories masked
# RUSTSEC-2026-0258 for weeks. One failure must not hide another.
audit: ## Audit frontend and Rust dependencies, reporting both
	MAKE="$(MAKE)" $(UV_GATE) script -- scripts/run_audits.py

audit-node: ## Audit frontend dependencies for known vulnerabilities
	cd $(FRONTEND_DIR) && $(BUN) run audit

audit-exceptions: audit-exceptions-test ## Refuse an ignored advisory that is undated or expired
	$(AUDIT_EXCEPTIONS)

audit-exceptions-test: ## Drive the exception rule and the audit runner over constructed cases
	@PYTHONPATH=scripts $(AUDIT_PYTEST) --doctest-modules \
		scripts/tests/test_rust_audit_exceptions.py scripts/tests/test_run_audits.py \
		scripts/audit_exception_blocks.py scripts/rust_audit_exceptions.py \
		scripts/run_audits.py

# The command tests run `make audit` in a child process, so they must never be
# reachable from `audit` itself: a stand-in `make` that is bypassed would
# recurse. `lint` reaches them instead.
audit-commands-test: ## Run the audit commands end to end with a stand-in make
	@PYTHONPATH=scripts $(AUDIT_PYTEST) scripts/tests/test_audit_commands.py

# The uv directories hold checkouts of other repositories (the CV-005 contract
# runs from one), whose fixture manifests are not this workspace's, so the
# search prunes them.
rust-audit: audit-exceptions ## Audit every Rust manifest for known vulnerabilities
	find . \
		\( -path '*/target/*' -o -path '*/node_modules/*' -o -path '*/.venv/*' \
		-o -path '*/.uv-cache/*' -o -path '*/.uv-tools/*' \) -prune -o \
		-name Cargo.toml -exec sh -c 'set -e; for manifest do \
			manifest_dir=$$(dirname "$$manifest"); \
			printf "Auditing Rust manifest %s\n" "$$manifest"; \
			(cd "$$manifest_dir" && $(CARGO) audit); \
		done' sh {} +

help: ## Show available targets
	@grep -E '^[a-zA-Z_-]+:.*?##' $(MAKEFILE_LIST) | \
	awk 'BEGIN {FS=":"; printf "Available targets:\n"} {printf "  %-20s %s\n", $$1, $$2}'
