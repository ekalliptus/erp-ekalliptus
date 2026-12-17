<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { accountFor } from '@ekalliptus/contracts/pos';
import { computed, ref, watch } from 'vue';
import PosPaymentDialog from './PosPaymentDialog.vue';
import PosServiceDialog from './PosServiceDialog.vue';
import { ApiError, erpApi, type PosCatalogProduct, type PosPaymentMethod, type WorkOrderRow } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import {
  cartFromWorkOrder,
  formatDuration,
  methodBlocked,
  priceConflict,
  repriceCart,
  serviceCartLine,
  workOrderBlocker,
  workOrderItems,
  type RegisterLine,
  type ServiceLine,
} from '../lib/serviceOrders.ts';

const props = defineProps<{
  order: WorkOrderRow;
  canCreate: boolean;
}>();

const emit = defineEmits<{
  (event: 'close'): void;
  (event: 'saved'): void;
  (event: 'notice', kind: 'success' | 'error', message: string): void;
}>();

const qc = useQueryClient();
const catalogQuery = useQuery({ queryKey: ['finance', 'pos', 'catalog'], queryFn: erpApi.finance.posCatalog });
const products = computed<PosCatalogProduct[]>(() => catalogQuery.data.value?.products ?? []);
const accounts = computed(() => catalogQuery.data.value?.accounts ?? []);
const warehouseId = computed(() => catalogQuery.data.value?.default_warehouse_id ?? null);

/** The order's lines as a cart, so the options can be changed to what was found. */
const rebuilt = computed(() => cartFromWorkOrder(props.order, products.value));
const cart = ref<RegisterLine[] | null>(null);
watch(
  rebuilt,
  (value) => {
    if (!cart.value && value.error === null) cart.value = value.cart;
  },
  { immediate: true },
);

const total = computed(() => (cart.value ?? []).reduce((sum, line) => sum + line.unit_price * line.qty, 0));
const minutes = computed(() => (cart.value ?? []).reduce((sum, line) => sum + (line.service?.price?.minutes ?? 0), 0));
const blocker = computed(() => workOrderBlocker(cart.value ?? []));
const method = ref<PosPaymentMethod>('cash');
const paying = ref(false);
const serviceTarget = ref<{ product: PosCatalogProduct; line: ServiceLine } | null>(null);

function edit(item: RegisterLine) {
  const product = products.value.find((p) => p.id === item.inventory_item_id);
  if (product && item.service) serviceTarget.value = { product, line: item.service };
}

function confirmService(line: ServiceLine) {
  if (!serviceTarget.value || !cart.value) return;
  const product = serviceTarget.value.product;
  cart.value = cart.value.map((item) =>
    item.inventory_item_id === product.id && item.service ? serviceCartLine(product, line, 'base', item.key) : item,
  );
  serviceTarget.value = null;
}

function startPay(next: PosPaymentMethod) {
  if (blocker.value) {
    emit('notice', 'error', blocker.value);
    return;
  }
  const blocked = methodBlocked(next, accounts.value);
  if (blocked) {
    emit('notice', 'error', blocked);
    return;
  }
  method.value = next;
  paying.value = true;
}

const invoice = useMutation({
  mutationFn: (
    checkout:
      | { account_id: string; payment_method: PosPaymentMethod; paid_amount: number; expected_total: number; qris_payment_id: string | null }
      | undefined,
  ) =>
    erpApi.finance.invoiceWorkOrder(props.order.id, {
      ...workOrderItems(cart.value ?? []),
      checkout: checkout ? { ...checkout, warehouse_id: warehouseId.value } : null,
    }),
  onSuccess: (result) => {
    void qc.invalidateQueries({ queryKey: ['finance'] });
    emit('notice', 'success', `Work order ${result.work_order.wo_number} ditagih${result.sale ? '' : ' tanpa pembayaran'}.`);
    emit('saved');
  },
  onError: (err: unknown) => {
    const conflict = err instanceof ApiError ? priceConflict(err.details) : null;
    if (conflict) {
      void qc.invalidateQueries({ queryKey: ['finance', 'pos', 'catalog'] });
      emit('notice', 'error', `Harga berubah, katalog sekarang ${formatRupiah(conflict.actual)}. Katalog dimuat ulang, periksa lalu tagih lagi.`);
      return;
    }
    emit('notice', 'error', err instanceof Error ? err.message : 'Gagal menagih work order.');
  },
});

