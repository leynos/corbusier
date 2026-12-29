"""Check that CI runs the same blocking diagram validation as local builds."""

from pathlib import Path
import subprocess

import pytest

from workflow_loader import repository_workflows
from workflow_reading import jobs


def test_mermaid_gate_follows_markdown_lint() -> None:
    """Check that the build installs the renderer before enforcing the gate."""
    build = jobs(repository_workflows()["ci.yml"])["build-test"]
    steps = build["steps"]
    assert isinstance(steps, list)
    actions = [str(step.get("uses", "")).split("@")[0] for step in steps]
    lint = actions.index("DavidAnson/markdownlint-cli2-action")
    uv = actions.index("astral-sh/setup-uv")
    install = actions.index("leynos/shared-actions/.github/actions/install-nixie")
    checks = [i for i, step in enumerate(steps) if step.get("run") == "make nixie"]
    assert len(checks) == 1, "CI must run the local Mermaid gate once"
    check = checks[0]
    assert uv < install, "install-nixie requires uv on PATH"
    assert lint < install < check
    for step in (steps[install], steps[check]):
        assert "if" not in step
        assert not step.get("continue-on-error")


@pytest.mark.parametrize("validator", ["true", "false"])
def test_mermaid_failure_propagates(validator: str) -> None:
    """A validation error must make the real Make target fail."""
    result = subprocess.run(
        ["make", "nixie", f"NIXIE={validator}"],
        cwd=Path(__file__).resolve().parents[2],
        capture_output=True,
        check=False,
        timeout=30,
    )
    assert (result.returncode == 0) == (validator == "true"), result.stderr
