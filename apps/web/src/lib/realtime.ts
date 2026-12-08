import { useQueryClient, type QueryKey } from '@tanstack/vue-query';
import { onScopeDispose, toValue, watch, type MaybeRefOrGetter } from 'vue';
import { API_BASE_URL, erpApi, type RealtimeFeed } from './api.ts';
import { getAccessToken } from './auth.ts';

export interface LiveFeedStatus {
  status: 'idle' | 'connecting' | 'live' | 'stale' | 'error';
  errorMessage: string | null;
}

export function normalizeSseChannel(
  feed: RealtimeFeed,
): 'erp:finance' | 'erp:inventory' | 'erp:attendance' | 'erp:printer' | 'erp:blog' | 'erp:portfolio' {
  if (feed === 'finance_accounts' || feed === 'finance_transactions' || feed === 'erp:finance') {
    return 'erp:finance';
  }
  if (feed === 'inventory_stocks' || feed === 'erp:inventory') {
    return 'erp:inventory';
  }
  if (feed === 'erp:printer') {
    return 'erp:printer';
  }
  if (feed === 'erp:blog') {
    return 'erp:blog';
  }
  if (feed === 'erp:portfolio') {
    return 'erp:portfolio';
  }
  return 'erp:attendance';
}

export function useErpRealtime(options: {
  feed: MaybeRefOrGetter<RealtimeFeed>;
  enabled?: MaybeRefOrGetter<boolean>;
  queryKeysToInvalidate: MaybeRefOrGetter<readonly QueryKey[]>;
  onStatusChange?: (next: LiveFeedStatus) => void;
}): void {
  const queryClient = useQueryClient();

  let source: EventSource | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let disposed = false;
  let attempt = 0;
  let lastEventId: string | null = null;
  let connectionEpoch = 0;

  const closeSource = () => {
    if (source) {
      source.close();
      source = null;
    }
  };

  const clearReconnect = () => {
    if (reconnectTimer) {
      clearTimeout(reconnectTimer);
      reconnectTimer = null;
    }
  };

  const teardown = () => {
    connectionEpoch += 1;
    clearReconnect();
    closeSource();
  };

  const reportStatus = (next: LiveFeedStatus) => {
    options.onStatusChange?.(next);
  };

  const startConnection = async (
    feed: RealtimeFeed,
    sseChannel: ReturnType<typeof normalizeSseChannel>,
    forceRefreshToken: boolean,
    epoch: number,
  ) => {
    if (disposed || epoch !== connectionEpoch) return;
    closeSource();
    reportStatus({ status: 'connecting', errorMessage: null });

    const token = await getAccessToken(forceRefreshToken).catch(() => null);
    if (disposed || epoch !== connectionEpoch) return;
    if (!token) {
      scheduleReconnect(feed, sseChannel, 'Sesi login tidak tersedia untuk stream realtime.', epoch);
      return;
    }

    const sealed = await erpApi.realtime.seal(feed).catch(() => null);
    if (disposed || epoch !== connectionEpoch) return;
    if (!sealed?.ticket) {
      scheduleReconnect(feed, sseChannel, 'Gagal membuat tiket stream realtime.', epoch);
      return;
    }

    const params = new URLSearchParams({
      channel: sealed.channel || sseChannel,
      ticket: sealed.ticket,
    });
    if (lastEventId) {
      params.set('after_id', lastEventId);
    }

    const streamPath = sealed.stream_path || '/api/realtime/events';
    const es = new EventSource(`${API_BASE_URL}${streamPath}?${params.toString()}`);
    source = es;

    es.addEventListener('connected', () => {
      if (disposed || epoch !== connectionEpoch) return;
      attempt = 0;
      reportStatus({ status: 'live', errorMessage: null });
    });

    es.onmessage = (event) => {
      if (disposed || epoch !== connectionEpoch) return;
      if (event.lastEventId) {
        lastEventId = event.lastEventId;
      }
      const keys = toValue(options.queryKeysToInvalidate);
      for (const key of keys) {
        void queryClient.invalidateQueries({ queryKey: [...key] });
      }
    };

    es.onerror = () => {
      if (disposed || epoch !== connectionEpoch) return;
      closeSource();
      scheduleReconnect(feed, sseChannel, 'Koneksi SSE terputus, menyambung ulang...', epoch);
    };
  };

  const scheduleReconnect = (
    feed: RealtimeFeed,
    sseChannel: ReturnType<typeof normalizeSseChannel>,
    errMsg: string,
    epoch: number,
  ) => {
    if (disposed || epoch !== connectionEpoch) return;
    reportStatus({ status: 'error', errorMessage: errMsg });
    const delayMs = Math.min(30_000, 2_000 * 2 ** Math.min(attempt, 4));
    attempt += 1;
    clearReconnect();
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      void startConnection(feed, sseChannel, true, epoch);
    }, delayMs);
  };

  watch(
    [() => toValue(options.feed), () => toValue(options.enabled ?? true)],
    ([feed, enabled]) => {
      teardown();
      attempt = 0;
      lastEventId = null;

      if (!enabled) {
        reportStatus({ status: 'idle', errorMessage: null });
        return;
      }

      if (!API_BASE_URL || typeof EventSource === 'undefined') {
        reportStatus({ status: 'error', errorMessage: 'SSE realtime tidak tersedia di browser.' });
        return;
      }

      const epoch = connectionEpoch;
      void startConnection(feed, normalizeSseChannel(feed), false, epoch);
    },
    { immediate: true },
  );

  onScopeDispose(() => {
    disposed = true;
    teardown();
  });
}
