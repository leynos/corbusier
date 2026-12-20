"""Contract tests for pgtestkit worker provisioning and version alignment.

The embedded PostgreSQL harness needs the `pgtestkit` setup binary and a
matching sibling `pg_worker`. These tests hold the Makefile and both coverage
workflows to that rule: `make test` must verify the tools against `Cargo.lock`
and bind the verified worker to the test process, CI must install the pinned
release archive rather than building a worker from source, and the warm-up step
must populate the binary cache before tests run.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any

from pgtestkit_fixture import (
    MAKEFILE,
    fixture_project,
    read_text,
    recipe,
    remove_shadow_pair,
    run_make,
    stamp_text,
    write_executable,
    write_shadow_pair,
)
from workflow_loader import load_workflow
from workflow_reading import steps as workflow_steps

ROOT = Path(__file__).resolve().parents[2]
CI = ROOT / ".github" / "workflows" / "ci.yml"
COVERAGE_MAIN = ROOT / ".github" / "workflows" / "coverage-main.yml"


def test_pgtestkit_version_comes_from_cargo_lock() -> None:
    """A hand-pinned worker version could drift from the library dependency."""
    makefile = read_text(MAKEFILE)
    assert re.search(
        r"^PGTESTKIT_VERSION\s*:=\s*\$\(shell awk .*Cargo\.lock",
        makefile,
        re.MULTILINE,
    ), "PGTESTKIT_VERSION must be read from Cargo.lock"


def test_test_target_checks_pgtestkit_tools() -> None:
    """Dropping the prerequisite would let a missing or stale worker run tests."""
    makefile = read_text(MAKEFILE)
    assert re.search(
        r"^test:\s+check-pgtestkit-tools",
        makefile,
        re.MULTILINE,
    ), "make test must depend on check-pgtestkit-tools"


def test_check_target_covers_version_and_sibling_worker() -> None:
    """The check must compare pgtestkit's version and keep pg_worker beside it."""
    makefile = read_text(MAKEFILE)
    check_recipe = recipe(makefile, "check-pgtestkit-tools")
    assert "--version" in check_recipe, "the check must query pgtestkit --version"
    assert "pg_worker" in check_recipe, "the check must require pg_worker"
    assert "PG_EMBEDDED_WORKER" in check_recipe, (
        "the check must honour PG_EMBEDDED_WORKER"
    )
    assert "worker_dir" in check_recipe and "setup_dir" in check_recipe, (
        "the check must compare the worker and setup binary directories"
    )
    assert "pgtestkit_sha256" in check_recipe and "pg_worker_sha256" in check_recipe, (
        "the check must verify the recorded release binary digests"
    )
    assert re.search(r"^PGTESTKIT_STAMP_FORMAT\s*:=\s*2$", makefile, re.MULTILINE), (
        "the stamp format must be versioned so legacy stamps are invalidated"
    )
    assert 'grep -qx "format=$(PGTESTKIT_STAMP_FORMAT)"' in check_recipe, (
        "the check must reject stamps without the current format marker"
    )


def test_prepare_target_installs_release_archive() -> None:
    """Source builds would make CI depend on a compiler and crates.io builds."""
    makefile = read_text(MAKEFILE)
    prepare_recipe = recipe(makefile, "prepare-pg-worker")
    assert "cargo binstall" in prepare_recipe, (
        "prepare-pg-worker must use cargo binstall"
    )
    assert "crate-meta-data,quick-install" in prepare_recipe, (
        "prepare-pg-worker must restrict binstall to prebuilt release strategies"
    )
    assert "pgtestkit@$$expected" in prepare_recipe, (
        "prepare-pg-worker must install the Cargo.lock version"
    )
    assert re.search(r"^PGTESTKIT_INSTALL_ROOT\s*\?=", makefile, re.MULTILINE), (
        "the Makefile must resolve the cargo-binstall install root explicitly"
    )
    assert '--root "$$install_root"' in prepare_recipe, (
        "prepare-pg-worker must install into the root it stamps"
    )
    assert "format=%s" in prepare_recipe, (
        "prepare-pg-worker must write the current stamp format"
    )


