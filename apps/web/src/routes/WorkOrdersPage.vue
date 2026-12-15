<script setup lang="ts">
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { RefreshCw } from 'lucide-vue-next';
import { computed, ref } from 'vue';
import ServiceOptionsEditor from '../components/ServiceOptionsEditor.vue';
import WorkOrderBilling from '../components/WorkOrderBilling.vue';
import { CardListSkeleton } from '../components/Skeleton.ts';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { erpApi, type MeResponse, type WorkOrderRow, type WorkOrderStatus } from '../lib/api.ts';
import { formatDateTimeId, formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);
const isOwner = computed(() => me.value.role === 'owner');
const canCreate = computed(() => me.value.permissions.includes('finance:create'));

const qc = useQueryClient();
type Filter = '' | 'open' | WorkOrderStatus;
const FILTERS: Array<{ value: Filter; label: string }> = [
  { value: 'open', label: 'Dibuka' },
  { value: 'pending_diagnosis', label: 'Menunggu diagnosa' },
  { value: 'in_progress', label: 'Dikerjakan' },
  { value: 'ready', label: 'Selesai' },
  { value: 'invoiced', label: 'Ditagih' },
  { value: 'cancelled', label: 'Dibatalkan' },
];
const STATUS_LABELS: Record<WorkOrderStatus, string> = {
  pending_diagnosis: 'Menunggu diagnosa',
  in_progress: 'Dikerjakan',
  ready: 'Selesai dikerjakan',
  invoiced: 'Ditagih',
  cancelled: 'Dibatalkan',
};
const PAGE_SIZE = 30;
const OPEN: WorkOrderStatus[] = ['pending_diagnosis', 'in_progress', 'ready'];

const tab = ref<'orders' | 'options'>('orders');
const filter = ref<Filter>('open');
const offset = ref(0);
const selectedId = ref<string | null>(null);
const billing = ref(false);
const cancelling = ref(false);
const reason = ref('');

const ordersQuery = useQuery({
  queryKey: computed(() => ['work-orders', filter.value, offset.value] as const),
  queryFn: ({ queryKey }) => erpApi.finance.workOrders(queryKey[1], queryKey[2]),
  placeholderData: keepPreviousData,
});
const selectedQuery = useQuery({
  queryKey: computed(() => ['work-orders', 'detail', selectedId.value] as const),
  queryFn: () => erpApi.finance.workOrder(selectedId.value!),
  enabled: computed(() => selectedId.value !== null),
});

const rows = computed(() => ordersQuery.data.value?.work_orders ?? []);
const page = computed(() => Math.floor(offset.value / PAGE_SIZE) + 1);
const hasMore = computed(() => ordersQuery.data.value?.has_more ?? false);
/** The selected order, as the list last heard of it or as it was fetched on its own. */
const selected = computed<WorkOrderRow | null>(() => {
  const own = selectedQuery.data.value?.work_order;
  if (own) return own;
  return rows.value.find((row) => row.id === selectedId.value) ?? null;
});
const isOpen = computed(() => selected.value !== null && OPEN.includes(selected.value.status));

function pick(next: Filter) {
  filter.value = next;
  offset.value = 0;
}

function goToOffset(next: number) {
  offset.value = Math.max(0, next);
}

function open(id: string) {
  selectedId.value = id;
  billing.value = false;
  cancelling.value = false;
  reason.value = '';
}

async function refresh() {
  await Promise.all([
    qc.invalidateQueries({ queryKey: ['work-orders'] }),
    qc.invalidateQueries({ queryKey: ['finance'] }),
  ]);
}

const statusMut = useMutation({
  mutationFn: (body: { status: 'in_progress' | 'ready' | 'cancelled'; cancel_reason?: string }) =>
    erpApi.finance.setWorkOrderStatus(selectedId.value!, body.status, body.cancel_reason ?? null),
  onSuccess: async (result) => {
    cancelling.value = false;
    reason.value = '';
    await refresh();
    return result;
  },
  onError: (err: unknown) => {
    errorNotice.value = err instanceof Error ? err.message : 'Gagal mengubah status work order.';
  },
});

/** The last thing that worked, said in a line so the Owner knows the save landed. */
const savedNotice = ref<string | null>(null);
const errorNotice = ref<string | null>(null);
function notice(kind: 'success' | 'error', message: string) {
  errorNotice.value = kind === 'error' ? message : null;
  savedNotice.value = kind === 'success' ? message : null;
  if (kind === 'success') {
    void refresh();
  }
}

