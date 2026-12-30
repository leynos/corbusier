"""Exercise the Rust lint commands and CI hand-off without compiling crates."""

from __future__ import annotations

import os
import shlex
import subprocess
from pathlib import Path

import pytest
from workflow_loader import repository_workflows
from workflow_reading import jobs

ROOT = Path(__file__).resolve().parents[2]


@pytest.mark.parametrize("fail_at", ["", "doc", "clippy", "whitaker"])
def test_rust_lint_contract(tmp_path: Path, fail_at: str) -> None:
    """Each tool must receive the full policy and be able to fail the aggregate."""
    log = tmp_path / "commands"
    for tool in ("cargo", "whitaker"):
        stub = tmp_path / tool
        stub.write_text(
            "#!/bin/sh\n"
            "name=${0##*/}\n"
            'if [ "$name" = cargo ]; then name=$1; shift; fi\n'
            "flags=$RUSTFLAGS\n"
            'if [ "$name" = doc ]; then flags=$RUSTDOCFLAGS; fi\n'
            'printf "%s|%s|%s\\n" "$name" "$*" "$flags" >> "$LOG"\n'
            'test "$name" != "$FAIL_AT"\n',
            encoding="utf-8",
        )
        stub.chmod(0o700)

    # Skip unrelated prerequisites, including the workflow suite itself.
    result = subprocess.run(
        [
            "make",
            "lint",
            "MAKE=true",
            "-o",
            "interrogate",
            "-o",
            "test-workflow-contracts",
            "-o",
            "audit-commands-test",
            "-o",
            "yamllint",
            "-o",
            "actionlint",
            f"CARGO={tmp_path / 'cargo'}",
            f"WHITAKER={tmp_path / 'whitaker'}",
        ],
        cwd=ROOT,
        env={"PATH": os.environ["PATH"], "LOG": str(log), "FAIL_AT": fail_at},
        capture_output=True,
        text=True,
        check=False,
        timeout=15,
    )
    calls = [line.split("|") for line in log.read_text(encoding="utf-8").splitlines()]
    names = ["doc", "clippy", "whitaker"]
    if fail_at:
        assert result.returncode != 0, f"make lint ignored a failure of {fail_at}"
        assert [row[0] for row in calls] == names[: names.index(fail_at) + 1]
        return

    assert result.returncode == 0, result.stderr
    assert [row[0] for row in calls] == names
    doc, clippy, whitaker = calls
    assert set(shlex.split(doc[1])) == {"--all-features", "--no-deps"}
    assert shlex.split(doc[2]) == ["-D", "warnings"]
    coverage = ["--all-targets", "--all-features"]
    assert shlex.split(clippy[1]) == [*coverage, "--", "-D", "warnings"]
    assert shlex.split(whitaker[1]) == ["--all", "--", *coverage]
    assert shlex.split(whitaker[2])[:2] == ["-D", "warnings"]


def test_ci_installs_whitaker_before_make_lint() -> None:
    """Use the shared pin and installer defaults in the job that runs the gate."""
    steps = jobs(repository_workflows()["ci.yml"])["build-test"]["steps"]
    # shared_actions_pin_test checks that every shared action pins one full SHA.
    (installer,) = [
        step
        for step in steps
        if step.get("uses", "").startswith(
            "leynos/shared-actions/.github/actions/install-whitaker@"
        )
    ]
    (lint,) = [step for step in steps if step.get("run", "").strip() == "make lint"]
    assert steps.index(installer) < steps.index(lint)
    assert not {"installer-version", "suite-version"}.intersection(
        installer.get("with", {})
    )
    for step in (installer, lint):
        assert "if" not in step
        assert not step.get("continue-on-error", False)
