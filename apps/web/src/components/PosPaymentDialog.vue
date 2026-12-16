<script setup lang="ts">
import { moneyFromKeypad, validateSale } from '@ekalliptus/contracts/pos';
import { useQuery } from '@tanstack/vue-query';
import { Banknote, Delete, Landmark, QrCode, Smartphone, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import type { PosCartItem, PosPaymentMethod } from '@ekalliptus/contracts/pos';
import { ApiError, erpApi } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import QrCodeCanvas from './QrCodeCanvas.vue';

const props = defineProps<{
  cart: PosCartItem[];
  total: number;
  method: PosPaymentMethod;
  submitting: boolean;
  blockReason: string | null;
  lowStockAlerts: Array<{ name: string; qty: number }>;
}>();

const emit = defineEmits<{
  (event: 'close'): void;
  (event: 'confirm', paid: number): void;
}>();

const METHOD_LABELS: Record<PosPaymentMethod, string> = {
  cash: 'Tunai',
  qris: 'QRIS',
  transfer: 'Transfer',
  ewallet: 'E-Wallet',
};
const METHOD_ICONS = { cash: Banknote, qris: QrCode, transfer: Landmark, ewallet: Smartphone };

const digits = ref('');
const paid = computed(() => moneyFromKeypad(digits.value));
const change = computed(() => Math.max(0, paid.value - props.total));

const quickAmounts = computed(() => {
  const total = props.total;
  const round = total <= 50000 ? 50000 : Math.ceil(total / 50000) * 50000;
  return [...new Set([total, round, 100000, 150000, 200000])].filter((amount) => amount >= total);
});

const shortBy = computed(() => Math.max(0, props.total - paid.value));

// The QR the customer scans already carries the total, so their app fills in the amount.
const qris = useQuery({
  queryKey: computed(() => ['pos', 'qris', props.total]),
  queryFn: () => erpApi.finance.posQris(props.total),
  enabled: computed(() => props.method === 'qris' && props.total > 0),
  staleTime: Infinity,
  retry: (count, error) => !(error instanceof ApiError && error.status < 500) && count < 2,
});
/** The shop has no QRIS set up: the customer scans the one at the counter and types the total. */
const qrisMissing = computed(() => qris.error.value instanceof ApiError && qris.error.value.status === 503);

/** Why the sale cannot be completed yet with what has been entered so far. */
const reason = computed(
  () =>
    props.blockReason ??
    validateSale(props.cart, props.total, props.method, props.method === 'cash' ? paid.value || null : null),
);

function press(key: string) {
  if (key === 'clear') digits.value = '';
  else if (key === 'back') digits.value = digits.value.slice(0, -1);
  else if (digits.value.length < 9) digits.value = (digits.value + key).replace(/^0+(?=\d)/, '');
}

function accept() {
  if (reason.value || props.submitting) return;
  emit('confirm', props.method === 'cash' ? paid.value : props.total);
}

function onKeydown(e: KeyboardEvent) {
  if (props.submitting) return;
  if (e.key === 'Escape') {
    if (props.method === 'cash' && digits.value.length > 0) {
      press('clear');
    } else {
      emit('close');
    }
    return;
  }
  if (props.method !== 'cash') return;
  if (/^\d$/.test(e.key)) press(e.key);
  else if (e.key === 'Backspace') press('back');
}

function requestClose() {
  if (!props.submitting) emit('close');
}

onMounted(() => window.addEventListener('keydown', onKeydown));
onUnmounted(() => window.removeEventListener('keydown', onKeydown));
</script>

<template>
  <div class="fixed inset-0 z-50 flex items-end justify-center bg-black/60 sm:items-center sm:p-6" role="dialog" aria-modal="true" aria-labelledby="pos-pay-title" @click.self="requestClose">
    <div class="flex max-h-[94dvh] w-full max-w-lg flex-col rounded-t-2xl bg-surface sm:max-h-[92dvh] sm:rounded-2xl">
      <header class="flex items-center justify-between gap-3 border-b border-border px-4 py-2 sm:px-5 sm:py-3">
        <div class="min-w-0">
          <p class="text-xs text-text-secondary sm:text-sm">Pembayaran</p>
          <h2 id="pos-pay-title" class="flex items-center gap-2 text-base font-bold text-text-primary sm:text-lg">
            <component :is="METHOD_ICONS[method]" class="h-5 w-5 text-accent" aria-hidden="true" />
            {{ METHOD_LABELS[method] }}
          </h2>
        </div>
        <button
          type="button"
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary disabled:cursor-not-allowed disabled:opacity-50"
          :disabled="submitting"
          aria-label="Tutup"
          @click="requestClose"
        >
          <X class="h-5 w-5" aria-hidden="true" />
        </button>
      </header>

      <div class="min-h-0 flex-1 space-y-1.5 overflow-y-auto px-4 py-2 sm:space-y-2.5 sm:px-5 sm:py-3">
        <div class="text-center">
          <p class="text-xs text-text-secondary sm:text-sm">Total tagihan</p>
          <p class="font-mono text-2xl font-bold tabular-nums text-text-primary sm:text-3xl">{{ formatRupiah(total) }}</p>
        </div>

        <ul v-if="cart.length" class="max-h-16 divide-y divide-border overflow-y-auto rounded-lg border border-border px-3 text-xs sm:max-h-20 sm:text-sm">
          <li v-for="item in cart" :key="item.key" class="flex justify-between gap-3 py-1 sm:py-1.5">
            <span class="min-w-0 truncate text-text-secondary">{{ item.qty }}× {{ item.item_name }}</span>
            <span class="font-mono tabular-nums text-text-primary">{{ formatRupiah(item.unit_price * item.qty) }}</span>
          </li>
        </ul>

        <template v-if="method === 'cash'">
          <div class="flex items-baseline justify-between gap-3 rounded-xl bg-surface-subtle px-3.5 py-2 sm:px-4 sm:py-2.5">
            <p class="shrink-0 text-xs text-text-secondary sm:text-sm">Uang diterima</p>
            <p class="min-w-0 truncate text-right font-mono text-xl font-bold tabular-nums sm:text-3xl" :class="paid > 0 ? 'text-text-primary' : 'text-text-muted'">
              {{ paid > 0 ? formatRupiah(paid) : formatRupiah(0) }}
            </p>
          </div>

          <div class="flex flex-wrap gap-1.5 sm:gap-2">
            <button v-for="amount in quickAmounts" :key="amount" type="button" class="min-h-11 rounded-lg border border-border-strong bg-surface px-3 text-xs font-semibold tabular-nums text-text-primary hover:border-accent sm:text-sm" @click="digits = String(amount)">
              {{ amount === total ? 'Uang pas' : formatRupiah(amount) }}
            </button>
          </div>

          <div class="grid grid-cols-3 gap-1.5 sm:gap-2">
            <button v-for="key in ['1', '2', '3', '4', '5', '6', '7', '8', '9']" :key="key" type="button" class="h-11 rounded-xl border border-border-strong bg-surface font-mono text-xl font-semibold text-text-primary hover:bg-surface-subtle active:bg-accent-soft sm:h-12 sm:text-2xl" @click="press(key)">{{ key }}</button>
            <button type="button" class="h-11 rounded-xl border border-border-strong bg-surface font-mono text-xl font-semibold text-text-primary hover:bg-surface-subtle active:bg-accent-soft sm:h-12 sm:text-2xl" aria-label="0" @click="press('0')">0</button>
            <button type="button" class="col-span-2 flex h-11 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface text-text-secondary hover:bg-surface-subtle sm:h-12" aria-label="Hapus satu angka" @click="press('back')">
              <Delete class="h-5 w-5 sm:h-6 sm:w-6" aria-hidden="true" />
            </button>
          </div>
        </template>

        <template v-else-if="method === 'qris' && !qrisMissing">
          <div class="flex flex-col items-center gap-1.5 text-center">
            <div v-if="qris.data.value" :data-qris="qris.data.value.qris" class="flex flex-col items-center gap-1">
              <QrCodeCanvas :value="qris.data.value.qris" :size="232" :label="`QRIS ${formatRupiah(total)}`" />
              <p class="text-xs font-semibold text-text-primary">{{ qris.data.value.merchant_name }}</p>
            </div>
            <div v-else-if="qris.isError.value" role="alert" class="w-full rounded-xl bg-danger-soft px-4 py-3 text-sm text-danger">
              QR tidak bisa dimuat. Periksa koneksi, lalu
              <button type="button" class="font-bold underline" @click="qris.refetch()">coba lagi</button>.
            </div>
            <div v-else class="h-[258px] w-[258px] max-w-full animate-pulse rounded-lg bg-surface-subtle" aria-label="Memuat QRIS" />
            <p class="text-sm text-text-secondary">
              Pelanggan scan dengan aplikasi bank atau e-wallet; nominal {{ formatRupiah(total) }} terisi otomatis. Tekan konfirmasi setelah notifikasi uang masuk.
            </p>
          </div>
        </template>

        <p v-else class="rounded-xl bg-surface-subtle px-4 py-3 text-sm text-text-secondary">
          <template v-if="qrisMissing">QRIS toko belum diatur, jadi QR berisi nominal belum bisa dibuat. </template>
          Minta pelanggan membayar sebesar {{ formatRupiah(total) }} lewat {{ METHOD_LABELS[method] }}, lalu tekan konfirmasi setelah pembayaran diterima.
        </p>

        <p v-if="lowStockAlerts.length" class="text-sm text-warning" role="status">
          <span v-for="alert in lowStockAlerts" :key="alert.name" class="block">Stok {{ alert.name }} tersisa {{ alert.qty }}.</span>
        </p>
      </div>

      <div class="shrink-0 space-y-1.5 border-t border-border px-4 py-2.5 sm:space-y-2 sm:px-5 sm:py-3">
        <div v-if="method === 'cash'" data-pos-change-row class="flex items-baseline justify-between gap-2 px-0.5">
          <span class="text-sm font-medium text-text-secondary sm:text-base">Kembalian</span>
          <span class="font-mono text-xl font-bold tabular-nums sm:text-2xl" :class="shortBy > 0 ? 'text-text-muted' : 'text-accent'">{{ formatRupiah(change) }}</span>
        </div>
        <button type="button" class="flex min-h-12 w-full items-center justify-center rounded-xl bg-accent px-4 text-base font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50 sm:min-h-14 sm:text-lg" :disabled="Boolean(reason) || submitting" @click="accept">
          {{ submitting ? 'Menyimpan…' : method === 'cash' ? `Terima ${formatRupiah(paid > 0 ? paid : total)}` : `Konfirmasi ${METHOD_LABELS[method]}` }}
        </button>
        <p v-if="reason" class="text-center text-xs font-semibold text-danger sm:text-sm" role="alert">{{ reason }}</p>
      </div>
    </div>
  </div>
</template>
