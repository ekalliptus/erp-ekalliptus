import { hasPermission, sealRealtimeSchema } from '@ekalliptus/contracts';
import { erp_events } from '@ekalliptus/db';
import { and, eq, gt, sql } from 'drizzle-orm';
import { Hono } from 'hono';
import { getDb, jsonSafe } from '../db.js';
import { canViewAllEmployeesData } from '../services/security-policy.js';
import { subscribeErpEvents, type RealtimeErpEvent } from '../services/realtime.js';
import type { AppEnv } from '../types.js';
import type { ErpModulePlugin } from './plugin.js';

const router = new Hono<AppEnv>();

const ALLOWED_ORIGINS = (
  process.env.WEB_ALLOWED_ORIGINS ??
  'https://my.ekalliptus.com,https://myekalliptus.pages.dev,https://ekalliptus.com,http://localhost:5173'
)
  .split(',')
  .map((value) => value.trim())
  .filter(Boolean);

function resolveSseAllowOrigin(reqOrigin: string | undefined): string {
  if (reqOrigin && ALLOWED_ORIGINS.includes(reqOrigin)) {
    return reqOrigin;
  }
  return ALLOWED_ORIGINS[0] || '*';
}

router.post('/seal', async (c) => {
  const body = await c.req.json().catch(() => null);
  const parsed = sealRealtimeSchema.safeParse(body);
  if (!parsed.success) return c.json({ error: parsed.error.flatten() }, 400);

  const auth = c.get('auth');
  const feed = parsed.data.feed;

  if (feed === 'erp:finance' || feed === 'finance_accounts' || feed === 'finance_transactions') {
    if (!hasPermission(auth.permissions, 'finance', 'view')) {
      return c.json({ error: 'Forbidden: finance:view required.' }, 403);
    }
    return c.json({ mode: 'sse', channel: 'erp:finance', stream_path: '/api/realtime/events' });
  }

  if (feed === 'erp:inventory' || feed === 'inventory_stocks') {
    if (!hasPermission(auth.permissions, 'inventory', 'view')) {
      return c.json({ error: 'Forbidden: inventory:view required.' }, 403);
    }
    return c.json({ mode: 'sse', channel: 'erp:inventory', stream_path: '/api/realtime/events' });
  }

  if (feed === 'erp:printer') {
    if (!hasPermission(auth.permissions, 'printer', 'view')) {
      return c.json({ error: 'Forbidden: printer:view required.' }, 403);
    }
    return c.json({ mode: 'sse', channel: 'erp:printer', stream_path: '/api/realtime/events' });
  }

  if (!hasPermission(auth.permissions, 'attendance', 'view')) {
    return c.json({ error: 'Forbidden: attendance:view required.' }, 403);
  }
  return c.json({ mode: 'sse', channel: 'erp:attendance', stream_path: '/api/realtime/events' });
});

router.get('/events', async (c) => {
  const auth = c.get('auth');
  const channel = c.req.query('channel') || 'erp:finance';
  if (
    channel !== 'erp:finance' &&
    channel !== 'erp:inventory' &&
    channel !== 'erp:attendance' &&
    channel !== 'erp:printer'
  ) {
    return c.json({ error: 'Invalid channel.' }, 400);
  }

  const requiredModule =
    channel === 'erp:finance'
      ? 'finance'
      : channel === 'erp:inventory'
        ? 'inventory'
        : channel === 'erp:printer'
          ? 'printer'
          : 'attendance';
  if (!hasPermission(auth.permissions, requiredModule, 'view')) {
    return c.json({ error: `Forbidden: ${requiredModule}:view required.` }, 403);
  }

  const scopedEmployeeId =
    channel === 'erp:attendance' && !canViewAllEmployeesData(auth.roleCode)
      ? auth.employee.id
      : undefined;

  const db = getDb();
  const rawAfterId = c.req.query('after_id')?.trim();
  let lastId = 0n;
  let replayMissed = false;
  if (rawAfterId && /^\d+$/.test(rawAfterId)) {
    lastId = BigInt(rawAfterId);
    replayMissed = true;
  } else {
    const [maxRow] = await db
      .select({ maxId: sql<string>`coalesce(max(${erp_events.id}), 0)::text` })
      .from(erp_events)
      .where(eq(erp_events.channel, channel));
    lastId = BigInt(maxRow?.maxId || '0');
  }

  const encoder = new TextEncoder();
  let heartbeat: ReturnType<typeof setInterval> | undefined;
  let unsubscribe: (() => void) | undefined;
  let closed = false;

  const cleanupStream = () => {
    if (closed) return;
    closed = true;
    if (heartbeat) {
      clearInterval(heartbeat);
      heartbeat = undefined;
    }
    if (unsubscribe) {
      unsubscribe();
      unsubscribe = undefined;
    }
  };

  c.req.raw.signal.addEventListener('abort', cleanupStream, { once: true });

  const stream = new ReadableStream<Uint8Array>({
    async start(controller) {
      const send = (chunk: string) => {
        if (closed) return;
        try {
          controller.enqueue(encoder.encode(chunk));
        } catch {
          cleanupStream();
        }
      };

      const matchesScope = (ev: Pick<RealtimeErpEvent, 'payload'>) => {
        if (!scopedEmployeeId) return true;
        return ev.payload?.employee_id === scopedEmployeeId;
      };

      send(`event: connected\ndata: ${JSON.stringify({ channel, after_id: lastId.toString() })}\n\n`);

      if (replayMissed) {
        try {
          const conditions = [eq(erp_events.channel, channel), gt(erp_events.id, lastId)];
          if (scopedEmployeeId) {
            conditions.push(sql`${erp_events.payload}->>'employee_id' = ${scopedEmployeeId}`);
          }
          const rows = await db
            .select()
            .from(erp_events)
            .where(and(...conditions))
            .orderBy(erp_events.id)
            .limit(50);

          for (const row of rows) {
            lastId = row.id;
            // Default SSE message event (no custom `event:` line) so browser `EventSource.onmessage` receives every update.
            send(`id: ${row.id.toString()}\ndata: ${JSON.stringify(jsonSafe(row))}\n\n`);
          }
        } catch (err) {
          console.error('[sse replay]', err);
        }
      }

      unsubscribe = subscribeErpEvents(channel, (ev) => {
        if (closed || !matchesScope(ev)) return;
        try {
          const evId = BigInt(ev.id);
          if (evId <= lastId) return;
          lastId = evId;
        } catch {
          // Forward even if id is non-numeric
        }
        send(`id: ${ev.id}\ndata: ${JSON.stringify(ev)}\n\n`);
      });

      heartbeat = setInterval(() => send(': ping\n\n'), 25000);
    },
    cancel() {
      cleanupStream();
    },
  });

  const allowOrigin = resolveSseAllowOrigin(c.req.header('origin'));
  return new Response(stream, {
    headers: {
      'Content-Type': 'text/event-stream',
      'Cache-Control': 'no-cache, no-transform',
      'X-Accel-Buffering': 'no',
      'Access-Control-Allow-Origin': allowOrigin,
      Vary: 'Origin',
    },
  });
});

export const realtimePlugin: ErpModulePlugin = {
  id: 'realtime',
  basePath: '/realtime',
  router,
};
