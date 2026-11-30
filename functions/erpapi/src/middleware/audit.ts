import type { PlatformKind } from '@ekalliptus/contracts';
import { audit_logs, erp_events, type FunctionDb } from '@ekalliptus/db';
import { sql } from 'drizzle-orm';
import { jsonSafe } from '../db.js';
import { REALTIME_NOTIFY_CHANNEL } from '../services/realtime.js';

type DbExecutor = Pick<FunctionDb, 'insert'> & Partial<Pick<FunctionDb, 'execute'>>;

export interface AuditInput {
  actorId: string | null;
  platform: PlatformKind;
  module: string;
  action: string;
  entityId?: string | null;
  beforeData?: unknown;
  afterData?: unknown;
}

export async function writeAuditLog(executor: DbExecutor, input: AuditInput): Promise<void> {
  await executor.insert(audit_logs).values({
    actor_id: input.actorId,
    platform: input.platform,
    module: input.module,
    action: input.action,
    entity_id: input.entityId ?? null,
    before_data: input.beforeData !== undefined ? jsonSafe(input.beforeData) : null,
    after_data: input.afterData !== undefined ? jsonSafe(input.afterData) : null,
  });
}

export type ErpChannel = 'erp:finance' | 'erp:inventory' | 'erp:attendance' | 'erp:printer';

export async function emitErpEvent(
  executor: DbExecutor,
  channel: ErpChannel,
  eventType: string,
  payload: Record<string, unknown>,
): Promise<void> {
  const safePayload = jsonSafe(payload) as Record<string, unknown>;
  const [inserted] = await executor
    .insert(erp_events)
    .values({
      channel,
      event_type: eventType,
      payload: safePayload,
    })
    .returning({
      id: erp_events.id,
      created_at: erp_events.created_at,
    });

  if (inserted && typeof executor.execute === 'function') {
    const fullNotify = JSON.stringify({
      id: inserted.id.toString(),
      channel,
      event_type: eventType,
      payload: safePayload,
      created_at: inserted.created_at.toISOString(),
    });
    const notifyPayload =
      Buffer.byteLength(fullNotify, 'utf8') <= 7200
        ? fullNotify
        : JSON.stringify({
            id: inserted.id.toString(),
            channel,
            event_type: eventType,
            payload: typeof safePayload.employee_id === 'string' ? { employee_id: safePayload.employee_id } : {},
            created_at: inserted.created_at.toISOString(),
          });
    try {
      await executor.execute(sql`SELECT pg_notify(${REALTIME_NOTIFY_CHANNEL}, ${notifyPayload})`);
    } catch (err) {
      console.warn('[realtime notify]', err instanceof Error ? err.message : err);
    }
  }
}
