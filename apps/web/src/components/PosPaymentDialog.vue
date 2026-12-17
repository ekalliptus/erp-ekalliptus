<script setup lang="ts">
import { moneyFromKeypad, validateSale } from '@ekalliptus/contracts/pos';
import { useQuery } from '@tanstack/vue-query';
import { Banknote, Delete, Landmark, LoaderCircle, QrCode, Smartphone, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import type { PosCartItem, PosPaymentMethod } from '@ekalliptus/contracts/pos';
import { ApiError, erpApi, type QrisPayment } from '../lib/api.ts';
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
  /** `qrisPaymentId` names the QRIS payment that paid the sale, when there is one. */
  (event: 'confirm', paid: number, qrisPaymentId?: string): void;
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

let closed = false;
const payment = ref<(QrisPayment & { qris: string; merchant_name: string | null }) | null>(null);
const paymentError = ref<unknown>(null);

async function openPayment() {
  paymentError.value = null;
  payment.value = null;
  try {
    const opened = await erpApi.finance.openQrisPayment(props.total);
    if (closed || opened.amount !== props.total || opened.gross_amount !== props.total) {
      await erpApi.finance.cancelQrisPayment(opened.id);
      throw new Error('Nominal QRIS tidak cocok.');
    }
    payment.value = opened;
  } catch (err) {
    paymentError.value = err;
  }
}

/** The shop has no QRIS set up: the customer scans the one at the counter and types the total. */
const qrisMissing = computed(() => paymentError.value instanceof ApiError && paymentError.value.status === 503);

// Asked every two seconds until the money arrives or the payment lapses.
const watched = useQuery({
  queryKey: computed(() => ['pos', 'qris-payment', payment.value?.id]),
  queryFn: () => erpApi.finance.qrisPayment(payment.value!.id),
  enabled: computed(() => payment.value !== null),
  refetchInterval: (query) => (query.state.data && query.state.data.status !== 'pending' ? false : 2000),
  staleTime: 0,
});
const latest = computed(() => watched.data.value?.id === payment.value?.id ? watched.data.value ?? payment.value : payment.value);
const paymentStatus = computed(() => latest.value?.status);
const inactive = computed(() => paymentStatus.value === 'expired' || paymentStatus.value === 'cancelled');
const blocked = computed(() => props.method === 'qris' && !qrisMissing.value &&
  (!payment.value || inactive.value || !!latest.value?.sale_id || payment.value.amount !== props.total));

// The phone saw the money: book the sale once, as if the cashier had pressed the button.
let autoBooked = false;
watch(paymentStatus, (status) => {
  if (status === 'paid' && latest.value?.confirmed_via === 'relay' && latest.value.auto_match && payment.value && !autoBooked && !props.submitting && !blocked.value && !reason.value) {
    autoBooked = true;
    emit('confirm', payment.value.gross_amount, payment.value.id);
  }
});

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
  if (reason.value || props.submitting || blocked.value) return;
  if (props.method === 'cash') emit('confirm', paid.value);
  // By hand: the cashier saw the money, the phone did not report it (yet).
  else if (payment.value && paymentStatus.value !== 'cancelled') emit('confirm', payment.value.gross_amount, payment.value.id);
  else emit('confirm', props.total);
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

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  if (props.method === 'qris') void openPayment();
});
onUnmounted(() => {
  closed = true;
  window.removeEventListener('keydown', onKeydown);
  // Walking away gives the amount back; the server refuses if the money already arrived.
  if (!props.submitting && payment.value && paymentStatus.value === 'pending') {
    erpApi.finance.cancelQrisPayment(payment.value.id).catch(() => undefined);
  }
});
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
            <div v-if="payment" :data-qris="payment.qris" class="flex flex-col items-center gap-1">
              <QrCodeCanvas v-if="paymentStatus === 'pending' && !blocked" :value="payment.qris" :size="232" :label="`QRIS ${formatRupiah(payment.gross_amount)}`" />
              <p class="text-xs font-semibold text-text-primary">{{ payment.merchant_name }}</p>
            </div>
            <div v-else-if="paymentError" role="alert" class="w-full rounded-xl bg-danger-soft px-4 py-3 text-sm text-danger">
              QR tidak bisa dibuat. Periksa koneksi, lalu
              <button type="button" class="font-bold underline" @click="openPayment">coba lagi</button>.
            </div>
            <div v-else class="h-[258px] w-[258px] max-w-full animate-pulse rounded-lg bg-surface-subtle" aria-label="Memuat QRIS" />
            <template v-if="payment">
              <p v-if="paymentStatus === 'paid'" role="status" class="text-sm font-semibold text-accent">Uang masuk. {{ submitting ? 'Menyimpan penjualan…' : 'Periksa status penjualan sebelum mencoba lagi.' }}</p>
              <p v-else-if="inactive" role="alert" class="text-sm text-danger">
                QR tidak aktif.
                <button type="button" class="font-bold underline" @click="openPayment">Buat QR baru</button>
              </p>
              <p v-else-if="blocked" role="alert">Total berubah. Tutup dan buka pembayaran lagi.</p>
              <p v-else-if="!latest?.auto_match || watched.isError.value" role="status" class="text-sm text-text-primary">Periksa mutasi DANA. Cocokkan nominal dan referensi sebelum konfirmasi manual.</p>
              <p v-else role="status" class="flex items-start justify-center gap-1.5 text-xs text-text-secondary sm:text-sm">
                <LoaderCircle class="mt-0.5 h-4 w-4 shrink-0 animate-spin text-accent" aria-hidden="true" />
                <span>Menunggu pembayaran. Konfirmasi manual hanya setelah uang masuk di DANA.</span>
              </p>
            </template>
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
        <button type="button" class="flex min-h-12 w-full items-center justify-center rounded-xl bg-accent px-4 text-base font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50 sm:min-h-14 sm:text-lg" :disabled="Boolean(reason) || submitting || blocked" @click="accept">
          {{ submitting ? 'Menyimpan…' : method === 'cash' ? `Terima ${formatRupiah(paid > 0 ? paid : total)}` : `Konfirmasi ${METHOD_LABELS[method]}` }}
        </button>
        <p v-if="reason" class="text-center text-xs font-semibold text-danger sm:text-sm" role="alert">{{ reason }}</p>
      </div>
    </div>
  </div>
</template>
