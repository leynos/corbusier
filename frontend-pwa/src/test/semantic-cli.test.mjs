/**
 * @file Exercise semantic lint scripts as commands against isolated project
 * fixtures.
 * The fixture copies only the script under test and shares installed packages;
 * it never changes the real frontend configuration or process environment.
 * Run through the frontend Vitest suite to check observable command outcomes.
 */
import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const frontendRoot = process.cwd();
let fixtureRoot;

/** Run one copied Bun script with its working directory set to the fixture. */
function runScript(name) {
  const script = path.join(fixtureRoot, 'scripts', name);
  copyFileSync(path.join(frontendRoot, 'scripts', name), script);
  if (name === 'check-hardcoded-strings.ts') {
    for (const helper of ['hardcoded-directives.ts', 'validation-message.ts']) {
      copyFileSync(
        path.join(frontendRoot, 'scripts', helper),
        path.join(fixtureRoot, 'scripts', helper),
      );
    }
  }
  const result = spawnSync('bun', [script], {
    cwd: fixtureRoot,
    encoding: 'utf8',
    timeout: 30_000,
  });
  if (result.error) {
    throw result.error;
  }
  return result;
}

/** Write the semantic-lint configuration consumed by the fixture commands. */
function writeConfig(config) {
  writeFileSync(
    path.join(fixtureRoot, 'tools', 'semantic-lint.config.json'),
    JSON.stringify(config),
  );
}

/** Supply one TSX source file for scripts that inspect component markup. */
function writeComponent(source) {
  writeFileSync(path.join(fixtureRoot, 'src', 'fixture.tsx'), source);
}

