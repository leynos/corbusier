# Honour required Secret keys (Khufu 3.3.3 prerequisite)

Status: Approved for implementation. Branch `khufu-3.3.3-secret`.

## Purpose and conformance basis

Corbusier `063a499f` must honour its existing chart schema before
[Khufu 3.3.3](https://github.com/leynos/khufu/blob/bf4d5c3/docs/roadmap.md) can
require both service URLs. This supports Khufu design section 7 without
changing the operators or adopting the runtime.

## Context and orientation

The Deployment uses Helm's default function, which treats false as empty. The
chart schema accepts a boolean and the values file defaults it to true.
CodeGraph found no existing Helm regression helper. No similar change budget
was identified.

## Constraints

Keep missing values optional. Preserve key names, image and probes. No cluster
access, credential handling or application changes.

## Tolerances (exception triggers)

Measure net additions with `git diff --numstat 063a499f`. Allow 90 code lines
for a rendering regression and template, zero configuration lines and 20
documentation lines for usage. Exclude ExecPlans. Stop for a changed schema,
new dependency or broader chart behaviour.

## Risks

Coercing a string can hide a configuration error. Retain schema validation.
Review both references independently.

## Verification plan

M1. Render with Helm 4.1.1 at the repository root.

```sh
helm template trial charts/corbusier -f charts/corbusier/values.local.yaml --set allowMissingSecret=false
```

Before the fix both DATABASE_URL and VALKEY_URL unexpectedly have
`optional: true`. Add a regression requiring false for both, then make the
template distinguish an absent key from a false one. Check omitted, true and
false values, reject a string via the schema, and compare the other rendered
fields. Assume the Helm CLI honours chart values. This finite truth table needs
no solver. Run `make fmt`, `make check-fmt`, `make lint`, `make test`,
`make markdownlint` and `make nixie` in order. Require zero exits. Revert the
chart change and test together if defaults regress. Withhold the dependent
contract until the chart passes.

## Progress

- [x] 2026-12-30 12:39 UTC. Reproduce both incorrect references.
- [x] 2026-12-30 12:42 UTC. M1. Correct and validate rendering.

## Surprises and discoveries

The existing schema already requires a Secret name when keys are mandatory.

## Decision log

Independent review required the absent-key default, strict boolean handling and
unchanged unrelated deployment fields. Preserve these in the tests.

## Outcomes and retrospective

Red rendering confirmed on both keys. No live validation claimed.

Revision note. The isolated test failed on the PostgreSQL key before the fix.
Requiring explicit false corrected both keys. The other Deployment fields
remained equal. Both tests passed with the following command.

```sh
uv run --no-project --python 3.14 --with pytest==9.0.2 --with pyyaml==6.0.3 python -m pytest -q tests/helm
```
