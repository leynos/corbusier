/** @file Lint script that detects hard-coded strings in JSX and field validation.
 *
 * The linter flags user-facing JSX text and selected JSX attributes
 * unless they are wrapped in `t(...)`, suppressed by semantic-lint
 * directives, or placed inside explicitly ignored regions such as
 * `<code>`, `<pre>`, or `data-i18n-ignore`.
 *
 * This mirrors the general semantic-lint pattern used elsewhere in the
 * repo: TypeScript AST parsing, `Bun.Glob` file discovery, config from
 * `tools/semantic-lint.config.json`, and `file:line:col` output.
 */

import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import ts from 'typescript';
import { z } from 'zod';
import {
  collectLintDirectives,
  type LintDirectives,
  shouldSkipNode,
} from './hardcoded-directives';
import { validationMessage } from './validation-message';

interface HardcodedStringsConfig {
  minWordLength: number;
  userFacingAttributes: string[];
}

const UserFacingAttributesSchema = z.array(z.string());
const HardcodedStringsConfigSchema = z.object({
  minWordLength: z.number().optional(),
  userFacingAttributes: UserFacingAttributesSchema.optional(),
});
const SemanticConfigSchema = z.object({
  hardcodedStrings: HardcodedStringsConfigSchema.optional(),
});

interface Violation {
  file: string;
  line: number;
  column: number;
  text: string;
  kind: 'jsx-text' | 'attribute' | 'validation';
}

/** Shared state for a single-file analysis pass. */
interface VisitContext {
  filePath: string;
  wordRegex: RegExp;
  attrSet: Set<string>;
  source: ts.SourceFile;
  directives: LintDirectives;
  results: Violation[];
}

const SCRIPT_DIR = path.dirname(fileURLToPath(import.meta.url));
const PROJECT_ROOT = path.resolve(SCRIPT_DIR, '..');
const CONFIG_PATH = path.resolve(
  PROJECT_ROOT,
  'tools/semantic-lint.config.json',
);

const DEFAULTS: HardcodedStringsConfig = {
  minWordLength: 2,
  userFacingAttributes: [
    'aria-label',
    'aria-description',
    'aria-placeholder',
    'placeholder',
    'title',
    'alt',
  ],
};

/** Load semantic-lint config with repo defaults for this rule. */
function loadConfig(): HardcodedStringsConfig {
  const raw = readFileSync(CONFIG_PATH, 'utf8');
  const config = SemanticConfigSchema.parse(JSON.parse(raw));
  const section = config.hardcodedStrings;
  const userFacingAttributes =
    section?.userFacingAttributes?.filter(
      (attribute) => attribute.trim().length > 0,
    ) ?? [];

  return {
    minWordLength:
      Number.isFinite(section?.minWordLength) && section.minWordLength > 0
        ? Math.floor(section.minWordLength)
        : DEFAULTS.minWordLength,
    userFacingAttributes:
      userFacingAttributes.length > 0
        ? userFacingAttributes
        : DEFAULTS.userFacingAttributes,
  };
}

/** Return the TypeScript files scanned by this rule. */
function getSourceFiles(): string[] {
  const glob = new Bun.Glob('src/**/*.{ts,tsx}');
  return [...glob.scanSync(PROJECT_ROOT)].map((filePath) =>
    path.resolve(PROJECT_ROOT, filePath),
  );
}

/**
 * Return true when the configured minimum word length is valid.
 *
 * @param value Candidate minimum word length.
 * @returns {boolean} Whether the value is a finite positive integer.
 */
function isValidMinLength(value: number): boolean {
  return Number.isFinite(value) && Number.isInteger(value) && value >= 1;
}

/** Build the Unicode-aware word matcher used to detect literals. */
export function buildWordRegex(minLength: number): RegExp {
  if (!isValidMinLength(minLength)) {
    throw new TypeError('minLength must be a finite positive integer');
  }

  return new RegExp(`\\p{L}{${minLength},}`, 'u');
}

/**
 * Return true when the node is a `t(...)` call expression.
 *
 * @param node Candidate AST node.
 * @returns {boolean} Whether the node is a translation call expression.
 */
function isTCallExpression(node: ts.Node): boolean {
  return (
    ts.isCallExpression(node) &&
    ts.isIdentifier(node.expression) &&
    node.expression.text === 't'
  );
}

/** Return true when `data-i18n-ignore` is enabled for a JSX attribute. */
function isEnabledI18nIgnoreAttribute(attribute: ts.JsxAttribute): boolean {
  if (attribute.initializer === undefined) {
    return true;
  }

  if (
    ts.isJsxExpression(attribute.initializer) &&
    attribute.initializer.expression?.kind === ts.SyntaxKind.TrueKeyword
  ) {
    return true;
  }

  return (
    ts.isStringLiteral(attribute.initializer) &&
    attribute.initializer.text === 'true'
  );
}

