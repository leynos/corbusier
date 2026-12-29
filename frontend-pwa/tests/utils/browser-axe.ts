/** Scan the current Playwright page using the same rules as Vitest. */
import AxeBuilder from '@axe-core/playwright';
import { expect, type Page } from '@playwright/test';

import { sharedAxeRules } from './shared-axe-rules';

/** Run after a visible state assertion, for example after locating an alert. */
export async function expectAccessiblePage(page: Page) {
  const results = await new AxeBuilder({ page })
    .options({ rules: sharedAxeRules })
    .analyze();
  expect(results.violations).toEqual([]);
}
