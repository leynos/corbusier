/** @file Interpret semantic lint directives for both TS and TSX source. */
import ts from 'typescript';

export interface LintDirectives {
  readonly disabledLines: Set<number>;
  readonly fileLevelDisabled: boolean;
}

/** Collect semantic-lint disable directives for line- and file-scope skips. */
export function collectLintDirectives(
  sourceText: string,
  source: ts.SourceFile,
): LintDirectives {
  const disabledLines = new Set<number>();
  let fileLevelDisabled = false;
  const seenRanges = new Set<string>();
  const disablePattern =
    /semantic-lint:disable\s+hardcoded-strings(?:\s+(\w+))?/u;

  const markRange = (range: ts.CommentRange): void => {
    const key = `${range.pos}:${range.end}`;
    if (seenRanges.has(key)) {
      return;
    }
    seenRanges.add(key);

    const raw = sourceText.slice(range.pos, range.end);
    const match = disablePattern.exec(raw);
    if (!match) {
      return;
    }

    const line = source.getLineAndCharacterOfPosition(range.pos).line + 1;
    const scope = match[1];

    if (scope === 'file') {
      fileLevelDisabled = true;
      return;
    }

    disabledLines.add(line + 1);
  };

  const scanRanges = (ranges: readonly ts.CommentRange[] | undefined): void => {
    if (!ranges) {
      return;
    }

    for (const range of ranges) {
      markRange(range);
    }
  };

  const visit = (node: ts.Node): void => {
    scanRanges(ts.getLeadingCommentRanges(sourceText, node.pos));
    scanRanges(ts.getTrailingCommentRanges(sourceText, node.end));
    ts.forEachChild(node, visit);
  };

  scanRanges(ts.getLeadingCommentRanges(sourceText, 0));
  visit(source);

  return { disabledLines, fileLevelDisabled };
}

/** Check whether the current node falls under an active lint skip. */
export function shouldSkipNode(
  node: ts.Node,
  source: ts.SourceFile,
  directives: LintDirectives,
): boolean {
  if (directives.fileLevelDisabled) {
    return true;
  }

  const line =
    source.getLineAndCharacterOfPosition(node.getStart(source)).line + 1;
  return directives.disabledLines.has(line);
}
