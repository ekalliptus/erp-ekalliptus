import { useQueryClient, type QueryKey } from '@tanstack/react-query';
import { useEffect, useRef } from 'react';
import { API_BASE_URL, type RealtimeFeed } from './api.ts';
import { getAccessToken } from './auth.ts';

export interface LiveFeedStatus {
  status: 'idle' | 'connecting' | 'live' | 'stale' | 'error';
  errorMessage: string | null;
}

function normalizeSseChannel(feed: RealtimeFeed): 'erp:finance' | 'erp:inventory' | 'erp:attendance' | 'erp:printer' {
  if (feed === 'finance_accounts' || feed === 'finance_transactions' || feed === 'erp:finance') {
    return 'erp:finance';
  }
  if (feed === 'inventory_stocks' || feed === 'erp:inventory') {
    return 'erp:inventory';
  }
  if (feed === 'erp:printer') {
    return 'erp:printer';
  }
  return 'erp:attendance';
}

export function ErpRealtimeSubscriber({
  feed,
  enabled = true,
  queryKeysToInvalidate,
  onStatusChange,
}: {
  feed: RealtimeFeed;
  enabled?: boolean;
  queryKeysToInvalidate: QueryKey[];
  onStatusChange?: (next: LiveFeedStatus) => void;
}) {
  const queryClient = useQueryClient();
  const keysRef = useRef(queryKeysToInvalidate);
  keysRef.current = queryKeysToInvalidate;
  const statusCallbackRef = useRef(onStatusChange);
  statusCallbackRef.current = onStatusChange;

  useEffect(() => {
    const reportStatus = (next: LiveFeedStatus) => {
      statusCallbackRef.current?.(next);
    };

    if (!enabled) {
      reportStatus({ status: 'idle', errorMessage: null });
      return;
    }

    if (!API_BASE_URL || typeof EventSource === 'undefined') {
      reportStatus({ status: 'error', errorMessage: 'SSE realtime tidak tersedia di browser.' });
      return;
    }

    const sseChannel = normalizeSseChannel(feed);
    let disposed = false;
    let source: EventSource | null = null;
    let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
    let attempt = 0;
    let lastEventId: string | null = null;

    const closeSource = () => {
      if (source) {
        source.close();
        source = null;
      }
    };

    const scheduleReconnect = (errMsg: string) => {
      if (disposed) return;
      reportStatus({ status: 'error', errorMessage: errMsg });
      const delayMs = Math.min(30_000, 2_000 * 2 ** Math.min(attempt, 4));
      attempt += 1;
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null;
        void connect(true);
      }, delayMs);
    };

    const connect = async (forceRefreshToken: boolean) => {
      if (disposed) return;
      closeSource();
      reportStatus({ status: 'connecting', errorMessage: null });

      const token = await getAccessToken(forceRefreshToken).catch(() => null);
      if (disposed) return;
      if (!token) {
        scheduleReconnect('Sesi login tidak tersedia untuk stream realtime.');
        return;
      }

      const params = new URLSearchParams({
        channel: sseChannel,
        token,
      });
      if (lastEventId) {
        params.set('after_id', lastEventId);
      }

      const es = new EventSource(`${API_BASE_URL}/api/realtime/events?${params.toString()}`);
      source = es;

      es.addEventListener('connected', () => {
        if (disposed) return;
        attempt = 0;
        reportStatus({ status: 'live', errorMessage: null });
      });

      es.onmessage = (event) => {
        if (disposed) return;
        if (event.lastEventId) {
          lastEventId = event.lastEventId;
        }
        for (const key of keysRef.current) {
          void queryClient.invalidateQueries({ queryKey: key });
        }
      };

      es.onerror = () => {
        if (disposed) return;
        closeSource();
        scheduleReconnect('Koneksi SSE terputus, menyambung ulang...');
      };
    };

    void connect(false);

    return () => {
      disposed = true;
      if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      closeSource();
    };
  }, [feed, enabled, queryClient]);

  return null;
}