function cancel() {
  if (reason.value.trim().length < 3) return;
  statusMut.mutate({ status: 'cancelled', cancel_reason: reason.value.trim() });
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h2 class="font-display text-lg font-bold text-text-primary">Servis &amp; Work Order</h2>
        <p class="text-xs text-text-secondary">
          Unit yang diterima dari pelanggan. Setelah diperiksa, sesuaikan opsinya lalu tagih.
        </p>
      </div>
      <div class="flex gap-2">
        <button
          type="button"
          class="min-h-11 rounded-md border px-3 text-xs font-semibold sm:min-h-9"
          :class="tab === 'orders' ? 'border-accent bg-accent-soft text-text-primary' : 'border-border-strong bg-surface text-text-secondary'"
          :aria-pressed="tab === 'orders'"
          @click="tab = 'orders'"
        >
          Work Order
        </button>
        <button
          v-if="isOwner"
          type="button"
          class="min-h-11 rounded-md border px-3 text-xs font-semibold sm:min-h-9"
          :class="tab === 'options' ? 'border-accent bg-accent-soft text-text-primary' : 'border-border-strong bg-surface text-text-secondary'"
          :aria-pressed="tab === 'options'"
          @click="tab = 'options'"
        >
          Opsi Jasa
        </button>
      </div>
    </div>

    <!-- Said on either tab: what was saved, or what went wrong. -->
    <p v-if="errorNotice" role="alert" class="rounded-md bg-danger-soft px-3 py-2 text-xs font-semibold text-danger">
      {{ errorNotice }}
    </p>
    <p v-else-if="savedNotice" role="status" class="rounded-md bg-accent-soft px-3 py-2 text-xs font-semibold text-accent">
      {{ savedNotice }}
    </p>

    <ServiceOptionsEditor v-if="tab === 'options'" @notice="notice" />

    <template v-else>
      <div class="flex flex-wrap items-center gap-2" role="group" aria-label="Status work order">
        <button
          v-for="option in FILTERS"
          :key="option.value"
          type="button"
          class="min-h-11 rounded-full border px-3 text-xs font-semibold sm:min-h-9"
          :class="filter === option.value ? 'border-accent bg-accent text-on-accent' : 'border-border-strong bg-surface text-text-secondary hover:bg-surface-subtle'"
          :aria-pressed="filter === option.value"
          @click="pick(option.value)"
        >
          {{ option.label }}
        </button>
        <button
          type="button"
          :disabled="ordersQuery.isFetching.value"
          class="inline-flex min-h-11 items-center gap-2 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-60 sm:min-h-9"
          @click="() => void ordersQuery.refetch()"
        >
          <RefreshCw class="h-3.5 w-3.5 motion-reduce:animate-none" :class="{ 'animate-spin': ordersQuery.isFetching.value }" aria-hidden="true" />
          <span>{{ ordersQuery.isFetching.value ? 'Memuat...' : 'Muat Ulang' }}</span>
        </button>
      </div>

      <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section class="space-y-3" aria-label="Daftar work order">
          <CardListSkeleton v-if="ordersQuery.isLoading.value" :count="4" label="Memuat work order..." />
          <ErrorState
            v-else-if="ordersQuery.isError.value"
            :message="(ordersQuery.error.value as Error).message"
            @retry="() => void ordersQuery.refetch()"
          />
          <EmptyState
            v-else-if="rows.length === 0"
            title="Tidak ada work order di sini"
            description="Unit yang diterima dari kasir akan muncul di daftar ini."
          />
          <ul v-else class="space-y-3" :aria-busy="ordersQuery.isPlaceholderData.value">
            <li v-for="row in rows" :key="row.id">
              <button
                type="button"
                class="w-full space-y-2 rounded-lg border bg-surface p-4 text-left hover:bg-surface-subtle"
                :class="row.id === selectedId ? 'border-accent' : 'border-border'"
                :aria-pressed="row.id === selectedId"
                @click="open(row.id)"
              >
                <div class="flex flex-wrap items-start justify-between gap-2">
                  <p class="text-sm font-semibold text-text-primary">{{ row.customer_name }}</p>
                  <span
                    class="inline-flex shrink-0 items-center rounded-full border px-2 py-0.5 text-[11px] font-semibold"
                    :class="row.status === 'cancelled' ? 'border-border bg-surface-subtle text-text-secondary' : 'border-accent/40 bg-accent-soft text-accent'"
                  >
                    {{ STATUS_LABELS[row.status] }}
                  </span>
                </div>
                <p class="break-words text-xs text-text-secondary">
                  {{ row.device_label }}<template v-if="row.device_serial">, seri {{ row.device_serial }}</template>
                </p>
                <div class="flex flex-wrap items-baseline justify-between gap-2 text-xs">
                  <span class="tabular-nums text-text-secondary">
                    {{ row.wo_number }}, {{ formatDateTimeId(row.created_at) }}
                  </span>
                  <span class="font-mono font-semibold tabular-nums text-text-primary">
                    <template v-if="row.status === 'pending_diagnosis' && row.estimate_min !== row.estimate_max">
                      {{ formatRupiah(row.estimate_min) }} - {{ formatRupiah(row.estimate_max) }}
                    </template>
                    <template v-else>{{ formatRupiah(row.total_amount) }}</template>
                  </span>
                </div>
              </button>
            </li>
          </ul>

          <nav
            v-if="!ordersQuery.isLoading.value && (page > 1 || hasMore)"
            aria-label="Halaman work order"
            class="flex items-center justify-between gap-2 text-xs text-text-secondary"
          >
            <span class="tabular-nums">Halaman <strong class="text-text-primary">{{ page }}</strong></span>
            <div class="flex items-center gap-1.5">
              <button type="button" :disabled="page === 1" class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0" @click="goToOffset(offset - PAGE_SIZE)">Sebelumnya</button>
              <button type="button" :disabled="!hasMore" class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0" @click="goToOffset(offset + PAGE_SIZE)">Berikutnya</button>
            </div>
          </nav>
        </section>

        <section v-if="selected" class="space-y-4 rounded-lg border border-border bg-surface p-4" aria-label="Detail work order">
          <div class="flex flex-wrap items-start justify-between gap-2">
            <div class="min-w-0">
              <h3 class="font-mono text-sm font-bold text-text-primary">{{ selected.wo_number }}</h3>
              <p class="text-xs tabular-nums text-text-secondary">Diterima {{ formatDateTimeId(selected.created_at) }}<template v-if="selected.created_by_name"> oleh {{ selected.created_by_name }}</template></p>
            </div>
            <span class="inline-flex shrink-0 items-center rounded-full border border-accent/40 bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-accent">
              {{ STATUS_LABELS[selected.status] }}
            </span>
          </div>

          <dl class="grid grid-cols-1 gap-x-4 gap-y-2 text-sm sm:grid-cols-2">
            <div><dt class="text-xs text-text-secondary">Pelanggan</dt><dd class="font-medium text-text-primary">{{ selected.customer_name }}<template v-if="selected.customer_phone">, {{ selected.customer_phone }}</template></dd></div>
            <div><dt class="text-xs text-text-secondary">Perangkat</dt><dd class="text-text-primary">{{ selected.device_label }}<template v-if="selected.device_serial"> ({{ selected.device_serial }})</template></dd></div>
            <div class="sm:col-span-2"><dt class="text-xs text-text-secondary">Keluhan</dt><dd class="whitespace-pre-line text-text-primary">{{ selected.complaint }}</dd></div>
            <div v-if="selected.received_with" class="sm:col-span-2"><dt class="text-xs text-text-secondary">Kelengkapan</dt><dd class="text-text-primary">{{ selected.received_with }}</dd></div>
            <div v-if="selected.technician_name"><dt class="text-xs text-text-secondary">Teknisi</dt><dd class="text-text-primary">{{ selected.technician_name }}</dd></div>
          </dl>

          <ul class="space-y-2" aria-label="Jasa dan sparepart">
            <li v-for="item in selected.items" :key="item.id" class="rounded-md border border-border bg-surface-subtle px-3 py-2 text-sm">
              <div class="flex items-start justify-between gap-2">
                <p class="min-w-0 break-words font-medium text-text-primary">
                  {{ item.item_name }}
                  <span v-if="item.customer_supplied_part" class="text-xs font-normal text-text-secondary">(sparepart dari customer)</span>
                </p>
                <p class="shrink-0 font-mono font-semibold tabular-nums text-text-primary">{{ formatRupiah(item.line_total) }}</p>
              </div>
              <ul v-if="item.modifiers.length" class="mt-1 space-y-0 border-l-2 border-border pl-2 text-xs text-text-secondary">
                <li v-for="modifier in item.modifiers" :key="modifier.modifier_option_id ?? modifier.option_name" class="flex justify-between gap-2">
                  <span>{{ modifier.option_name }}</span>
                  <span class="tabular-nums">{{ modifier.price_delta === '0' ? '' : (Number(modifier.price_delta) < 0 ? '-' : '+') + formatRupiah(Math.abs(Number(modifier.price_delta))) }}</span>
                </li>
              </ul>
              <p v-if="item.technician_note" class="mt-1 text-xs text-text-secondary">Catatan: {{ item.technician_note }}</p>
            </li>
          </ul>

          <div class="flex flex-wrap items-baseline justify-between gap-2 border-t border-border pt-3">
            <p class="text-xs text-text-secondary">
              <template v-if="selected.status === 'pending_diagnosis'">Perkiraan</template>
              <template v-else>Total</template>
              <template v-if="selected.total_minutes">, sekitar {{ Math.floor(selected.total_minutes / 60) }} jam {{ selected.total_minutes % 60 }} menit</template>
            </p>
            <p class="font-mono text-lg font-bold tabular-nums text-text-primary">
              <template v-if="selected.status === 'pending_diagnosis' && selected.estimate_min !== selected.estimate_max">{{ formatRupiah(selected.estimate_min) }} - {{ formatRupiah(selected.estimate_max) }}</template>
              <template v-else>{{ formatRupiah(selected.total_amount) }}</template>
            </p>
          </div>
          <p v-if="selected.status === 'invoiced' && selected.sale_number" class="text-xs text-text-secondary">Dibayar lewat penjualan {{ selected.sale_number }}.</p>
          <p v-if="selected.status === 'cancelled' && selected.cancel_reason" class="text-xs text-text-secondary">Alasan: {{ selected.cancel_reason }}</p>

          <WorkOrderBilling
            v-if="billing && isOpen"
            :key="selected.id + selected.updated_at"
            :order="selected"
            :can-create="canCreate"
            @close="billing = false"
            @saved="async () => { billing = false; await refresh(); }"
            @notice="notice"
          />

          <div v-else-if="isOpen" class="flex flex-wrap gap-2">
            <button
              v-if="canCreate && selected.status === 'pending_diagnosis'"
              type="button"
              :disabled="statusMut.isPending.value"
              class="min-h-11 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-9"
              @click="statusMut.mutate({ status: 'in_progress' })"
            >
              Mulai dikerjakan
            </button>
            <button
              v-if="canCreate && selected.status === 'in_progress'"
              type="button"
              :disabled="statusMut.isPending.value"
              class="min-h-11 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-9"
              @click="statusMut.mutate({ status: 'ready' })"
            >
              Selesai dikerjakan
            </button>
            <button
              v-if="canCreate"
              type="button"
              class="min-h-11 rounded-md bg-accent px-3 text-xs font-bold text-on-accent hover:bg-accent-hover sm:min-h-9"
              @click="billing = true"
            >
              Tagih
            </button>
            <button
              v-if="canCreate"
              type="button"
              class="min-h-11 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-danger hover:bg-danger-soft sm:min-h-9"
              :aria-expanded="cancelling"
              @click="cancelling = !cancelling"
            >
              Batalkan
            </button>
            <form v-if="cancelling" class="flex w-full flex-wrap gap-2" @submit.prevent="cancel">
              <label for="work-order-reason" class="sr-only">Alasan pembatalan</label>
              <input id="work-order-reason" v-model="reason" type="text" maxlength="300" placeholder="Alasan pembatalan" class="min-h-11 min-w-0 flex-1 rounded-md border border-border-strong bg-surface px-3 text-sm text-text-primary sm:min-h-9" />
              <button type="submit" :disabled="reason.trim().length < 3 || statusMut.isPending.value" class="min-h-11 rounded-md bg-danger px-3 text-xs font-bold text-white disabled:opacity-50 sm:min-h-9">Ya, batalkan</button>
            </form>
          </div>
        </section>
      </div>
    </template>
  </div>
</template>
