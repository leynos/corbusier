"""Contract tests for pgtestkit worker provisioning and version alignment.

The embedded PostgreSQL harness needs the `pgtestkit` setup binary and a
matching sibling `pg_worker`. These tests hold the Makefile and both coverage
workflows to that rule: `make test` must verify the tools against `Cargo.lock`
and bind the verified worker to the test process, CI must install the pinned
release archive rather than building a worker from source, and the warm-up step
must populate the binary cache before tests run.
"""

from __future__ import annotations

from pathlib import Path
from typing import Any

from pgtestkit_fixture import (
    PGTESTKIT_VERSION,
    fixture_project,
    read_text,
    remove_shadow_pair,
    run_make,
    stamp_text,
    write_executable,
    write_shadow_pair,
)
from workflow_loader import Document, load_workflow
from workflow_reading import jobs as workflow_jobs

ROOT = Path(__file__).resolve().parents[2]
CI = ROOT / ".github" / "workflows" / "ci.yml"
COVERAGE_MAIN = ROOT / ".github" / "workflows" / "coverage-main.yml"


def test_pgtestkit_version_comes_from_cargo_lock(tmp_path: Path) -> None:
    """A hand-pinned worker version could drift from the library dependency."""
    project, _shadow_dir, _install_root, env = fixture_project(tmp_path)
    (project / "Cargo.lock").write_text(
        '[[package]]\nname = "pgtestkit"\nversion = "9.9.9"\n',
        encoding="utf-8",
    )
    args_path = tmp_path / "binstall-args"
    env["PGTESTKIT_BINSTALL_ARGS"] = str(args_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode != 0, (
        "prepare-pg-worker accepted a pgtestkit install that did not match Cargo.lock"
    )
    assert "does not report pgtestkit 9.9.9" in prepared.stderr, (
        f"prepare-pg-worker must read the expected version from Cargo.lock: "
        f"{prepared.stderr}"
    )
    assert args_path.is_file(), "prepare-pg-worker did not invoke cargo binstall"
    arguments = args_path.read_text(encoding="utf-8").splitlines()
    assert "pgtestkit@9.9.9" in arguments, (
        "prepare-pg-worker must request the Cargo.lock version from binstall: "
        f"{arguments}"
    )


def test_test_target_requires_pgtestkit_tools(tmp_path: Path) -> None:
    """Dropping the prerequisite would let a missing worker run tests."""
    project, _shadow_dir, _install_root, env = fixture_project(tmp_path)
    capture = tmp_path / "captured-worker"
    env["PGTESTKIT_TEST_CAPTURE"] = str(capture)
    tested = run_make(project, env, "test")
    assert tested.returncode != 0, "make test ran without the pgtestkit tool check"
    assert "pgtestkit not found" in tested.stderr, (
        f"make test must fail on missing pgtestkit tools: {tested.stderr}"
    )
    assert not capture.exists(), (
        "make test must stop before cargo when the tool check fails"
    )


def test_prepare_target_installs_release_archive(tmp_path: Path) -> None:
    """Source builds would make CI depend on a compiler and crates.io builds."""
    project, _shadow_dir, install_root, env = fixture_project(tmp_path)
    args_path = tmp_path / "binstall-args"
    env["PGTESTKIT_BINSTALL_ARGS"] = str(args_path)
    prepared = run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    arguments = args_path.read_text(encoding="utf-8").splitlines()
    assert arguments[:1] == ["binstall"], (
        f"prepare-pg-worker must use cargo binstall: {arguments}"
    )
    root_index = arguments.index("--root")
    assert arguments[root_index + 1] == str(install_root.resolve()), (
        f"prepare-pg-worker must install into its stamp root: {arguments}"
    )
    strategies_index = arguments.index("--strategies")
    assert arguments[strategies_index + 1] == "crate-meta-data,quick-install", (
        "prepare-pg-worker must restrict binstall to prebuilt release strategies: "
        f"{arguments}"
    )
    assert f"pgtestkit@{PGTESTKIT_VERSION}" in arguments, (
        f"prepare-pg-worker must install the Cargo.lock version: {arguments}"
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


def _job_steps(job: dict[Any, Any]) -> list[dict[Any, Any]]:
    """Return the mapping steps of *job* in document order."""
    raw = job.get("steps")
    if not isinstance(raw, list):
        return []
    return [step for step in raw if isinstance(step, dict)]


def _run_step_index(steps: list[dict[Any, Any]], command: str) -> int:
    """Return the index of the step in *steps* whose run command is *command*."""
    for index, step in enumerate(steps):
        run = step.get("run")
        if isinstance(run, str) and run.strip() == command:
            return index
    raise AssertionError(f"workflow job must have a step running {command!r}")


def _uses_step_index(steps: list[dict[Any, Any]], action: str) -> int:
    """Return the index of the step in *steps* whose action contains *action*."""
    for index, step in enumerate(steps):
        uses = step.get("uses")
        if isinstance(uses, str) and action in uses:
            return index
    raise AssertionError(f"workflow job must have a step using {action!r}")


def _coverage_jobs(
    document: Document,
) -> list[tuple[object, list[dict[Any, Any]]]]:
    """Return jobs that run generate-coverage together with their steps."""
    coverage_jobs: list[tuple[object, list[dict[Any, Any]]]] = []
    for name, job in workflow_jobs(document).items():
        steps = _job_steps(job)
        if any(
            isinstance((uses := step.get("uses")), str)
            and "generate-coverage" in uses
            for step in steps
        ):
            coverage_jobs.append((name, steps))
    return coverage_jobs


def _assert_cached_pgtestkit_binaries(
    path: Path, job_name: object, steps: list[dict[Any, Any]]
) -> None:
    """Assert *job_name* caches both pgtestkit binaries and install metadata."""
    cache = next(
        (step for step in steps if step.get("name") == "Cache pgtestkit binaries"),
        None,
    )
    assert cache is not None, (
        f"{path.name} job {job_name!r} must cache the pgtestkit install binaries"
    )
    settings = cache.get("with")
    assert isinstance(settings, dict), (
        f"{path.name} job {job_name!r}'s pgtestkit cache step must have inputs"
    )
    cached_paths = {
        line.strip()
        for line in str(settings.get("path", "")).splitlines()
        if line.strip()
    }
    assert cached_paths == {
        "~/.cargo/bin/pgtestkit",
        "~/.cargo/bin/pg_worker",
        "~/.cargo/bin/.pgtestkit-install",
    }, (
        f"{path.name} job {job_name!r} must cache both pgtestkit binaries "
        "and install metadata"
    )
    key = settings.get("key")
    assert isinstance(key, str) and key.startswith(
        "pgtestkit-v2-${{ hashFiles('Cargo.lock') }}"
    ), (
        f"{path.name} job {job_name!r} must use the current-format pgtestkit "
        "cache key"
    )


def _assert_coverage_job_preparation(
    path: Path, job_name: object, steps: list[dict[Any, Any]]
) -> None:
    """Assert *job_name* installs and warms pgtestkit before coverage."""
    runs = [
        run.strip()
        for step in steps
        if isinstance((run := step.get("run")), str)
    ]
    assert "make prepare-pg-worker" in runs, (
        f"{path.name} job {job_name!r} must install pgtestkit from the "
        "release archive"
    )
    assert "make warm-postgres" in runs, (
        f"{path.name} job {job_name!r} must warm the PostgreSQL binary cache"
    )
    assert not any(
        "cargo install pg-embed-setup-unpriv" in run for run in runs
    ), f"{path.name} job {job_name!r} must not build a worker from source"
    assert not any(
        "~/.cache/postgresql_embedded" in run for run in runs
    ), f"{path.name} job {job_name!r} must use the pgtestkit binary cache path"
    _assert_cached_pgtestkit_binaries(path, job_name, steps)
    install = _run_step_index(steps, "make prepare-pg-worker")
    warm = _run_step_index(steps, "make warm-postgres")
    tests = _uses_step_index(steps, "generate-coverage")
    assert install < warm, (
        f"{path.name} job {job_name!r} must install pgtestkit before warming "
        "the binary cache"
    )
    assert warm < tests, (
        f"{path.name} job {job_name!r} must warm the binary cache before "
        "running PostgreSQL tests"
    )


def test_workflows_use_release_worker_and_warm_cache() -> None:
    """Both lanes need the prebuilt worker pair and a warmed binary cache."""
    for path in (CI, COVERAGE_MAIN):
        document = load_workflow(read_text(path))
        coverage_jobs = _coverage_jobs(document)
        assert coverage_jobs, f"{path.name} must define a coverage job"
        for job_name, steps in coverage_jobs:
            _assert_coverage_job_preparation(path, job_name, steps)


def test_coverage_main_uses_supported_ubuntu_image() -> None:
    """Ubuntu 26.04 lacks libxml2.so.2 for the current archives."""
    document = load_workflow(read_text(COVERAGE_MAIN))
    images = [job.get("runs-on") for job in workflow_jobs(document).values()]
    assert images, "coverage-main must define at least one job"
    assert all(image == "ubuntu-24.04" for image in images), (
        "coverage-main must run on the supported Ubuntu 24.04 image"
    )
