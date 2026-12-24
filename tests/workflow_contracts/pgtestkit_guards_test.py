"""Contract tests for pgtestkit Makefile preconditions and warm-up guards.

These tests cover the failure branches that protect the local worker setup:
the combined prepare-and-test goal must resolve the newly installed worker,
the fixture must isolate its install and cargo paths from inherited values,
warm-up must expose a traversable temporary parent and reject an empty binary
cache, and the tool check must reject a worker outside the setup directory, a
version mismatch, or a non-executable worker.
"""

from __future__ import annotations

from pathlib import Path

from pgtestkit_fixture import (
    fixture_project,
    run_make,
    write_executable,
    write_shadow_pair,
)


def test_fixture_isolates_inherited_install_root_and_cargo(
    tmp_path: Path,
) -> None:
    """Inherited exports must not redirect fixture installs or bypass the stub."""
    inherited_root = tmp_path / "inherited-install-root"
    inherited_cargo = tmp_path / "inherited-cargo"
    write_executable(inherited_cargo, "#!/bin/sh\nexit 1\n")
    project, _shadow_dir, install_root, env = fixture_project(
        tmp_path,
        inherited={
            "PGTESTKIT_INSTALL_ROOT": str(inherited_root),
            "CARGO": str(inherited_cargo),
        },
    )
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        "prepare-pg-worker failed with inherited paths: "
        f"{prepared.stdout}{prepared.stderr}"
    )
    stamp = install_root / "bin" / ".pgtestkit-install"
    assert stamp.is_file(), (
        "the fixture must install pgtestkit into its own install root"
    )
    assert not inherited_root.exists(), (
        "prepare-pg-worker must not write into the inherited install root"
    )
    capture = tmp_path / "captured-worker"
    env["PGTESTKIT_TEST_CAPTURE"] = str(capture)
    tested = run_make(project, env, "test")
    assert tested.returncode == 0, (
        "make test failed with inherited CARGO set: "
        f"{tested.stdout}{tested.stderr}"
    )
    assert capture.is_file(), (
        "make test must run the fixture cargo stub, not the inherited CARGO"
    )


def test_combined_prepare_and_test_resolves_new_worker(tmp_path: Path) -> None:
    """Deferred Make variables must pick up the worker installed in the same run."""
    project, _shadow_dir, install_root, env = fixture_project(tmp_path)
    stale_worker = project / "target" / "debug" / "pg_worker"
    stale_worker.parent.mkdir(parents=True)
    write_executable(stale_worker, "#!/bin/sh\nexit 1\n")
    capture = tmp_path / "captured-worker"
    env["PGTESTKIT_TEST_CAPTURE"] = str(capture)
    completed = run_make(project, env, "prepare-pg-worker", "test")
    assert completed.returncode == 0, (
        f"combined prepare-and-test failed: {completed.stdout}{completed.stderr}"
    )
    selected = capture.read_text(encoding="utf-8").strip()
    verified = str((install_root / "bin" / "pg_worker").resolve())
    assert selected == verified, (
        f"combined run selected {selected!r} instead of the new worker {verified!r}"
    )


def test_warm_postgres_exposes_parent_and_rejects_empty_cache(tmp_path: Path) -> None:
    """Warm-up must allow worker traversal and fail when no binaries arrive."""
    project, _shadow_dir, _install_root, env = fixture_project(tmp_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    cache = tmp_path / "binary-cache"
    mode_capture = tmp_path / "temp-parent-mode"
    env["PG_BINARY_CACHE_DIR"] = str(cache)
    env["PGTESTKIT_TEST_MODE_CAPTURE"] = str(mode_capture)
    empty = run_make(project, env, "warm-postgres")
    assert empty.returncode != 0, (
        "warm-postgres accepted an empty binary cache after pgtestkit succeeded"
    )
    assert "PG_BINARY_CACHE_DIR is empty after warm-up" in empty.stderr, (
        f"warm-postgres must explain the empty cache: {empty.stderr}"
    )
    assert mode_capture.read_text(encoding="utf-8").strip() == "755", (
        "warm-postgres must make its temporary parent traversable for the worker"
    )
    env["PGTESTKIT_WARM_POPULATE"] = "1"
    warmed = run_make(project, env, "warm-postgres")
    assert warmed.returncode == 0, (
        f"warm-postgres rejected a populated cache: {warmed.stdout}{warmed.stderr}"
    )
    assert (cache / "postgres.tar.gz").is_file(), (
        "warm-postgres did not observe the populated binary cache"
    )


def test_check_rejects_worker_outside_setup_directory(tmp_path: Path) -> None:
    """A worker selected outside pgtestkit's directory must fail the check."""
    project, _shadow_dir, _install_root, env = fixture_project(tmp_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    external_dir = tmp_path / "external-bin"
    external_dir.mkdir()
    external_worker = external_dir / "pg_worker"
    write_executable(external_worker, "#!/bin/sh\nexit 0\n")
    env["PG_EMBEDDED_WORKER"] = str(external_worker)
    checked = run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode != 0, (
        "check-pgtestkit-tools accepted a worker outside the setup directory"
    )
    assert "not beside" in checked.stderr, (
        f"the check must explain the sibling mismatch: {checked.stderr}"
    )


def test_check_rejects_version_mismatch_and_non_executable_worker(
    tmp_path: Path,
) -> None:
    """A shadowing setup version and a non-executable sibling must both fail."""
    project, shadow_dir, install_root, env = fixture_project(tmp_path)
    write_shadow_pair(shadow_dir)
    write_executable(
        shadow_dir / "pgtestkit",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n"
        "    printf 'pgtestkit 0.8.0\\n'\n    exit 0\nfi\nexit 1\n",
    )
    mismatch = run_make(project, env, "check-pgtestkit-tools")
    assert mismatch.returncode != 0, (
        "check-pgtestkit-tools accepted a mismatched pgtestkit version"
    )
    assert "version mismatch" in mismatch.stderr, (
        f"the check must explain the version mismatch: {mismatch.stderr}"
    )
    (shadow_dir / "pgtestkit").unlink()
    (shadow_dir / "pg_worker").unlink()
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    worker = install_root / "bin" / "pg_worker"
    worker.chmod(0o644)
    env["PG_EMBEDDED_WORKER"] = str(worker)
    not_executable = run_make(project, env, "check-pgtestkit-tools")
    assert not_executable.returncode != 0, (
        "check-pgtestkit-tools accepted a non-executable pg_worker"
    )
    assert "not executable" in not_executable.stderr, (
        f"the check must explain the missing execute bit: {not_executable.stderr}"
    )
