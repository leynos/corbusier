# Declare Corbusier validation inputs (Khufu 3.3.3)

Status: Approved for draft implementation on `khufu-3.3.3-contract`.

## Purpose and conformance basis

Make both named Secret bindings discoverable by the installed Khufu candidate.
Follow
[task 3.3.3](https://github.com/leynos/khufu/blob/bf4d5c3/docs/roadmap.md), the
[design](https://github.com/leynos/khufu/blob/bf4d5c3/docs/khufu-design.md)
sections 6, 7 and 12, and accepted decisions 0001 to 0004.

## Context and orientation

At `063a499f` the Dockerfile builds the server from the checkout. The chart at
`charts/corbusier` uses individual keys from `existingSecretName`.
`scripts/local_k8s/deployment.py` combines the application PostgreSQL URI and
password-encoded Redis URI. CodeGraph located these helpers and health
implementation. No comparable contract budget history exists here.

## Constraints

Keep rootless kind, shared operators and existing preview defaults. Do not
store credentials, promote an unqualified lock or change application behaviour.
Neither health endpoint proves authentication. Do not switch Make targets,
install a release or claim migration.

## Tolerances (exception triggers)

Use `git diff --numstat 063a499f` after staging. Allow 65 net configuration
lines across the contract and overlay, 65 net documentation lines for manual
verification in the guide, and zero code lines. Exclude ExecPlans. Stop for a
changed binding model or application code requirement.

## Risks

A wrong Secret path can silently leave environment entries optional. Render
with a distinctive name and require two non-optional references.

## Milestones and verification plan

M1 exercises discovery and rendering. Build the wheel with `uv build --wheel`
at Khufu PR 94 revision `b4c5f4a362432c412d511a04492a9ff02e419c3c` and install
the wheel in a fresh Python 3.14 environment. Run from Corbusier with that
environment active, first before and then after adding the declaration.

```sh
python -I -c 'from pathlib import Path
from khufu.adapters.contract import Checkout
from khufu.application.contract import discover
assert discover(Checkout(Path.cwd())).application == "corbusier"'
helm template trial charts/corbusier -f charts/corbusier/values.khufu.yaml --set existingSecretName=trial
```

Expect ContractError before and successful discovery after. Inspect the
Deployment for the exact keys, selected image and pull policy. Require no
Ingress and no generated Secret. Substitute a wrong key and require the same
assertions to fail. Assume Helm implements its documented values precedence.
This finite configuration needs no formal proof. Revert the two new files and
guide together to restore the previous checkout.

Run `make fmt`, `make check-fmt`, `make lint`, `make test`, `make markdownlint`
and `make nixie` sequentially. Require zero exits.

M2 requires finished Khufu 3.2 and actual client wiring. On a qualified
rootless cluster verify PostgreSQL authentication and migrations, Valkey
authentication and a declared operation using both, then verify teardown. Do
not invent a successful operation when no suitable client exists.

## Progress

- [x] 2026-12-30 12:37 UTC. Confirm chart inputs and red discovery.
- [x] M1. Demonstrate discovery and rendering.
- [ ] M2. Exercise both services.

## Surprises and discoveries

The default health implementation always reports healthy.

## Decision log

Review confirmed the local overlay enables empty-host ingress and allows image
pulls. Use a separate overlay and require both keys.

## Outcomes and retrospective

The isolated candidate refused the original checkout. Live checks are pending.

Revision note. The prerequisite branch `khufu-3.3.3-secret` corrects explicit
false handling. Khufu PR 94 installed on CPython 3.14.7 discovered this checkout
after adding the contract. Wheel SHA-256 was
`becd10512f8444779bcb6edbcb36f734cc32ed24c650e67da594e3736c4e5d5c`.
Helm 4.1.1 with the guide's arguments rendered the selected image, both
required references, both probes and no Ingress or generated Secret.
Appending `--set secretEnvFromKeys.DATABASE_URL=WRONG` failed the exact
reference comparison. No live resources were created. Measure the contract
delta against the prerequisite to exclude its separately reviewed changes.