def test_prepare_writes_install_stamp_and_rejects_changed_sibling(
    tmp_path: Path,
) -> None:
    """A replaced worker in the same directory must fail the install check."""
    project, shadow_dir, install_root, env = fixture_project(tmp_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    install_bin = install_root / "bin"
    setup = install_bin / "pgtestkit"
    worker = install_bin / "pg_worker"
    stamp = install_bin / ".pgtestkit-install"
    assert not (shadow_dir / ".pgtestkit-install").exists(), (
        "prepare-pg-worker stamped the shadowing PATH directory instead of "
        "the cargo-binstall root"
    )
    assert stamp.read_text(encoding="utf-8") == stamp_text("2", setup, worker), (
        "prepare-pg-worker must record the format, version, and digests"
    )
    checked = run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode == 0, (
        f"check-pgtestkit-tools rejected the fresh install: "
        f"{checked.stdout}{checked.stderr}"
    )
    write_executable(worker, "#!/bin/sh\nexit 1\n")
    stale = run_make(project, env, "check-pgtestkit-tools")
    assert stale.returncode != 0, (
        "check-pgtestkit-tools accepted a replaced pg_worker in the same directory"
    )
    assert "does not match" in stale.stderr, (
        f"the check must explain the metadata mismatch: {stale.stderr}"
    )
    reinstalled = run_make(project, env, "prepare-pg-worker")
    assert reinstalled.returncode == 0, (
        f"prepare-pg-worker did not repair a mismatched sibling: "
        f"{reinstalled.stdout}{reinstalled.stderr}"
    )
    rechecked = run_make(project, env, "check-pgtestkit-tools")
    assert rechecked.returncode == 0, (
        f"check-pgtestkit-tools rejected the repaired install: "
        f"{rechecked.stdout}{rechecked.stderr}"
    )


def test_prepare_stamp_ignores_shadowing_path_pair(tmp_path: Path) -> None:
    """A shadowing version-matching pair earlier on PATH must not be stamped."""
    project, shadow_dir, install_root, env = fixture_project(tmp_path)
    write_shadow_pair(shadow_dir)
    prepared = run_make(project, env, "prepare-pg-worker")
    install_bin = install_root / "bin"
    setup = install_bin / "pgtestkit"
    worker = install_bin / "pg_worker"
    stamp = install_bin / ".pgtestkit-install"
    assert stamp.is_file(), (
        "prepare-pg-worker must stamp the binaries in the install root; "
        f"stdout={prepared.stdout} stderr={prepared.stderr}"
    )
    assert stamp.read_text(encoding="utf-8") == stamp_text("2", setup, worker), (
        "prepare-pg-worker must bind the stamp to the installed binaries"
    )
    assert not (shadow_dir / ".pgtestkit-install").exists(), (
        "prepare-pg-worker must not stamp the shadowing PATH binaries"
    )
    assert prepared.returncode != 0, (
        "prepare-pg-worker must fail while PATH selects the shadowing pair"
    )
    assert "pgtestkit install metadata missing" in prepared.stderr, (
        f"the check must explain the shadowed install metadata: {prepared.stderr}"
    )
    remove_shadow_pair(shadow_dir)
    checked = run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode == 0, (
        f"check-pgtestkit-tools rejected the unshadowed install: "
        f"{checked.stdout}{checked.stderr}"
    )


def test_check_rejects_matching_legacy_stamp_on_shadowing_pair(
    tmp_path: Path,
) -> None:
    """A pre-format stamp matching a shadowing pair must not skip reinstall."""
    project, shadow_dir, install_root, env = fixture_project(tmp_path)
    write_shadow_pair(shadow_dir)
    legacy_setup = shadow_dir / "pgtestkit"
    legacy_worker = shadow_dir / "pg_worker"
    legacy_stamp = shadow_dir / ".pgtestkit-install"
    legacy_stamp.write_text(
        stamp_text(None, legacy_setup, legacy_worker), encoding="utf-8"
    )
    rejected = run_make(project, env, "check-pgtestkit-tools")
    assert rejected.returncode != 0, (
        "check-pgtestkit-tools accepted a pre-format stamp for a shadowing pair"
    )
    assert "unsupported format" in rejected.stderr, (
        f"the check must explain the stale stamp format: {rejected.stderr}"
    )
    prepared = run_make(project, env, "prepare-pg-worker")
    install_bin = install_root / "bin"
    setup = install_bin / "pgtestkit"
    worker = install_bin / "pg_worker"
    install_stamp = install_bin / ".pgtestkit-install"
    assert install_stamp.read_text(encoding="utf-8") == stamp_text(
        "2", setup, worker
    ), "prepare-pg-worker must reinstall and write a current-format stamp"
    assert legacy_stamp.read_text(encoding="utf-8") == stamp_text(
        None, legacy_setup, legacy_worker
    ), "prepare-pg-worker must not rewrite the legacy stamp beside PATH"
    assert prepared.returncode != 0, (
        "prepare-pg-worker must not accept the shadowing pair after reinstalling"
    )
    remove_shadow_pair(shadow_dir)
    checked = run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode == 0, (
        f"check-pgtestkit-tools rejected the repaired install: "
        f"{checked.stdout}{checked.stderr}"
    )


def test_test_target_binds_verified_worker_past_stale_local_worker(
    tmp_path: Path,
) -> None:
    """A stale target/debug/pg_worker must not win over the verified PATH worker."""
    project, _shadow_dir, install_root, env = fixture_project(tmp_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    stale_worker = project / "target" / "debug" / "pg_worker"
    stale_worker.parent.mkdir(parents=True)
    write_executable(stale_worker, "#!/bin/sh\n# stale local worker\nexit 1\n")
    capture = tmp_path / "captured-worker"
    env["PGTESTKIT_TEST_CAPTURE"] = str(capture)
    tested = run_make(project, env, "test")
    assert tested.returncode == 0, (
        f"make test failed in fixture: {tested.stdout}{tested.stderr}"
    )
    assert stale_worker.is_file(), "the stale local worker precondition is missing"
    assert capture.is_file(), "the cargo stub did not record a selected worker"
    selected = capture.read_text(encoding="utf-8").strip()
    verified = str((install_root / "bin" / "pg_worker").resolve())
    assert selected == verified, (
        f"make test selected {selected!r} instead of the verified worker "
        f"{verified!r}"
    )


def _step_index(path: Path, needle: str) -> int:
    """Return the index of the first workflow step whose text contains *needle*.

    Parsing through the strict loader keeps the order check tied to the actual
    step list rather than to a substring search over the YAML source.
    """
    document = load_workflow(read_text(path))
    steps: list[dict[Any, Any]] = workflow_steps(document)
    for index, step in enumerate(steps):
        haystack = " ".join(
            str(step.get(key, "")) for key in ("name", "run", "uses")
        )
        if needle in haystack:
            return index
    raise AssertionError(f"{path.name} must have a step containing {needle!r}")


def test_workflows_use_release_worker_and_warm_cache() -> None:
    """Both lanes need the prebuilt worker pair and a warmed binary cache."""
    test_step = {
        CI: "generate-coverage",
        COVERAGE_MAIN: "generate-coverage",
    }
    for path in (CI, COVERAGE_MAIN):
        workflow = read_text(path)
        assert "make prepare-pg-worker" in workflow, (
            f"{path.name} must install pgtestkit from the release archive"
        )
        assert "make warm-postgres" in workflow, (
            f"{path.name} must warm the PostgreSQL binary cache"
        )
        assert "cargo install pg-embed-setup-unpriv" not in workflow, (
            f"{path.name} must not build a worker from source"
        )
        assert "~/.cache/postgresql_embedded" not in workflow, (
            f"{path.name} must use the pgtestkit binary cache path"
        )
        assert "~/.cargo/bin/.pgtestkit-install" in workflow, (
            f"{path.name} must cache the pgtestkit install metadata"
        )
        assert "key: pgtestkit-v2-${{ hashFiles('Cargo.lock') }}" in workflow, (
            f"{path.name} must use the current-format pgtestkit cache key"
        )
        install = _step_index(path, "make prepare-pg-worker")
        warm = _step_index(path, "make warm-postgres")
        tests = _step_index(path, test_step[path])
        assert install < warm, (
            f"{path.name} must install pgtestkit before warming the binary cache"
        )
        assert warm < tests, (
            f"{path.name} must warm the binary cache before running PostgreSQL tests"
        )


def test_coverage_main_uses_supported_ubuntu_image() -> None:
    """Ubuntu 26.04 lacks libxml2.so.2 for the current archives."""
    workflow = read_text(COVERAGE_MAIN)
    assert "runs-on: ubuntu-24.04" in workflow, (
        "coverage-main must run on the supported Ubuntu 24.04 image"
    )
    assert "runs-on: ubuntu-latest" not in workflow, (
        "ubuntu-latest resolves to an unsupported image"
    )
