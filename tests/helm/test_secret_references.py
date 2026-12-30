"""Render both service connections using Helm and the existing preview values."""

import subprocess
from pathlib import Path

import yaml

_CHART = Path(__file__).resolve().parents[2] / "charts/corbusier"


def _render(*args: str) -> subprocess.CompletedProcess[str]:
    """Render the local preview, for example with mandatory service URLs."""
    return subprocess.run(
        [
            "helm",
            "template",
            "trial",
            str(_CHART),
            "-f",
            str(_CHART / "values.local.yaml"),
            *args,
        ],
        capture_output=True,
        text=True,
        timeout=15,
        check=False,
    )


def test_required_urls() -> None:
    """Changing optionality must leave the image, probes and other fields intact."""
    reference = None
    for value, expected in (
        (None, True),
        ("null", True),
        ("true", True),
        ("false", False),
    ):
        flags = ["--set", f"allowMissingSecret={value}"] if value else []
        result = _render(*flags)
        assert result.returncode == 0, result.stderr
        (deployment,) = [
            obj
            for obj in yaml.safe_load_all(result.stdout)
            if obj and obj["kind"] == "Deployment"
        ]
        (container,) = deployment["spec"]["template"]["spec"]["containers"]
        refs = {
            item["name"]: item["valueFrom"]["secretKeyRef"]
            for item in container["env"]
            if "secretKeyRef" in item["valueFrom"]
        }
        assert set(refs) == {"DATABASE_URL", "VALKEY_URL"}, "Missing connection"
        for key, ref in refs.items():
            assert ref.pop("optional") is expected, f"Wrong optionality for {key}"
            assert ref == {"name": "corbusier", "key": key}, "Wrong Secret"
        if reference is None:
            reference = deployment
        assert deployment == reference, "Unrelated deployment fields changed"


def test_reject_string() -> None:
    """The chart schema must refuse string-valued booleans."""
    result = _render("--set-string", "allowMissingSecret=false")
    assert result.returncode != 0, "String accepted"
    assert "allowMissingSecret" in result.stderr, "Wrong refusal"
