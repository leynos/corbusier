"""Exercise the application chart through Helm without a Kubernetes cluster."""

from __future__ import annotations

import subprocess
from pathlib import Path

import pytest
import yaml

CHART = Path(__file__).resolve().parents[2] / "charts" / "corbusier"


@pytest.fixture(params=["defaults", "local"])
def values(request: pytest.FixtureRequest) -> list[str]:
    """Select the default release or the local preview overlay."""
    if request.param == "local":
        return ["--values", str(CHART / "values.local.yaml")]
    return []


def test_chart_renders(values: list[str]) -> None:
    """Both releases must lint and render the app, with local ingress enabled."""
    subprocess.run(["helm", "lint", CHART, *values], check=True, timeout=30)
    manifests = subprocess.check_output(
        ["helm", "template", "preview", CHART, *values], text=True, timeout=30
    )
    kinds = {doc["kind"] for doc in yaml.safe_load_all(manifests) if doc}
    assert {"Deployment", "Service"} <= kinds, kinds
    assert ("Ingress" in kinds) == bool(values), kinds


def test_schema_rejects_invalid_port(values: list[str]) -> None:
    """A port outside the service range must fail schema validation."""
    result = subprocess.run(
        ["helm", "template", "preview", CHART, *values, "--set", "service.port=0"],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert result.returncode != 0, "Helm accepted a zero service port"
    assert "schema" in result.stderr and "port" in result.stderr, result.stderr
