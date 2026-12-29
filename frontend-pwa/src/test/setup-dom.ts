/**
 * Shared DOM setup for the standard and accessibility Vitest suites.
 *
 * The module installs jest-dom matchers and provides a no-op `window.scrollTo`
 * implementation for JSDOM-based tests.
 */
import '@testing-library/jest-dom/vitest';

window.scrollTo = () => {};
