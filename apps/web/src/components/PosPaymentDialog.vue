<script setup lang="ts">
import { moneyFromKeypad, validateSale } from '@ekalliptus/contracts/pos';
import { Banknote, Delete, Landmark, QrCode, Smartphone, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import type { PosCartItem, PosPaymentMethod } from '@ekalliptus/contracts/pos';
import { formatRupiah } from '../lib/format.ts';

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
  if (props.method !== 'cash') return;
  if (/^\d$/.test(e.key)) press(e.key);
  else if (e.key === 'Backspace') press('back');
  else if (e.key === 'Escape') press('clear');
}

onMounted(() => window.addEventListener('keydown', onKeydown));
onUnmounted(() => window.removeEventListener('keydown', onKeydown));
</script>

<template>
  <div class="fixed inset-0 z-50 flex items-end justify-center bg-black/60 sm:items-center sm:p-6" role="dialog" aria-modal="true" aria-labelledby="pos-pay-title" @click.self="emit('close')">
    <div class="flex max-h-[92dvh] w-full max-w-lg flex-col rounded-t-2xl bg-surface sm:rounded-2xl">
      <header class="flex items-start justify-between gap-3 border-b border-border px-5 py-4">
        <div class="min-w-0">
          <p class="text-sm text-text-secondary">Pembayaran</p>
          <h2 id="pos-pay-title" class="flex items-center gap-2 text-lg font-bold text-text-primary">
            <component :is="METHOD_ICONS[method]" class="h-5 w-5 text-accent" aria-hidden="true" />
            {{ METHOD_LABELS[method] }}
          </h2>
        </div>
        <button type="button" class="flex h-11 w-11 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary" aria-label="Tutup" @click="emit('close')">
          <X class="h-5 w-5" aria-hidden="true" />
        </button>
      </header>

      <div class="min-h-0 flex-1 space-y-3 overflow-y-auto px-5 py-4">
        <div class="text-center">
          <p class="text-sm text-text-secondary">Total tagihan</p>
          <p class="font-mono text-4xl font-bold tabular-nums text-text-primary">{{ formatRupiah(total) }}</p>
        </div>

        <ul v-if="cart.length" class="max-h-24 divide-y divide-border overflow-y-auto rounded-lg border border-border px-3 text-sm">
          <li v-for="item in cart" :key="item.key" class="flex justify-between gap-3 py-1.5">
            <span class="min-w-0 truncate text-text-secondary">{{ item.qty }}× {{ item.item_name }}</span>
            <span class="font-mono tabular-nums text-text-primary">{{ formatRupiah(item.unit_price * item.qty) }}</span>
          </li>
        </ul>

        <template v-if="method === 'cash'">
          <div class="rounded-xl bg-surface-subtle px-4 py-3">
            <p class="text-sm text-text-secondary">Uang diterima</p>
            <p class="mt-1 text-right font-mono text-3xl font-bold tabular-nums" :class="paid > 0 ? 'text-text-primary' : 'text-text-muted'">
              {{ paid > 0 ? formatRupiah(paid) : 'Rp0' }}
            </p>
          </div>

          <div class="flex flex-wrap gap-2">
            <button v-for="amount in quickAmounts" :key="amount" type="button" class="min-h-11 rounded-lg border border-border-strong bg-surface px-3 text-sm font-semibold tabular-nums text-text-primary hover:border-accent" @click="digits = String(amount)">
              {{ amount === total ? 'Uang pas' : formatRupiah(amount) }}
            </button>
          </div>

          <div class="grid grid-cols-3 gap-2">
            <button v-for="key in ['1', '2', '3', '4', '5', '6', '7', '8', '9']" :key="key" type="button" class="h-12 rounded-xl border border-border-strong bg-surface font-mono text-2xl font-semibold text-text-primary hover:bg-surface-subtle active:bg-accent-soft min-[760px]:h-16" @click="press(key)">{{ key }}</button>
            <button type="button" class="h-12 rounded-xl border border-border-strong bg-surface font-mono text-2xl font-semibold text-text-primary hover:bg-surface-subtle active:bg-accent-soft min-[760px]:h-16" aria-label="0" @click="press('0')">0</button>
            <button type="button" class="col-span-2 flex h-12 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface text-text-secondary hover:bg-surface-subtle min-[760px]:h-16" aria-label="Hapus satu angka" @click="press('back')">
              <Delete class="h-6 w-6" aria-hidden="true" />
            </button>
          </div>

          <div class="flex items-baseline justify-between rounded-xl px-1">
            <span class="text-base text-text-secondary">Kembalian</span>
            <span class="font-mono text-3xl font-bold tabular-nums" :class="shortBy > 0 ? 'text-text-muted' : 'text-accent'">{{ formatRupiah(change) }}</span>
          </div>
          <p v-if="shortBy > 0" class="text-sm font-semibold text-danger">Kurang {{ formatRupiah(shortBy) }}</p>
        </template>

        <p v-else class="rounded-xl bg-surface-subtle px-4 py-3 text-sm text-text-secondary">
          Minta pelanggan membayar sebesar {{ formatRupiah(total) }} lewat {{ METHOD_LABELS[method] }}, lalu tekan konfirmasi setelah pembayaran diterima.
        </p>

        <p v-if="lowStockAlerts.length" class="text-sm text-warning" role="status">
          <span v-for="alert in lowStockAlerts" :key="alert.name" class="block">Stok {{ alert.name }} tersisa {{ alert.qty }}.</span>
        </p>
      </div>

      <div class="shrink-0 border-t border-border p-4">
        <button type="button" class="flex min-h-14 w-full items-center justify-center rounded-xl bg-accent px-4 text-lg font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50" :disabled="Boolean(reason) || submitting" @click="accept">
          {{ submitting ? 'Menyimpan…' : method === 'cash' ? `Terima ${formatRupiah(paid > 0 ? paid : total)}` : `Konfirmasi ${METHOD_LABELS[method]}` }}
        </button>
        <p v-if="reason" class="mt-2 text-center text-sm font-semibold text-danger" role="alert">{{ reason }}</p>
      </div>
    </div>
  </div>
</template>
