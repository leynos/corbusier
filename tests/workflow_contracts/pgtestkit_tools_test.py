"""Contract tests for pgtestkit worker provisioning and version alignment.

The embedded PostgreSQL harness needs the `pgtestkit` setup binary and a
matching sibling `pg_worker`. These tests hold the Makefile and both coverage
workflows to that rule: `make test` must verify the tools against `Cargo.lock`,
CI must install the pinned release archive rather than building a worker from
source, and the warm-up step must populate the binary cache before tests run.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Any

from workflow_loader import load_workflow
from workflow_reading import steps as workflow_steps

ROOT = Path(__file__).resolve().parents[2]
MAKEFILE = ROOT / "Makefile"
CI = ROOT / ".github" / "workflows" / "ci.yml"
COVERAGE_MAIN = ROOT / ".github" / "workflows" / "coverage-main.yml"


def _read(path: Path) -> str:
    """Return the text of *path*."""
    return path.read_text(encoding="utf-8")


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


def test_prepare_target_installs_release_archive() -> None:
    """Source builds would make CI depend on a compiler and crates.io builds."""
    recipe = _recipe(_read(MAKEFILE), "prepare-pg-worker")
    assert "cargo binstall" in recipe, "prepare-pg-worker must use cargo binstall"
    assert "crate-meta-data,quick-install" in recipe, (
        "prepare-pg-worker must restrict binstall to prebuilt release strategies"
    )
    assert "pgtestkit@$$expected" in recipe, (
        "prepare-pg-worker must install the Cargo.lock version"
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