function pay(paid: number, qrisPaymentId?: string) {
  const account_id = accountFor(method.value, accounts.value);
  if (!account_id) return;
  invoice.mutate(
    total.value > 0
      ? {
          account_id,
          payment_method: method.value,
          paid_amount: paid,
          expected_total: total.value,
          qris_payment_id: qrisPaymentId ?? null,
        }
      : undefined,
  );
}

// After a price conflict the catalog comes back changed: price the lines again before the next try.
watch(products, (fresh) => {
  if (cart.value && invoice.isError.value) cart.value = repriceCart(cart.value, fresh, 'base');
});
</script>

<template>
  <section class="space-y-4 rounded-lg border border-border bg-surface p-4" aria-label="Tagih work order">
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div>
        <h3 class="text-sm font-bold text-text-primary">Tagih {{ order.wo_number }}</h3>
        <p class="text-xs text-text-secondary">
          Sesuaikan opsi dengan hasil pengerjaan, lalu terima pembayaran.
        </p>
      </div>
      <button
        type="button"
        class="min-h-11 rounded border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-9"
        @click="emit('close')"
      >
        Batal
      </button>
    </div>

    <p v-if="catalogQuery.isError.value" class="text-xs font-medium text-danger" role="alert">
      Katalog tidak bisa dimuat: {{ (catalogQuery.error.value as Error).message }}
    </p>
    <p v-else-if="rebuilt.error" class="text-xs font-medium text-danger" role="alert">{{ rebuilt.error }}</p>

    <ul v-if="cart" class="space-y-2" aria-label="Jasa yang akan ditagih">
      <li
        v-for="item in cart"
        :key="item.key"
        class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2"
      >
        <div class="min-w-0 flex-1">
          <p class="break-words text-sm font-medium text-text-primary">{{ item.item_name }}</p>
          <p v-if="item.service?.summary" class="text-xs text-text-secondary">{{ item.service.summary }}</p>
          <p v-if="item.service?.error" class="text-xs font-semibold text-danger" role="alert">{{ item.service.error }}</p>
        </div>
        <p class="font-mono text-sm font-semibold tabular-nums text-text-primary">{{ formatRupiah(item.unit_price * item.qty) }}</p>
        <button
          v-if="item.service"
          type="button"
          class="min-h-11 rounded border border-border-strong bg-surface px-3 text-xs font-semibold text-accent hover:bg-accent-soft sm:min-h-9"
          :aria-label="`Ubah opsi ${item.item_name}`"
          @click="edit(item)"
        >
          Ubah opsi
        </button>
      </li>
    </ul>

    <div class="flex flex-wrap items-baseline justify-between gap-2 border-t border-border pt-3">
      <p class="text-xs text-text-secondary">
        Total<template v-if="minutes">, sekitar {{ formatDuration(minutes, 'long') }}</template>
      </p>
      <p class="font-mono text-xl font-bold tabular-nums text-text-primary">{{ formatRupiah(total) }}</p>
    </div>
    <p v-if="blocker" class="text-xs font-semibold text-danger" role="alert">{{ blocker }}</p>

    <div v-if="canCreate && !blocker" class="flex flex-wrap gap-2">
      <button
        v-for="next in (['cash', 'qris', 'transfer', 'ewallet'] as PosPaymentMethod[])"
        :key="next"
        type="button"
        :disabled="total === 0 || invoice.isPending.value"
        class="min-h-11 flex-1 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-9"
        :data-pay="next"
        @click="startPay(next)"
      >
        {{ next === 'cash' ? 'Tunai' : next === 'qris' ? 'QRIS' : next === 'transfer' ? 'Transfer' : 'E-Wallet' }}
      </button>
      <button
        v-if="total === 0"
        type="button"
        data-action="close-free"
        :disabled="invoice.isPending.value"
        class="min-h-11 flex-1 rounded-md bg-accent px-3 text-xs font-bold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-9"
        @click="pay(0)"
      >
        Tutup tanpa pembayaran
      </button>
    </div>

    <PosServiceDialog
      v-if="serviceTarget"
      :key="serviceTarget.product.id"
      :product="serviceTarget.product"
      basis="base"
      :parts="products"
      :initial="serviceTarget.line"
      mode="edit"
      @close="serviceTarget = null"
      @confirm="confirmService"
      @diagnosis="serviceTarget = null"
    />
    <PosPaymentDialog
      v-if="paying"
      :cart="cart ?? []"
      :total="total"
      :method="method"
      :submitting="invoice.isPending.value"
      :block-reason="null"
      :low-stock-alerts="[]"
      @close="paying = false"
      @confirm="pay"
    />
  </section>
</template>
