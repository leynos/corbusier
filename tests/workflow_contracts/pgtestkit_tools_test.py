"""Contract tests for pgtestkit worker provisioning and version alignment.

The embedded PostgreSQL harness needs the `pgtestkit` setup binary and a
matching sibling `pg_worker`. These tests hold the Makefile and both coverage
workflows to that rule: `make test` must verify the tools against `Cargo.lock`
and bind the verified worker to the test process, CI must install the pinned
release archive rather than building a worker from source, and the warm-up step
must populate the binary cache before tests run.
"""

from __future__ import annotations

import hashlib
import os
import re
import subprocess
from pathlib import Path
from typing import Any

from workflow_loader import load_workflow
from workflow_reading import steps as workflow_steps

ROOT = Path(__file__).resolve().parents[2]
MAKEFILE = ROOT / "Makefile"
CI = ROOT / ".github" / "workflows" / "ci.yml"
COVERAGE_MAIN = ROOT / ".github" / "workflows" / "coverage-main.yml"
CARGO_STUB = """#!/bin/sh
set -eu
if [ "$1" = "binstall" ]; then
    root=""
    previous=""
    for argument in "$@"; do
        if [ "$previous" = "--root" ]; then
            root="$argument"
        fi
        previous="$argument"
    done
    if [ -z "$root" ]; then
        root="${CARGO_HOME:?cargo binstall requires --root in this fixture}"
    fi
    dir="$root/bin"
    mkdir -p "$dir"
    cat > "$dir/pgtestkit" <<'PGTESTKIT'
#!/bin/sh
if [ "$1" = "--version" ]; then
    printf 'pgtestkit 0.9.0\\n'
    exit 0
fi
exit 1
PGTESTKIT
    printf '#!/bin/sh\\nexit 0\\n' > "$dir/pg_worker"
    chmod +x "$dir/pgtestkit" "$dir/pg_worker"
    exit 0
fi
if [ -n "${PG_EMBEDDED_WORKER:-}" ]; then
    selected="$PG_EMBEDDED_WORKER"
elif [ -n "${CARGO_BIN_EXE_pg_worker:-}" ]; then
    selected="$CARGO_BIN_EXE_pg_worker"
elif [ -x "target/debug/pg_worker" ]; then
    selected="target/debug/pg_worker"
else
    selected="$(command -v pg_worker 2>/dev/null || printf 'unresolved')"
fi
printf '%s\\n' "$selected" > "$PGTESTKIT_TEST_CAPTURE"
"""


def _read(path: Path) -> str:
    """Return the text of *path*."""
    return path.read_text(encoding="utf-8")


