<script setup lang="ts">
import { keepPreviousData, useQuery } from '@tanstack/vue-query';
import { MessageCircle, RefreshCw } from 'lucide-vue-next';
import { computed, ref } from 'vue';
import { CardListSkeleton } from '../components/Skeleton.ts';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { erpApi, type MeResponse } from '../lib/api.ts';
import { useCurrentMe } from '../lib/me.ts';
import {
  WEBSITE_ORDERS_PAGE_SIZE,
  formatOrderTimeWib,
  serviceTypeLabel,
  whatsappFollowUpUrl,
} from '../lib/websiteOrders.ts';

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const isOwner = computed(() => me.value.role === 'owner');
const offset = ref(0);
const headingRef = ref<HTMLElement | null>(null);

const ordersQuery = useQuery({
  queryKey: computed(() => ['website-orders', offset.value] as const),
  queryFn: ({ queryKey }) => erpApi.websiteOrders.list(queryKey[1]),
  enabled: isOwner,
  placeholderData: keepPreviousData,
});

const rows = computed(() =>
  (ordersQuery.data.value?.orders ?? []).map((order) => ({
    ...order,
    waUrl: whatsappFollowUpUrl(order),
  })),
);
const page = computed(() => Math.floor(offset.value / WEBSITE_ORDERS_PAGE_SIZE) + 1);
const hasMore = computed(() => ordersQuery.data.value?.has_more ?? false);
const changingPage = computed(() => ordersQuery.isPlaceholderData.value);

function goToOffset(next: number) {
  offset.value = Math.max(0, next);
  headingRef.value?.scrollIntoView({ block: 'start' });
}
</script>

<template>
  <EmptyState
    v-if="!isOwner"
    title="Akses Pesanan Website Ditolak"
    description="Hanya Owner yang dapat melihat pesanan yang masuk dari website."
  />

  <div v-else class="space-y-6">
    <div ref="headingRef" class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="font-display text-lg font-bold text-text-primary">Pesanan Website</h2>
        <p class="text-xs text-text-secondary">
          Pesanan terbaru dari form ekalliptus.com. Hubungi pelanggan lewat WhatsApp untuk
          menindaklanjuti.
        </p>
      </div>
      <button
        type="button"
        :disabled="ordersQuery.isFetching.value"
        class="inline-flex min-h-11 items-center gap-2 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-60 sm:min-h-9"
        @click="() => void ordersQuery.refetch()"
      >
        <RefreshCw
          class="h-3.5 w-3.5 motion-reduce:animate-none"
          :class="{ 'animate-spin': ordersQuery.isFetching.value }"
          aria-hidden="true"
        />
        <span>{{ ordersQuery.isFetching.value ? 'Memuat...' : 'Muat Ulang' }}</span>
      </button>
    </div>

    <CardListSkeleton
      v-if="ordersQuery.isLoading.value"
      :count="4"
      label="Memuat pesanan website..."
    />

    <ErrorState
      v-else-if="ordersQuery.isError.value"
      :message="(ordersQuery.error.value as Error).message"
      @retry="() => void ordersQuery.refetch()"
    />

    <EmptyState
      v-else-if="rows.length === 0"
      :title="page === 1 ? 'Belum ada pesanan website' : 'Halaman ini kosong'"
      :description="
        page === 1
          ? 'Pesanan dari form ekalliptus.com akan muncul di sini, yang terbaru paling atas.'
          : 'Tidak ada pesanan lagi di halaman ini. Kembali ke halaman sebelumnya.'
      "
    />

    <ul
      v-else
      class="space-y-3 transition-opacity"
      :class="{ 'opacity-60': changingPage }"
      :aria-busy="changingPage"
      aria-label="Daftar pesanan website"
    >
      <li v-for="order in rows" :key="order.id">
        <article class="space-y-3 rounded-lg border border-border bg-surface p-4">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div class="min-w-0">
              <h3 class="break-words text-sm font-semibold text-text-primary">
                {{ order.customer_name }}
              </h3>
              <p class="text-xs tabular-nums text-text-secondary">
                <time :datetime="order.created_at">{{ formatOrderTimeWib(order.created_at) }}</time>
              </p>
            </div>
            <span
              class="inline-flex shrink-0 items-center rounded-full border border-[#5EEAD4] bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-[#115E59] dark:border-[#065F46] dark:text-[#34D399]"
            >
              {{ serviceTypeLabel(order.service_type) }}
            </span>
          </div>

          <p class="whitespace-pre-line break-words text-sm text-text-primary">
            {{ order.description }}
          </p>

          <div
            class="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3"
          >
            <p class="text-xs text-text-secondary">
              WhatsApp
              <span class="font-mono text-text-primary">
                {{ order.waUrl ? `+${order.whatsapp}` : order.whatsapp || '-' }}
              </span>
            </p>
            <a
              v-if="order.waUrl"
              :href="order.waUrl"
              target="_blank"
              rel="noopener noreferrer"
              :aria-label="`Follow-up ${order.customer_name} via WhatsApp (tab baru)`"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-9"
            >
              <MessageCircle class="h-3.5 w-3.5" aria-hidden="true" />
              Follow-up WhatsApp
            </a>
            <p v-else class="text-xs font-medium text-[#991B1B] dark:text-[#FCA5A5]">
              Nomor tidak valid, follow-up WhatsApp tidak tersedia.
            </p>
          </div>
        </article>
      </li>
    </ul>

    <nav
      v-if="!ordersQuery.isLoading.value && (page > 1 || hasMore)"
      aria-label="Halaman pesanan website"
      class="flex flex-wrap items-center justify-between gap-2 text-xs text-text-secondary"
    >
      <span class="tabular-nums">
        Halaman <strong class="text-text-primary">{{ page }}</strong>
      </span>
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          :disabled="page === 1 || changingPage"
          class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0 sm:px-2.5"
          @click="goToOffset(offset - WEBSITE_ORDERS_PAGE_SIZE)"
        >
          Sebelumnya
        </button>
        <button
          type="button"
          :disabled="!hasMore || changingPage"
          class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0 sm:px-2.5"
          @click="goToOffset(offset + WEBSITE_ORDERS_PAGE_SIZE)"
        >
          Berikutnya
        </button>
      </div>
    </nav>
  </div>
</template>