describe('semantic lint commands', () => {
  beforeEach(() => {
    fixtureRoot = mkdtempSync(path.join(tmpdir(), 'corbusier-semantic-'));
    for (const directory of ['scripts', 'src', 'tools']) {
      mkdirSync(path.join(fixtureRoot, directory));
    }
    symlinkSync(
      path.join(frontendRoot, 'node_modules'),
      path.join(fixtureRoot, 'node_modules'),
      'junction',
    );
  });

  it('distinguishes validation prose from message keys in TypeScript', () => {
    writeConfig({});
    writeFileSync(
      path.join(fixtureRoot, 'src', 'form.ts'),
      "errors.title = 'Title is required.'; errors.provider = 'task.form.error.provider';",
    );
    const result = runScript('check-hardcoded-strings.ts');
    expect(result.status).toBe(1);
    expect(result.stderr).toContain('form.ts:1:');
    expect(result.stderr).toContain('Title is required.');
    expect(result.stderr).not.toContain('task.form.error.provider');
  });

  afterEach(() => {
    rmSync(fixtureRoot, { recursive: true, force: true });
  });

  // Each case runs a fresh Bun process under its own Vitest deadline.
  it.each([
    ['default', {}, 1, '17 utilities (max 16)'],
    ['raised', { maxClasslistLength: 17 }, 0, ''],
  ])('checks 17 classes against the %s limit', (_, config, status, diagnostic) => {
    const classes = Array.from({ length: 17 }, (_, index) => `c${index}`).join(
      ' ',
    );
    writeComponent(`<div className="${classes}" />`);
    writeConfig(config);
    const result = runScript('check-classlist-length.ts');
    expect(result.status).toBe(status);
    if (diagnostic) expect(result.stderr).toContain(diagnostic);
  });

  it.each([
    0,
    0.5,
    -1,
    '16',
  ])('rejects an invalid class limit %s', (maxClasslistLength) => {
    writeConfig({ maxClasslistLength });
    const result = runScript('check-classlist-length.ts');
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain('maxClasslistLength');
  });

  it.each([
    ['one', 0],
    ['one two', 1],
  ])('floors a fractional limit to one for "%s"', (classes, status) => {
    writeConfig({ maxClasslistLength: 1.9 });
    writeComponent(`<div className="${classes}" />`);
    const result = runScript('check-classlist-length.ts');
    expect(result.status).toBe(status);
    if (status === 1) expect(result.stderr).toContain('2 utilities (max 1)');
  });

  it.each([
    ['warns by default', {}, 0],
    [
      'fails when configured',
      { nearDuplicateClasses: { failOnViolation: true } },
      1,
    ],
  ])('%s on repeated stacks', (_, config, status) => {
    writeComponent(
      '<><div className="flex gap-2 p-2 rounded-md" /><div className="flex gap-2 p-2 rounded-md" /></>',
    );
    writeConfig(config);
    const result = runScript('find-near-duplicate-classes.ts');
    expect(result.status).toBe(status);
    expect(result.stderr).toContain('Repeated class stack');
  });

  it.each([
    { minTokenCount: 0 },
    { maxJaccardDistance: 1.1 },
    { minOccurrences: 1.5 },
    { suppressPrefixes: ['safe-', 1] },
    { failOnViolation: 'yes' },
  ])('rejects invalid near-duplicate options %#', (options) => {
    writeConfig({ nearDuplicateClasses: options });
    const result = runScript('find-near-duplicate-classes.ts');
    expect(result.status).not.toBe(0);
    expect(result.stderr).toContain('nearDuplicateClasses');
  });

  it('checks static expressions outside ignored JSX regions', () => {
    writeConfig({});
    writeComponent(
      '<><pre>Example</pre><code title="Sample" /><div data-i18n-ignore>Ignored</div><button title={`Visible`} /><span title={dynamic} /></>',
    );
    const result = runScript('check-hardcoded-strings.ts');
    expect(result.status).toBe(1);
    expect(result.stderr).toContain('Visible');
    expect(result.stderr).toContain('1 hard-coded string found');
  });

  it('uses default user-facing attributes when the configured list is empty', () => {
    writeComponent('<button title="Save" />');
    writeConfig({ hardcodedStrings: { userFacingAttributes: [] } });
    const result = runScript('check-hardcoded-strings.ts');
    expect(result.status).toBe(1);
    expect(result.stderr).toContain('user-facing attribute');
  });

  it('honours configured attributes', () => {
    writeComponent('<button title="Save" />');
    writeConfig({ hardcodedStrings: { userFacingAttributes: ['data-label'] } });
    const configuredResult = runScript('check-hardcoded-strings.ts');
    expect(configuredResult.status).toBe(0);
  });

  it('rejects non-string attribute entries', () => {
    writeComponent('<button title="Save" />');
    writeConfig({ hardcodedStrings: { userFacingAttributes: ['title', 7] } });
    const invalidResult = runScript('check-hardcoded-strings.ts');
    expect(invalidResult.status).not.toBe(0);
    expect(invalidResult.stderr).toContain('userFacingAttributes');
  });

  it('ignores single letters by default', () => {
    writeComponent('<button>a</button>');
    writeConfig({});
    const defaultResult = runScript('check-hardcoded-strings.ts');
    expect(defaultResult.status).toBe(0);
  });

  it('flags single letters with a minimum word length of one', () => {
    writeComponent('<button>a</button>');
    writeConfig({ hardcodedStrings: { minWordLength: 1 } });
    const configuredResult = runScript('check-hardcoded-strings.ts');
    expect(configuredResult.status).toBe(1);
    expect(configuredResult.stderr).toContain('hard-coded JSX text');
  });

  describe('locale catalogues', () => {
    const localeDir = () => path.join(fixtureRoot, 'src', 'i18n');
    beforeEach(() => {
      mkdirSync(localeDir());
      writeFileSync(
        path.join(localeDir(), 'en-gb.ts'),
        'export const messages = { greeting: "Hello {name}" };\n',
      );
    });
    it('accepts matching messages', () => {
      writeFileSync(
        path.join(localeDir(), 'fr.ts'),
        'export const messages = { greeting: "Bonjour {name}" };\n',
      );

      const matchingResult = runScript('check-locale-vars.ts');
      expect(matchingResult.status).toBe(0);
      expect(matchingResult.stdout).toContain('Locale catalogues match');
    });

    it('rejects a non-string catalogue', () => {
      writeFileSync(
        path.join(localeDir(), 'fr.ts'),
        'export const messages = { greeting: 12 };\n',
      );
      const invalidResult = runScript('check-locale-vars.ts');
      expect(invalidResult.status).not.toBe(0);
      expect(invalidResult.stderr).toContain(
        'Expected exactly one message catalogue export',
      );
    });
  });
});