def _sha256(path: Path) -> str:
    """Return the hexadecimal SHA-256 digest of *path*."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _write_executable(path: Path, content: str) -> None:
    """Write an executable shell script at *path*."""
    path.write_text(content, encoding="utf-8")
    path.chmod(0o755)


def _fixture_project(
    tmp_path: Path,
) -> tuple[Path, Path, Path, dict[str, str]]:
    """Create a minimal project with separate shadowing and install paths."""
    project = tmp_path / "project"
    project.mkdir()
    (project / "Makefile").write_text(_read(MAKEFILE), encoding="utf-8")
    (project / "Cargo.lock").write_text(
        '[[package]]\nname = "pgtestkit"\nversion = "0.9.0"\n',
        encoding="utf-8",
    )
    shadow_dir = tmp_path / "shadow-bin"
    shadow_dir.mkdir()
    install_root = tmp_path / "install-root"
    cargo_home = tmp_path / "cargo-home"
    cargo_home.mkdir()
    _write_executable(shadow_dir / "cargo", CARGO_STUB)
    _write_executable(shadow_dir / "cargo-binstall", "#!/bin/sh\nexit 0\n")
    env = os.environ.copy()
    for key in (
        "GITHUB_TOKEN",
        "GH_TOKEN",
        "MFLAGS",
        "MAKEFLAGS",
        "PG_EMBEDDED_WORKER",
        "CARGO_INSTALL_ROOT",
        "CARGO_HOME",
    ):
        env.pop(key, None)
    env["CARGO_INSTALL_ROOT"] = str(install_root)
    env["CARGO_HOME"] = str(cargo_home)
    env["PATH"] = f"{shadow_dir}:{install_root / 'bin'}:/usr/bin:/bin"
    return project, shadow_dir, install_root, env


def _run_make(
    project: Path, env: dict[str, str], target: str
) -> subprocess.CompletedProcess[str]:
    """Run *target* in the fixture *project* and return the completed process."""
    return subprocess.run(
        ["make", "-C", str(project), target],
        env=env,
        check=False,
        capture_output=True,
        text=True,
    )


def _recipe(makefile: str, target: str) -> str:
    """Return the recipe body for *target* from the Makefile text."""
    lines = makefile.splitlines()
    start = next(
        index
        for index, line in enumerate(lines)
        if line.startswith(f"{target}:")
    )
    body: list[str] = []
    for line in lines[start + 1 :]:
        if not line.startswith(("\t", " ")):
            break
        body.append(line)
    assert body, f"the Makefile must give {target} a recipe"
    return "\n".join(body)


def test_pgtestkit_version_comes_from_cargo_lock() -> None:
    """A hand-pinned worker version could drift from the library dependency."""
    makefile = _read(MAKEFILE)
    assert re.search(
        r"^PGTESTKIT_VERSION\s*:=\s*\$\(shell awk .*Cargo\.lock",
        makefile,
        re.MULTILINE,
    ), "PGTESTKIT_VERSION must be read from Cargo.lock"


def test_test_target_checks_pgtestkit_tools() -> None:
    """Dropping the prerequisite would let a missing or stale worker run tests."""
    makefile = _read(MAKEFILE)
    assert re.search(
        r"^test:\s+check-pgtestkit-tools",
        makefile,
        re.MULTILINE,
    ), "make test must depend on check-pgtestkit-tools"


def test_check_target_covers_version_and_sibling_worker() -> None:
    """The check must compare pgtestkit's version and keep pg_worker beside it."""
    recipe = _recipe(_read(MAKEFILE), "check-pgtestkit-tools")
    assert "--version" in recipe, "the check must query pgtestkit --version"
    assert "pg_worker" in recipe, "the check must require pg_worker"
    assert "PG_EMBEDDED_WORKER" in recipe, (
        "the check must honour PG_EMBEDDED_WORKER"
    )
    assert "worker_dir" in recipe and "setup_dir" in recipe, (
        "the check must compare the worker and setup binary directories"
    )
    assert "pgtestkit_sha256" in recipe and "pg_worker_sha256" in recipe, (
        "the check must verify the recorded release binary digests"
    )


def test_prepare_target_installs_release_archive() -> None:
    """Source builds would make CI depend on a compiler and crates.io builds."""
    makefile = _read(MAKEFILE)
    recipe = _recipe(makefile, "prepare-pg-worker")
    assert "cargo binstall" in recipe, "prepare-pg-worker must use cargo binstall"
    assert "crate-meta-data,quick-install" in recipe, (
        "prepare-pg-worker must restrict binstall to prebuilt release strategies"
    )
    assert "pgtestkit@$$expected" in recipe, (
        "prepare-pg-worker must install the Cargo.lock version"
    )
    assert re.search(r"^PGTESTKIT_INSTALL_ROOT\s*\?=", makefile, re.MULTILINE), (
        "the Makefile must resolve the cargo-binstall install root explicitly"
    )
    assert '--root "$$install_root"' in recipe, (
        "prepare-pg-worker must install into the root it stamps"
    )


