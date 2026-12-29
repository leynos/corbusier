/** Check both adapters against the Rust transition cases and model queued calls. */
import * as fc from 'fast-check';
import type { CreateTaskRequest, Task, TaskState } from '../../domain/task';
import type { TaskSliceGateway } from '../../ports/task-slice-gateway';
import { createHttpTaskGateway } from '../http/http-task-gateway';
import { createFixtureTaskGateway } from './fixture-task-gateway';

// Transpose src/task/tests/state_transition_tests.rs into allowed predecessors.
// This test oracle must never consult the production successor table.
const predecessors: Record<TaskState, readonly TaskState[]> = {
  draft: [],
  in_progress: ['draft', 'in_review', 'paused'],
  in_review: ['draft', 'in_progress'],
  paused: ['in_progress'],
  done: ['in_progress', 'in_review'],
  abandoned: ['draft', 'in_progress', 'in_review', 'paused'],
};

// SAFETY: The exhaustive local literal has only TaskState keys.
const states = Object.keys(predecessors) as TaskState[];
const request = {
  provider: 'github',
  repository: 'acme/widgets',
  issue_number: 85,
  title: 'Verify fixture ordering',
} satisfies CreateTaskRequest;

/** Model the server response, including the conflict for a forbidden edge. */
function transitionResponse(task: Task, target: TaskState, allowed: boolean) {
  if (!allowed) {
    return Response.json(
      {
        code: 'conflict',
        details: { reason: 'invalid_task_transition', taskId: task.id },
        message: 'Invalid task transition',
      },
      { status: 409 },
    );
  }
  const updated = JSON.stringify({ ...task, state: target });
  return new Response(`{
    "data": { "task": ${updated} },
    "error": null,
    "metadata": {
      "request_id": "transition",
      "timestamp": ${JSON.stringify(task.created_at)},
      "version": "v1"
    },
    "success": true
  }`);
}

describe('task transition contract', () => {
  it.each(
    states.flatMap((from) => states.map((to) => ({ from, to }))),
  )('$from → $to', async ({ from, to }) => {
    const initial = await createFixtureTaskGateway().createTask(request);
    const task = { ...initial, state: from };
    const fixture = createFixtureTaskGateway([task]);
    const allowed = predecessors[to].includes(from);
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(transitionResponse(task, to, allowed));
    const http = createHttpTaskGateway('/api/v1', fetchFn);
    for (const gateway of [fixture, http]) {
      const transition = gateway.transitionTask(task.id, to);
      await (allowed
        ? expect(transition).resolves.toMatchObject({ id: task.id, state: to })
        : expect(transition).rejects.toMatchObject({ kind: 'conflict' }));
    }
    expect(fetchFn).toHaveBeenCalledWith(
      `/api/v1/tasks/${task.id}/state`,
      expect.objectContaining({
        method: 'PUT',
        body: JSON.stringify({ state: to }),
      }),
    );
    await expect(fixture.getTask(task.id)).resolves.toMatchObject({
      state: allowed ? to : from,
    });
  });
});

type Operation = 'create' | 'read' | TaskState;

// Always exercise concurrent creates, mixed reads and at least one rejection.
const batches = fc
  .tuple(fc.constantFrom(...states), fc.constantFrom(...states))
  .chain(([first, second]) =>
    fc.shuffledSubarray<Operation>(
      [
        'create',
        'read',
        first,
        'create',
        'draft',
        second,
        'read',
        'in_progress',
      ],
      { minLength: 8 },
    ),
  );

/** Submit every call before releasing any simulated fixture latency. */
function submit(
  gateway: TaskSliceGateway,
  id: string,
  operation: Operation,
  index: number,
) {
  if (operation === 'create') {
    return gateway.createTask({ ...request, issue_number: index + 1 });
  }
  if (operation === 'read') return gateway.getTask(id);
  return gateway.transitionTask(id, operation);
}

/** Validate each creation before using its generated ID for read-back. */
function createdTask(result: PromiseSettledResult<Task>, index: number): Task {
  if (result.status === 'rejected') throw result.reason;
  expect(result.value).toMatchObject({
    state: 'draft',
    origin: { issue_ref: { issue_number: index + 1 } },
  });
  return result.value;
}

/** Check a read or transition and return the expected state after the call. */
function replayTask(
  id: string,
  state: TaskState,
  operation: TaskState | 'read',
  result: PromiseSettledResult<Task>,
): TaskState {
  if (operation !== 'read' && !predecessors[operation].includes(state)) {
    expect(result).toMatchObject({
      status: 'rejected',
      reason: { kind: 'conflict' },
    });
    return state;
  }
  const next = operation === 'read' ? state : operation;
  expect(result).toMatchObject({
    status: 'fulfilled',
    value: { id, state: next },
  });
  return next;
}

/** Replay settled operations against the serial model in submission order. */
function replayBatch(
  initial: Task,
  operations: Operation[],
  outcomes: PromiseSettledResult<Task>[],
) {
  let state = initial.state;
  const created: Task[] = [];
  for (const [index, result] of outcomes.entries()) {
    const operation = operations[index];
    if (operation === 'create') {
      created.push(createdTask(result, index));
    } else {
      state = replayTask(initial.id, state, operation, result);
    }
  }
  return { state, created };
}

/** Verify queue order and persistent state after all operations settle. */
async function checkBatch(initial: Task, operations: Operation[]) {
  const gateway = createFixtureTaskGateway([{ ...initial }]);
  const settled: number[] = [];
  const results = Promise.allSettled(
    operations.map((operation, index) =>
      submit(gateway, initial.id, operation, index).finally(() =>
        settled.push(index),
      ),
    ),
  );
  await vi.advanceTimersByTimeAsync(0);
  for (const index of operations.keys()) {
    await vi.runOnlyPendingTimersAsync();
    expect(settled).toHaveLength(index + 1);
    expect(settled[index]).toBe(index);
  }

  const { state, created } = replayBatch(initial, operations, await results);
  const records = [initial, ...created];
  expect(new Set(records.map((task) => task.id)).size).toBe(records.length);
  const stored = Promise.all(records.map((task) => gateway.getTask(task.id)));
  await vi.runAllTimersAsync();
  await expect(stored).resolves.toMatchObject([
    { id: initial.id, state },
    ...created,
  ]);
}

it('serializes generated operation orders and recovers after conflicts', async () => {
  const initial = await createFixtureTaskGateway().createTask(request);
  vi.useFakeTimers();
  try {
    await fc.assert(
      fc.asyncProperty(batches, (operations) =>
        checkBatch(initial, operations),
      ),
      {
        numRuns: 24,
      },
    );
  } finally {
    vi.useRealTimers();
  }
});
