/** @file Task state transitions for adapters that own the current task. */
import type { TaskState } from './task';

const allowedTransitions: Readonly<Record<TaskState, readonly TaskState[]>> = {
  abandoned: [],
  done: [],
  draft: ['in_progress', 'in_review', 'abandoned'],
  in_progress: ['in_review', 'paused', 'done', 'abandoned'],
  in_review: ['in_progress', 'done', 'abandoned'],
  paused: ['in_progress', 'abandoned'],
};

/**
 * Check a transition against the state held by the writer.
 *
 * @example
 * `canTransition('draft', 'in_review')` returns true.
 * `canTransition('done', 'draft')` returns false.
 */
export function canTransition(current: TaskState, target: TaskState): boolean {
  return allowedTransitions[current].includes(target);
}
