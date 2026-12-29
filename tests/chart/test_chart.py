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


def _render(values: list[str]) -> dict[str, dict]:
    """Index the rendered release by resource kind for routing assertions."""
    manifests = subprocess.check_output(
        ["helm", "template", "preview", CHART, *values], text=True, timeout=30
    )
    return {doc["kind"]: doc for doc in yaml.safe_load_all(manifests) if doc}


def test_chart_renders(values: list[str]) -> None:
    """Both releases must lint and render the app, with local ingress enabled."""
    subprocess.run(["helm", "lint", CHART, *values], check=True, timeout=30)
    kinds = _render(values).keys()
    assert {"Deployment", "Service"} <= kinds, kinds
    assert ("Ingress" in kinds) == bool(values), kinds


@pytest.mark.parametrize(
    ("overrides", "listener", "public_port"),
    [
        ([], 8080, 8080),
        (
            ["--set", "container.port=9090,service.portName=public,service.port=80"],
            9090,
            80,
        ),
        (["--set", "container.port=65535,service.targetPort=65535"], 65535, 8080),
    ],
)
def test_listener(
    values: list[str], overrides: list[str], listener: int, public_port: int
) -> None:
    """Resolve named and numeric targets against the actual application binding."""
    release = _render([*values, *overrides])
    pod = release["Deployment"]["spec"]["template"]["spec"]
    (app,) = pod["containers"]
    (port,) = app["ports"]
    bindings = [e for e in app["env"] if e["name"] == "CORBUSIER_PORT"]
    assert [e["value"] for e in bindings] == [str(listener)]
    assert port["containerPort"] == listener
    (service,) = release["Service"]["spec"]["ports"]
    assert service["port"] == public_port
    assert service["targetPort"] in (listener, port["name"])
    for probe in ("readinessProbe", "livenessProbe", "startupProbe"):
        assert app[probe]["httpGet"]["port"] in (listener, port["name"]), probe


@pytest.mark.parametrize(
    ("setting", "diagnostic"),
    [
        ("service.port=0", "schema"),
        ("container.port=0", "schema"),
        ("container.port=65536", "schema"),
        ("service.targetPort=other", "schema"),
        ("service.targetPort=9090", "match container.port"),
        ("container.readinessProbe.httpGet.port=9090", "match container.port"),
        (
            "container.startupProbe.httpGet=null,container.startupProbe.tcpSocket.port=9",
            "match container.port",
        ),
        ("config.CORBUSIER_PORT=9090", "schema"),
        ("secretEnvFromKeys.CORBUSIER_PORT=port", "schema"),
    ],
)
def test_invalid_listener(values: list[str], setting: str, diagnostic: str) -> None:
    """Reject port mismatches and secondary environment sources before deployment."""
    result = subprocess.run(
        ["helm", "template", "preview", CHART, *values, "--set", setting],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    assert result.returncode != 0, f"Helm accepted {setting}"
    assert diagnostic in result.stderr, result.stderr
