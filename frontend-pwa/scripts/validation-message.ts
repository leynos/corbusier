/** @file Recognize literal validation prose at the field assignment site. */
import ts from 'typescript';

function isErrorField(left: ts.Expression): boolean {
  if (
    !ts.isPropertyAccessExpression(left) &&
    !ts.isElementAccessExpression(left)
  ) {
    return false;
  }
  return ts.isIdentifier(left.expression) && left.expression.text === 'errors';
}

/**
 * Return the literal for diagnostics, preserving its source position.
 * For example, `errors.title = 'Required'` yields the right-hand node,
 * whereas `errors.title = 'task.form.error.title'` uses a catalogue key.
 */
export function validationMessage(
  node: ts.BinaryExpression,
  word: RegExp,
): ts.StringLiteralLike | undefined {
  if (node.operatorToken.kind !== ts.SyntaxKind.EqualsToken) return;
  if (!isErrorField(node.left) || !ts.isStringLiteralLike(node.right)) return;
  const text = node.right.text;
  const isKey = /^[a-zA-Z][\w-]*(?:\.[\w-]+)+$/u.test(text);
  if (word.test(text) && !isKey) return node.right;
}
