"""Fixture helpers for pgtestkit provisioning and stamp contract tests.

The contract tests copy the repository Makefile into a temporary project and
drive it with a fake cargo executable. Keeping the fixture in one module lets
the tests share the separated shadowing, Cargo install-root, and stamp layout
without repeating shell stubs.
"""

from __future__ import annotations

import hashlib
import os
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MAKEFILE = ROOT / "Makefile"
PGTESTKIT_VERSION = "0.9.1"
CARGO_STUB = """#!/bin/sh
set -eu
if [ "$1" = "binstall" ]; then
    if [ -n "${PGTESTKIT_BINSTALL_ARGS:-}" ]; then
        printf '%s\\n' "$@" > "$PGTESTKIT_BINSTALL_ARGS"
    fi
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
    printf 'pgtestkit __PGTESTKIT_VERSION__\\n'
    exit 0
fi
if [ -n "${PGTESTKIT_TEST_MODE_CAPTURE:-}" ] && [ -n "${PG_RUNTIME_DIR:-}" ]; then
    stat -c '%a' "$(dirname "$PG_RUNTIME_DIR")" > "$PGTESTKIT_TEST_MODE_CAPTURE"
fi
if [ -n "${PGTESTKIT_WARM_POPULATE:-}" ]; then
    mkdir -p "$PG_BINARY_CACHE_DIR"
    printf 'warm\\n' > "$PG_BINARY_CACHE_DIR/postgres.tar.gz"
fi
exit 0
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
""".replace("__PGTESTKIT_VERSION__", PGTESTKIT_VERSION)


def read_text(path: Path) -> str:
    """Return the UTF-8 text of *path*."""
    return path.read_text(encoding="utf-8")


def sha256(path: Path) -> str:
    """Return the hexadecimal SHA-256 digest of *path*."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_executable(path: Path, content: str) -> None:
    """Write an executable shell script at *path*."""
    path.write_text(content, encoding="utf-8")
    path.chmod(0o755)


def stamp_text(format_version: str | None, setup: Path, worker: Path) -> str:
    """Return expected install-stamp text for *setup* and *worker*.

    Passing ``None`` omits the format line, producing the legacy stamp shape
    that the current checker must reject.
    """
    format_line = "" if format_version is None else f"format={format_version}\n"
    return (
        f"{format_line}version={PGTESTKIT_VERSION}\n"
        f"pgtestkit_sha256={sha256(setup)}\n"
        f"pg_worker_sha256={sha256(worker)}\n"
    )


def fixture_project(
    tmp_path: Path,
    inherited: dict[str, str] | None = None,
) -> tuple[Path, Path, Path, dict[str, str]]:
    """Create a minimal project with separate shadowing and install paths.

    ``inherited`` seeds the copied environment before the fixture strips and
    pins its own variables, so tests can simulate hostile inherited exports
    without mutating the process environment.
    """
    project = tmp_path / "project"
    project.mkdir()
    (project / "Makefile").write_text(read_text(MAKEFILE), encoding="utf-8")
    (project / "Cargo.lock").write_text(
        f'[[package]]\nname = "pgtestkit"\nversion = "{PGTESTKIT_VERSION}"\n',
        encoding="utf-8",
    )
    shadow_dir = tmp_path / "shadow-bin"
    shadow_dir.mkdir()
    install_root = tmp_path / "install-root"
    cargo_home = tmp_path / "cargo-home"
    cargo_home.mkdir()
    write_executable(shadow_dir / "cargo", CARGO_STUB)
    write_executable(shadow_dir / "cargo-binstall", "#!/bin/sh\nexit 0\n")
    env = os.environ.copy()
    if inherited:
        env.update(inherited)
    for key in (
        "GITHUB_TOKEN",
        "GH_TOKEN",
        "MFLAGS",
        "MAKEFLAGS",
        "PG_EMBEDDED_WORKER",
        "CARGO",
        "CARGO_INSTALL_ROOT",
        "CARGO_HOME",
        "PGTESTKIT_INSTALL_ROOT",
        "PG_BINARY_CACHE_DIR",
        "PGTESTKIT_TEST_CAPTURE",
        "PGTESTKIT_BINSTALL_ARGS",
    ):
        env.pop(key, None)
    env["CARGO"] = str(shadow_dir / "cargo")
    env["CARGO_INSTALL_ROOT"] = str(install_root)
    env["CARGO_HOME"] = str(cargo_home)
    env["PGTESTKIT_INSTALL_ROOT"] = str(install_root)
    env["PATH"] = f"{shadow_dir}:{install_root / 'bin'}:/usr/bin:/bin"
    return project, shadow_dir, install_root, env


def run_make(
    project: Path, env: dict[str, str], *targets: str
) -> subprocess.CompletedProcess[str]:
    """Run *targets* in the fixture *project* and return the completed process."""
    return subprocess.run(
        ["make", "-C", str(project), *targets],
        env=env,
        check=False,
        capture_output=True,
        text=True,
    )


def recipe(makefile: str, target: str) -> str:
    """Return the recipe body for *target* from the Makefile text."""
    lines = makefile.splitlines()
    start = next(
        index for index, line in enumerate(lines) if line.startswith(f"{target}:")
    )
    body: list[str] = []
    for line in lines[start + 1 :]:
        if not line.startswith(("\t", " ")):
            break
        body.append(line)
    assert body, f"the Makefile must give {target} a recipe"
    return "\n".join(body)


def write_shadow_pair(shadow_dir: Path) -> None:
    """Write a version-matching pgtestkit and stale worker into *shadow_dir*."""
    write_executable(
        shadow_dir / "pgtestkit",
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then\n"
        f"    printf 'pgtestkit {PGTESTKIT_VERSION}\\n'\n    exit 0\nfi\nexit 1\n",
    )
    write_executable(
        shadow_dir / "pg_worker", "#!/bin/sh\n# stale shadow worker\nexit 1\n"
    )


def remove_shadow_pair(shadow_dir: Path) -> None:
    """Remove the shadowing pgtestkit and pg_worker from *shadow_dir*."""
    (shadow_dir / "pgtestkit").unlink()
    (shadow_dir / "pg_worker").unlink()
