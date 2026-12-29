# Corbusier task preview

Run these commands from the repository root with Bun installed. The first
command installs the locked dependencies and Playwright Chromium.

```sh
FRONTEND_INSTALL_FLAGS=--frozen-lockfile make frontend-install
make frontend-dev
```

Open <http://127.0.0.1:4173/tasks/new>. With no environment overrides, the
progressive web application (PWA) uses in-memory fixtures. Create a task and
check that its details appear. Reloading resets fixture changes.

## Connect to a development backend

Stop the fixture server first. Use a disposable development tenant and obtain a
short-lived bearer token from its operator. The backend must accept that token
and serve the task API at `/api/v1`. For a backend listening on loopback port
8080, run this Bash example in a fresh shell. Paste the token without the
`Bearer` prefix at the prompt.

```bash
(
  export VITE_TASK_GATEWAY_MODE=http
  export VITE_CORBUSIER_API_BASE_URL=/api/v1
  export CORBUSIER_API_PROXY_TARGET=http://127.0.0.1:8080
  read -rsp 'Development bearer token: ' CORBUSIER_DEV_BEARER_TOKEN || exit 1
  echo
  export CORBUSIER_DEV_BEARER_TOKEN
  make frontend-dev
)
```

Open the same form and submit a test issue. This writes to the live backend.
Check for a successful `POST /api/v1/tasks` in the browser network panel and
check that its details appear. Stop the server with Ctrl+C to leave the
subshell.

Only `http` selects the HTTP adapter. Any other value, including `vite-proxy`,
selects fixtures. The Vite development server proxies `/api` when a target
origin is set and adds the bearer header upstream when supplied. Keep the token
out of files and browser-visible `VITE_` variables. Leave
`CORBUSIER_API_PROXY_INSECURE_TLS` unset for certificate verification. The
literal value `true` disables verification for local HTTPS testing.

An absolute `VITE_CORBUSIER_API_BASE_URL` pointing to another origin bypasses
the local proxy. That origin must support browser access and authentication
independently. The static build preview has no development proxy.

## Checks and scripts

Continuous integration runs the following frontend checks from the root.

```sh
make frontend-lint
make frontend-typecheck
make frontend-docs-check
make frontend-test
make frontend-test-a11y
make frontend-localizability
make frontend-semantic
make frontend-e2e
```

The [package scripts](package.json) also run inside `frontend-pwa/`. Use
`bun run dev` for development or `bun run build` followed by `bun run preview`
to inspect the compiled site. The build rewrites tracked `dist/` files.
Playwright intercepts HTTP requests, so its passing tests do not establish that
the live backend accepted a token.