/** Detect `data-i18n-ignore` on an opening JSX element. */
function hasI18nIgnoreAttribute(element: ts.JsxOpeningLikeElement): boolean {
  return element.attributes.properties.some((attribute) => {
    if (
      !ts.isJsxAttribute(attribute) ||
      attribute.name.getText() !== 'data-i18n-ignore'
    ) {
      return false;
    }

    return isEnabledI18nIgnoreAttribute(attribute);
  });
}

/** Return true for JSX regions intentionally excluded from linting. */
function isIgnoredJsxElement(node: ts.Node): boolean {
  const opening = ts.isJsxElement(node) ? node.openingElement : node;
  if (!ts.isJsxOpeningLikeElement(opening)) return false;
  return (
    ['code', 'pre'].includes(opening.tagName.getText()) ||
    hasI18nIgnoreAttribute(opening)
  );
}

/**
 * Extract text content from a supported JSX attribute initializer.
 *
 * @param initializer Supported JSX attribute initializer node.
 * @returns {string | undefined} Extracted text when the initializer is static.
 */
function extractAttributeText(
  initializer: ts.JsxAttributeValue,
): string | undefined {
  const literal = ts.isJsxExpression(initializer)
    ? initializer.expression
    : initializer;
  if (literal && ts.isStringLiteralLike(literal)) return literal.text;
  return undefined;
}

/** Keep a common diagnostic shape for all three kinds of user-facing text. */
function report(
  ctx: VisitContext,
  node: ts.Node,
  kind: Violation['kind'],
  text: string,
): void {
  const { line, character } = ctx.source.getLineAndCharacterOfPosition(
    node.getStart(),
  );
  ctx.results.push({
    file: ctx.filePath,
    line: line + 1,
    column: character + 1,
    text: text.slice(0, 40),
    kind,
  });
}

function visitJsxAttribute(node: ts.JsxAttribute, ctx: VisitContext): void {
  if (!node.initializer || !ctx.attrSet.has(node.name.getText())) return;
  const text = extractAttributeText(node.initializer);
  if (text && ctx.wordRegex.test(text)) report(ctx, node, 'attribute', text);
}

function visitJsxText(node: ts.JsxText, ctx: VisitContext): void {
  if (ctx.wordRegex.test(node.text))
    report(ctx, node, 'jsx-text', node.text.trim());
}

function visitValidation(node: ts.BinaryExpression, ctx: VisitContext): void {
  const literal = validationMessage(node, ctx.wordRegex);
  if (literal) report(ctx, literal, 'validation', literal.text);
}

function checkNode(node: ts.Node, ctx: VisitContext): void {
  if (shouldSkipNode(node, ctx.source, ctx.directives)) return;
  if (ts.isBinaryExpression(node)) visitValidation(node, ctx);
  if (ts.isJsxText(node)) visitJsxText(node, ctx);
  if (ts.isJsxAttribute(node)) visitJsxAttribute(node, ctx);
}

export function analyseFile(
  filePath: string,
  wordRegex: RegExp,
  attrSet: Set<string>,
  results: Violation[],
): void {
  const sourceText = readFileSync(filePath, 'utf8');
  const source = ts.createSourceFile(
    filePath,
    sourceText,
    ts.ScriptTarget.Latest,
    true,
  );
  const directives = collectLintDirectives(sourceText, source);
  const ctx: VisitContext = {
    filePath,
    wordRegex,
    attrSet,
    source,
    directives,
    results,
  };

  const visit = (node: ts.Node) => {
    if (isIgnoredJsxElement(node)) return;
    if (isTCallExpression(node)) return;
    checkNode(node, ctx);
    ts.forEachChild(node, visit);
  };

  visit(source);
}

/** Run the rule across the project and print any violations. */
function main(): void {
  const config = loadConfig();
  const wordRegex = buildWordRegex(config.minWordLength);
  const attrSet = new Set(config.userFacingAttributes);
  const violations: Violation[] = [];

  for (const file of getSourceFiles()) {
    analyseFile(file, wordRegex, attrSet, violations);
  }

  for (const v of violations) {
    const displayPath = path.relative(PROJECT_ROOT, v.file);
    const label = {
      'jsx-text': 'hard-coded JSX text',
      attribute: `hard-coded "${v.text}" in user-facing attribute`,
      validation: `hard-coded "${v.text}" in validation message`,
    }[v.kind];
    console.error(`${displayPath}:${v.line}:${v.column} ${label}`);
  }

  if (violations.length > 0) {
    console.error(
      `\n${violations.length} hard-coded string${violations.length > 1 ? 's' : ''} found. Wrap in t() for localisation.`,
    );
    process.exitCode = 1;
  }
}

if (import.meta.main) {
  main();
}