def test_prepare_writes_install_stamp_and_rejects_changed_sibling(
    tmp_path: Path,
) -> None:
    """A replaced worker in the same directory must fail the install check."""
    project, shadow_dir, install_root, env = _fixture_project(tmp_path)
    prepared = _run_make(project, env, "prepare-pg-worker")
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
    expected_stamp = (
        "version=0.9.0\n"
        f"pgtestkit_sha256={_sha256(setup)}\n"
        f"pg_worker_sha256={_sha256(worker)}\n"
    )
    assert stamp.read_text(encoding="utf-8") == expected_stamp, (
        "prepare-pg-worker must record the version and digests of both binaries"
    )
    checked = _run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode == 0, (
        f"check-pgtestkit-tools rejected the fresh install: "
        f"{checked.stdout}{checked.stderr}"
    )
    _write_executable(worker, "#!/bin/sh\nexit 1\n")
    stale = _run_make(project, env, "check-pgtestkit-tools")
    assert stale.returncode != 0, (
        "check-pgtestkit-tools accepted a replaced pg_worker in the same directory"
    )
    assert "does not match" in stale.stderr, (
        f"the check must explain the metadata mismatch: {stale.stderr}"
    )
    reinstalled = _run_make(project, env, "prepare-pg-worker")
    assert reinstalled.returncode == 0, (
        f"prepare-pg-worker did not repair a mismatched sibling: "
        f"{reinstalled.stdout}{reinstalled.stderr}"
    )
    rechecked = _run_make(project, env, "check-pgtestkit-tools")
    assert rechecked.returncode == 0, (
        f"check-pgtestkit-tools rejected the repaired install: "
        f"{rechecked.stdout}{rechecked.stderr}"
    )


def test_prepare_stamp_ignores_shadowing_path_pair(tmp_path: Path) -> None:
    """A shadowing version-matching pair earlier on PATH must not be stamped."""
    project, shadow_dir, install_root, env = _fixture_project(tmp_path)
    _write_executable(
        shadow_dir / "pgtestkit",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n"
        "    printf 'pgtestkit 0.9.0\\n'\n    exit 0\nfi\nexit 1\n",
    )
    _write_executable(
        shadow_dir / "pg_worker", "#!/bin/sh\n# stale shadow worker\nexit 1\n"
    )
    prepared = _run_make(project, env, "prepare-pg-worker")
    install_bin = install_root / "bin"
    setup = install_bin / "pgtestkit"
    worker = install_bin / "pg_worker"
    stamp = install_bin / ".pgtestkit-install"
    assert stamp.is_file(), (
        "prepare-pg-worker must stamp the binaries in the install root; "
        f"stdout={prepared.stdout} stderr={prepared.stderr}"
    )
    expected_stamp = (
        "version=0.9.0\n"
        f"pgtestkit_sha256={_sha256(setup)}\n"
        f"pg_worker_sha256={_sha256(worker)}\n"
    )
    assert stamp.read_text(encoding="utf-8") == expected_stamp, (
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
    (shadow_dir / "pgtestkit").unlink()
    (shadow_dir / "pg_worker").unlink()
    checked = _run_make(project, env, "check-pgtestkit-tools")
    assert checked.returncode == 0, (
        f"check-pgtestkit-tools rejected the unshadowed install: "
        f"{checked.stdout}{checked.stderr}"
    )


def test_test_target_binds_verified_worker_past_stale_local_worker(
    tmp_path: Path,
) -> None:
    """A stale target/debug/pg_worker must not win over the verified PATH worker."""
    project, _shadow_dir, install_root, env = _fixture_project(tmp_path)
    prepared = _run_make(project, env, "prepare-pg-worker")
    assert prepared.returncode == 0, (
        f"prepare-pg-worker failed: {prepared.stdout}{prepared.stderr}"
    )
    stale_worker = project / "target" / "debug" / "pg_worker"
    stale_worker.parent.mkdir(parents=True)
    _write_executable(stale_worker, "#!/bin/sh\n# stale local worker\nexit 1\n")
    capture = tmp_path / "captured-worker"
    env["PGTESTKIT_TEST_CAPTURE"] = str(capture)
    tested = _run_make(project, env, "test")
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
    document = load_workflow(_read(path))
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
        workflow = _read(path)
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
    workflow = _read(COVERAGE_MAIN)
    assert "runs-on: ubuntu-24.04" in workflow, (
        "coverage-main must run on the supported Ubuntu 24.04 image"
    )
    assert "runs-on: ubuntu-latest" not in workflow, (
        "ubuntu-latest resolves to an unsupported image"
    )
