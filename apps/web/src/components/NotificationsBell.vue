<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { Bell, CheckCheck } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { erpApi } from '../lib/api.ts';
import {
  enableWebNotifications,
  notificationSupported,
  onForegroundMessage,
} from '../lib/notifications.ts';
import { CardListSkeleton } from './Skeleton.ts';
import SlideOver from './SlideOver.vue';
import { EmptyState, ErrorState } from './StateViews.ts';

const MODULE_LABEL: Record<string, string> = {
  finance: 'Kas',
  inventory: 'Stok',
  attendance: 'Absensi',
  payroll: 'Gaji',
  printer: 'Printer',
  app_update: 'Pembaruan',
};

function formatTime(value: string): string {
  return new Date(value).toLocaleString('id-ID', {
    dateStyle: 'medium',
    timeStyle: 'short',
  });
}

const open = ref(false);
const qc = useQueryClient();
let unsubscribeForeground: (() => void) | null = null;

onMounted(() => {
  unsubscribeForeground = onForegroundMessage((payload) => {
    void qc.invalidateQueries({ queryKey: ['notifications'] });
    if (payload.data?.module === 'app_update') {
      void qc.invalidateQueries({ queryKey: ['app', 'version'] });
    } else if (payload.data?.module === 'printer') {
      void qc.invalidateQueries({ queryKey: ['printer'] });
    }
  });
});

onUnmounted(() => {
  unsubscribeForeground?.();
  unsubscribeForeground = null;
});

const unread = useQuery({
  queryKey: ['notifications', 'unread'],
  queryFn: () => erpApi.notifications.unreadCount(),
  staleTime: 60_000,
  refetchInterval: 300_000,
  refetchIntervalInBackground: false,
});

const list = useQuery({
  queryKey: ['notifications', 'list'],
  queryFn: () => erpApi.notifications.list(30),
  enabled: open,
  refetchInterval: computed(() => (open.value ? 120_000 : false)),
  refetchIntervalInBackground: false,
});

const invalidateAll = () => qc.invalidateQueries({ queryKey: ['notifications'] });

const markAll = useMutation({
  mutationFn: () => erpApi.notifications.markAllRead(),
  onSuccess: invalidateAll,
});

const markOne = useMutation({
  mutationFn: (id: string) => erpApi.notifications.markRead(id),
  onSuccess: invalidateAll,
});

const enable = useMutation({
  mutationFn: () => enableWebNotifications(),
  onSuccess: invalidateAll,
});

const unreadCount = computed(() => unread.data.value?.unread ?? 0);
const canEnablePush = computed(
  () =>
    notificationSupported() &&
    typeof Notification !== 'undefined' &&
    Notification.permission === 'default',
);
const notifications = computed(() => list.data.value?.notifications ?? []);
</script>

<template>
  <button
    type="button"
    :aria-label="`Notifikasi${unreadCount > 0 ? ` (${unreadCount} belum dibaca)` : ''}`"
    class="relative inline-flex h-11 w-11 items-center justify-center rounded-md border border-border-strong bg-surface text-text-primary hover:bg-surface-subtle sm:h-9 sm:w-9"
    @click="open = true"
  >
    <Bell class="h-4 w-4" aria-hidden="true" />
    <span
      v-if="unreadCount > 0"
      class="absolute -right-1 -top-1 min-w-[18px] rounded-full bg-[#276044] px-1 text-center text-[10px] font-bold text-white tabular-nums"
    >
      {{ unreadCount > 99 ? '99+' : unreadCount }}
    </span>
  </button>

  <SlideOver
    :open="open"
    title="Notifikasi"
    subtitle="Aktivitas kas, stok, absensi, gaji, dan pembaruan aplikasi."
    @close="open = false"
  >
    <div class="flex h-full flex-col gap-3">
      <button
        v-if="canEnablePush"
        type="button"
        :disabled="enable.isPending.value"
        class="min-h-11 w-full rounded-md border border-accent bg-surface-subtle px-3 py-2 text-xs font-semibold text-text-primary hover:bg-surface disabled:opacity-50 sm:min-h-0"
        @click="enable.mutate()"
      >
        {{ enable.isPending.value ? 'Meminta izin...' : 'Aktifkan notifikasi perangkat' }}
      </button>

      <div class="flex items-center justify-between gap-2">
        <span class="text-xs font-medium text-text-secondary">
          {{ unreadCount > 0 ? `${unreadCount} belum dibaca` : 'Semua sudah dibaca' }}
        </span>
        <button
          v-if="unreadCount > 0"
          type="button"
          :disabled="markAll.isPending.value"
          class="inline-flex min-h-11 items-center gap-1 text-xs font-semibold text-accent hover:underline disabled:opacity-50 sm:min-h-0"
          @click="markAll.mutate()"
        >
          <CheckCheck class="h-3.5 w-3.5" aria-hidden="true" />
          Tandai semua dibaca
        </button>
      </div>

      <CardListSkeleton v-if="list.isLoading.value" :count="4" />

      <ErrorState
        v-else-if="list.isError.value"
        message="Gagal memuat notifikasi."
        @retry="() => void list.refetch()"
      />

      <EmptyState
        v-else-if="notifications.length === 0"
        title="Belum ada notifikasi"
        description="Aktivitas modul yang relevan akan muncul di sini."
      />

      <ul v-else class="flex flex-col gap-2 overflow-y-auto">
        <li v-for="item in notifications" :key="item.id">
          <button
            type="button"
            :class="[
              'w-full rounded-md border px-3 py-2.5 text-left transition-colors',
              item.read_at === null
                ? 'border-accent bg-surface-subtle hover:bg-surface'
                : 'border-border bg-surface hover:bg-surface-subtle',
            ]"
            @click="markOne.mutate(item.id)"
          >
            <div class="flex items-center justify-between gap-2">
              <span class="flex min-w-0 items-center gap-2 text-sm font-semibold text-text-primary">
                <span
                  v-if="item.read_at === null"
                  class="h-2 w-2 shrink-0 rounded-full bg-[#276044]"
                  aria-hidden="true"
                />
                <span class="truncate">{{ item.title }}</span>
              </span>
              <span class="shrink-0 rounded border border-border px-1.5 py-0.5 text-[10px] font-medium text-text-secondary">
                {{ MODULE_LABEL[item.module] ?? item.module }}
              </span>
            </div>
            <p class="mt-1 line-clamp-2 text-xs text-text-secondary">{{ item.body }}</p>
            <p class="mt-1 text-[10px] text-text-secondary">{{ formatTime(item.created_at) }}</p>
          </button>
        </li>
      </ul>
    </div>
  </SlideOver>
</template>
