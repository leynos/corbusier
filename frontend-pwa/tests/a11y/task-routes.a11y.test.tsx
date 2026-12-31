/**
 * Accessibility tests for the task route pages.
 *
 * The suite renders fixture-backed routes with `renderApp` and asserts zero
 * automated axe violations via the shared `axe` helper.
 */
import { fixtureSeedTaskId } from '../../src/task_slice/fixture-ids';
import { renderApp } from '../../src/test/test-utils';
import { axe } from '../utils/axe';

describe('task route accessibility', () => {
  it('renders the task create route without axe violations', async () => {
    const { container } = await renderApp({ initialPath: '/tasks/new' });

    expect(await axe(container)).toHaveNoViolations();
  });

  it('renders the task detail route without axe violations', async () => {
    const { container } = await renderApp({
      initialPath: `/tasks/${fixtureSeedTaskId}`,
    });

    expect(await axe(container)).toHaveNoViolations();
  });
});
