import { EventEmitter } from 'node:events';
import { Client } from 'pg';

export const REALTIME_NOTIFY_CHANNEL = 'erp_events';

export interface RealtimeErpEvent {
  id: string;
  channel: 'erp:finance' | 'erp:inventory' | 'erp:attendance' | 'erp:printer';
  event_type: string;
  payload: Record<string, unknown>;
  created_at: string;
}

const hubEmitter = new EventEmitter();
hubEmitter.setMaxListeners(200);

let listenerClient: Client | null = null;
let connectingPromise: Promise<void> | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
let reconnectAttempt = 0;
let shutDownRequested = false;

function scheduleReconnect(): void {
  if (shutDownRequested || hubEmitter.listenerCount(REALTIME_NOTIFY_CHANNEL) === 0) {
    return;
  }
  if (reconnectTimer) return;
  const delayMs = Math.min(30_000, 1000 * 2 ** Math.min(reconnectAttempt, 5));
  reconnectAttempt += 1;
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null;
    void ensureListening();
  }, delayMs);
}

export async function ensureListening(): Promise<void> {
  if (shutDownRequested) return;
  if (listenerClient) return;
  if (connectingPromise) return connectingPromise;

  const conn = (process.env.DATABASE_URL || '').trim();
  if (!conn) return;

  connectingPromise = (async () => {
    const normalized = conn.includes('sslmode=require')
      ? conn.replace('sslmode=require', 'sslmode=verify-full')
      : conn;
    const client = new Client({ connectionString: normalized });
    client.on('notification', (msg) => {
      if (msg.channel !== REALTIME_NOTIFY_CHANNEL || !msg.payload) return;
      try {
        const parsed = JSON.parse(msg.payload) as RealtimeErpEvent;
        hubEmitter.emit(REALTIME_NOTIFY_CHANNEL, parsed);
      } catch (err) {
        console.warn('[realtime hub] invalid pg_notify JSON:', err instanceof Error ? err.message : err);
      }
    });
    client.on('error', (err) => {
      console.warn('[realtime hub] listener error:', err.message);
      if (listenerClient === client) {
        listenerClient = null;
      }
      void client.end().catch(() => {});
      scheduleReconnect();
    });
    client.on('end', () => {
      if (listenerClient === client) {
        listenerClient = null;
      }
      scheduleReconnect();
    });

    try {
      await client.connect();
      await client.query(`LISTEN ${REALTIME_NOTIFY_CHANNEL}`);
      listenerClient = client;
      reconnectAttempt = 0;
    } catch (err) {
      console.warn('[realtime hub] failed to start LISTEN:', err instanceof Error ? err.message : err);
      await client.end().catch(() => {});
      listenerClient = null;
      scheduleReconnect();
    }
  })().finally(() => {
    connectingPromise = null;
  });

  return connectingPromise;
}

export function subscribeErpEvents(
  channel: RealtimeErpEvent['channel'],
  onEvent: (event: RealtimeErpEvent) => void,
): () => void {
  const handler = (event: RealtimeErpEvent) => {
    if (event.channel === channel) {
      onEvent(event);
    }
  };
  hubEmitter.on(REALTIME_NOTIFY_CHANNEL, handler);
  void ensureListening();
  return () => {
    hubEmitter.off(REALTIME_NOTIFY_CHANNEL, handler);
  };
}

export async function closeRealtimeHub(): Promise<void> {
  shutDownRequested = true;
  if (reconnectTimer) {
    clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
  const client = listenerClient;
  listenerClient = null;
  if (client) {
    await client.end().catch(() => {});
  }
  hubEmitter.removeAllListeners();
}
