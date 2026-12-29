/**
 * @file Shared test utilities for full-app render tests.
 *
 * Exports `renderApp`, which mounts the complete Corbusier PWA — including
 * routing, providers, and an injected `TaskSliceGateway` — into a JSDOM
 * environment using Testing Library. Use this helper for integration tests
 * that exercise route transitions or cross-cutting provider behaviour; use
 * component-local render helpers for unit tests that do not need routing.
 */
import { createMemoryHistory, RouterProvider } from '@tanstack/react-router';
import { act, render } from '@testing-library/react';

import { AppProviders } from '../app/providers';
import { createAppRouter } from '../app/router';
import { createFixtureTaskGateway } from '../task_slice/adapters/fixture/fixture-task-gateway';
import type { TaskSliceGateway } from '../task_slice/ports/task-slice-gateway';

interface RenderAppOptions {
  initialPath?: string;
  gateway?: TaskSliceGateway;
}

/** Mounts the app with a gateway and waits for its initial route to load. */
export async function renderApp({
  initialPath = '/tasks/new',
  gateway = createFixtureTaskGateway(),
}: RenderAppOptions = {}) {
  const history = createMemoryHistory({ initialEntries: [initialPath] });
  const router = createAppRouter();
  router.update({ history });

  const rendered = render(
    <AppProviders gateway={gateway}>
      <RouterProvider router={router} />
    </AppProviders>,
  );

  await act(async () => {
    await router.load();
  });

  return rendered;
}
