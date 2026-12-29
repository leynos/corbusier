/** Exercise the PWA adapter against the task fixtures used by Rust HTTP tests. */
import * as fc from 'fast-check';

import conflict from '../../../tests/fixtures/http_api/tasks/conflict_error.json';
import created from '../../../tests/fixtures/http_api/tasks/create_success.json';
import fetched from '../../../tests/fixtures/http_api/tasks/get_success.json';
import invalidKey from '../../../tests/fixtures/http_api/tasks/invalid_idempotency_key.json';
import missing from '../../../tests/fixtures/http_api/tasks/not_found_error.json';
import transitioned from '../../../tests/fixtures/http_api/tasks/transition_success.json';
import unauthorized from '../../../tests/fixtures/http_api/tasks/unauthorized_error.json';
import validation from '../../../tests/fixtures/http_api/tasks/validation_error.json';
import { createHttpTaskGateway } from '../task_slice/adapters/http/http-task-gateway';
import type { TaskSliceGateway } from '../task_slice/ports/task-slice-gateway';

/** Restore only fields normalized by the Rust fixture comparison. */
function successBody(fixture: typeof fetched, id: string, timestamp: string) {
  return JSON.stringify(fixture)
    .replaceAll('<task-id>', id)
    .replaceAll('<request-id>', 'request-350')
    .replaceAll('<timestamp>', timestamp);
}

const timestamps = fc
  .date({
    min: new Date('2000-01-01T00:00:00Z'),
    max: new Date('2099-12-31T23:59:59Z'),
    noInvalidDate: true,
  })
  .map((date) => date.toISOString());

const successCases = [
  {
    name: 'create',
    fixture: created,
    status: 201,
    send: (gateway: TaskSliceGateway) =>
      gateway.createTask({
        provider: 'github',
        repository: 'owner/repo',
        issue_number: 42,
        title: 'Implement HTTP API',
      }),
  },
  {
    name: 'detail',
    fixture: fetched,
    status: 200,
    send: (gateway: TaskSliceGateway, id: string) => gateway.getTask(id),
  },
  {
    name: 'transition',
    fixture: transitioned,
    status: 200,
    send: (gateway: TaskSliceGateway, id: string) =>
      gateway.transitionTask(id, 'in_progress'),
  },
];

it.each(
  successCases,
)('accepts Rust $name responses with nullable issue fields', async ({
  fixture,
  status,
  send,
}) => {
  await fc.assert(
    fc.asyncProperty(fc.uuid(), timestamps, async (id, timestamp) => {
      const gateway = createHttpTaskGateway(
        '/api/v1',
        async () =>
          new Response(successBody(fixture, id, timestamp), { status }),
      );
      const task = await send(gateway, id);
      expect(task).toMatchObject({
        id,
        state: fixture.data.task.state,
        created_at: timestamp,
        updated_at: timestamp,
      });
      expect(task.origin.metadata.description).toBeUndefined();
      expect(task.origin.metadata.milestone).toBeUndefined();
    }),
  );
});

it.each([
  { fixture: validation, status: 400, kind: 'validation' },
  { fixture: invalidKey, status: 400, kind: 'validation' },
  { fixture: unauthorized, status: 401, kind: 'unauthorized' },
  { fixture: missing, status: 404, kind: 'not_found' },
  { fixture: conflict, status: 409, kind: 'conflict' },
])('retains the Rust $fixture.details.reason trace and maps status $status', async ({
  fixture,
  status,
  kind,
}) => {
  const body = JSON.stringify(fixture).replace('<trace-id>', 'trace-350');
  const gateway = createHttpTaskGateway(
    '/api/v1',
    async () => new Response(body, { status }),
  );
  await expect(gateway.getTask('task-350')).rejects.toMatchObject({
    kind,
    message: fixture.message,
    traceId: 'trace-350',
  });
});

it('distinguishes invalid transitions from unknown reasons on the same status', async () => {
  await fc.assert(
    fc.asyncProperty(fc.uuid(), fc.string(), async (traceId, suffix) => {
      for (const [reason, kind] of [
        ['invalid_task_transition', 'conflict'],
        [`future-${suffix}`, 'validation'],
      ]) {
        const gateway = createHttpTaskGateway('/api/v1', async () =>
          Response.json(
            { message: 'Rejected', traceId, details: { reason } },
            { status: 400 },
          ),
        );
        await expect(
          gateway.transitionTask('task-350', 'done'),
        ).rejects.toMatchObject({
          kind,
          traceId,
          message: 'Rejected',
        });
      }
    }),
  );
});

it('rejects missing, null and unsupported versions before returning a task', async () => {
  const unsupported = fc.integer({ min: 2 }).map((version) => `v${version}`);
  const versions = fc.option(fc.option(unsupported), { nil: undefined });
  await fc.assert(
    fc.asyncProperty(versions, timestamps, async (version, timestamp) => {
      const fixture = {
        ...fetched,
        metadata: { ...fetched.metadata, version },
      };
      const body = JSON.stringify(fixture).replaceAll('<timestamp>', timestamp);
      const gateway = createHttpTaskGateway(
        '/api/v1',
        async () => new Response(body),
      );
      await expect(gateway.getTask('task-350')).rejects.toMatchObject({
        kind: 'unavailable',
        message: 'The task API returned an invalid success response.',
      });
    }),
  );
});

it('preserves supplied issue text and rejects non-string metadata', async () => {
  const { task } = fetched.data;
  await fc.assert(
    fc.asyncProperty(fc.string(), fc.integer(), async (text, invalid) => {
      const read = (description: string | number) => {
        const metadata = {
          ...task.origin.metadata,
          description,
          milestone: text,
        };
        const origin = { ...task.origin, metadata };
        const timestamp = '2026-04-13T00:00:00Z';
        const body = JSON.stringify({
          ...fetched,
          metadata: { ...fetched.metadata, timestamp },
          data: {
            task: {
              ...task,
              origin,
              created_at: timestamp,
              updated_at: timestamp,
            },
          },
        });
        return createHttpTaskGateway(
          '/api/v1',
          async () => new Response(body),
        ).getTask(task.id);
      };
      await expect(read(text)).resolves.toMatchObject({
        origin: { metadata: { description: text, milestone: text } },
      });
      await expect(read(invalid)).rejects.toMatchObject({
        kind: 'unavailable',
        message: 'The task API returned an invalid task shape.',
      });
    }),
  );
});
