/**
 * Accessibility tests for the task route pages.
 *
 * Wait for the requested state before scanning so a spinner cannot pass the
 * check in place of the loaded task, missing task, or error alert.
 */
import { screen } from '@testing-library/react';

import { fixtureNotFoundTaskId } from '../../src/task_slice/adapters/fixture/fixture-task-gateway';
import { createHttpTaskGateway } from '../../src/task_slice/adapters/http/http-task-gateway';
import { fixtureSeedTaskId } from '../../src/task_slice/fixture-ids';
import { renderApp } from '../../src/test/test-utils';
import { axe } from '../utils/axe';

describe('task route accessibility', () => {
  it('renders the task create route without axe violations', async () => {
    const { container } = await renderApp({ initialPath: '/tasks/new' });

    expect(
      await screen.findByRole('heading', {
        name: 'Create task from issue metadata',
      }),
    ).toBeVisible();
    expect(await axe(container)).toHaveNoViolations();
  });

  it.each([
    [fixtureSeedTaskId, 'Stabilise fixture-backed task slice'],
    [fixtureNotFoundTaskId, 'Task not found'],
  ])('checks task %s showing "%s"', async (taskId, heading) => {
    const { container } = await renderApp({ initialPath: `/tasks/${taskId}` });

    expect(await screen.findByRole('heading', { name: heading })).toBeVisible();
    expect(await axe(container)).toHaveNoViolations();
  });

  it('checks the error alert after a failed task fetch', async () => {
    const gateway = createHttpTaskGateway('/api/v1', async () => {
      throw new TypeError('Network unavailable');
    });
    const { container } = await renderApp({
      initialPath: `/tasks/${fixtureSeedTaskId}`,
      gateway,
    });

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Something went wrong loading the task.',
    );
    expect(await axe(container)).toHaveNoViolations();
  });
});
