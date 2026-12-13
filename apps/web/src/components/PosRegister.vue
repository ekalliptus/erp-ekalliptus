<script setup lang="ts">
import {
  accountFor,
  posTotals,
  type PosCartItem,
  type PosPaymentMethod,
} from '@ekalliptus/contracts/pos';
import { useMutation, useQueryClient } from '@tanstack/vue-query';
import { Banknote, Camera, Landmark, Minus, Pencil, Plus, QrCode, Search, ShoppingBag, Smartphone, Trash2, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { ErrorState } from '../components/StateViews.ts';
import PosPaymentDialog from './PosPaymentDialog.vue';
import { erpApi, type FinanceAccount, type PosCatalogProduct, type PosSaleRow } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';

const props = defineProps<{
  products: PosCatalogProduct[];
  accounts: FinanceAccount[];
  warehouseId: string | null;
  canCreate: boolean;
  loading: boolean;
  loadError: string | null;
}>();

const emit = defineEmits<{
  (event: 'retry'): void;
  (event: 'scan'): void;
  (event: 'manual'): void;
  (event: 'notice', kind: 'success' | 'error', text: string): void;
  (event: 'paid', sale: PosSaleRow, alerts: Array<{ name: string; qty: number }>): void;
}>();

const qc = useQueryClient();

// ---------- Catalog ----------
const search = ref('');

const visibleProducts = computed(() => {
  const q = search.value.trim().toLowerCase();
  if (!q) return props.products;
  return props.products.filter(
    (p) =>
      p.name.toLowerCase().includes(q) ||
      p.sku.toLowerCase().includes(q) ||
      (p.barcode ?? '').toLowerCase().includes(q),
  );
});

const stockOf = (p: PosCatalogProduct) =>
  props.warehouseId ? (p.stocks_by_warehouse[props.warehouseId] ?? 0) : p.total_stock;

// ---------- Cart ----------
const cart = ref<PosCartItem[]>([]);
/** The line added or changed last; it is flashed so the cashier sees the tap landed. */
const flashKey = ref<string | null>(null);
let flashTimer: ReturnType<typeof setTimeout> | null = null;

function flash(key: string) {
  flashKey.value = key;
  if (flashTimer) clearTimeout(flashTimer);
  flashTimer = setTimeout(() => {
    flashKey.value = null;
  }, 350);
}

function addProduct(p: PosCatalogProduct) {
  const price = Number(p.sell_price);
  // The price is judged first: a product without one cannot be sold however much is in stock.
  if (!(price > 0)) {
    emit('notice', 'error', `Harga jual ${p.name} belum diatur di Inventaris.`);
    return;
  }
  const stock = stockOf(p);
  const line = cart.value.find((c) => c.inventory_item_id === p.id);
  const nextQty = (line?.qty ?? 0) + 1;
  if (nextQty > stock) {
    emit('notice', 'error', `Stok ${p.name} di gudang ini tersisa ${stock} ${p.unit}.`);
    return;
  }
  if (line) {
    cart.value = cart.value.map((c) => (c.key === line.key ? { ...c, qty: nextQty } : c));
  } else {
    cart.value = [
      ...cart.value,
      {
        key: `inv-${p.id}`,
        inventory_item_id: p.id,
        sku: p.sku,
        item_name: p.name,
        unit: p.unit,
        unit_price: price,
        qty: 1,
        max_stock: stock,
      },
    ];
  }
  flash(`inv-${p.id}`);
}

function setQty(key: string, qty: number) {
  const line = cart.value.find((c) => c.key === key);
  if (!line) return;
  if (line.max_stock !== null && qty > line.max_stock) {
    emit('notice', 'error', `Stok ${line.item_name} tersisa ${line.max_stock} ${line.unit}.`);
    return;
  }
  cart.value = qty <= 0 ? cart.value.filter((c) => c.key !== key) : cart.value.map((c) => (c.key === key ? { ...c, qty } : c));
  flash(key);
}

const totals = computed(() => posTotals(cart.value));

const qtyInCart = (p: PosCatalogProduct) =>
  cart.value.find((c) => c.inventory_item_id === p.id)?.qty ?? 0;

/** Adds a product found by an exact barcode or SKU, as a scanner sends it. */
function scanCode(code: string): boolean {
  const q = code.trim().toLowerCase();
  if (!q) return false;
  const hit = props.products.find((p) => (p.barcode ?? '').toLowerCase() === q || p.sku.toLowerCase() === q);
  if (!hit || !props.canCreate) return false;
  addProduct(hit);
  return true;
}

function submitSearch() {
  if (scanCode(search.value)) search.value = '';
  else if (visibleProducts.value.length === 1 && props.canCreate) {
    addProduct(visibleProducts.value[0]!);
    search.value = '';
  }
}

// A scanner types the code and presses Enter, whatever field has the focus.
function onGlobalKeydown(e: KeyboardEvent) {
  const target = e.target as HTMLElement | null;
  const typing = target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA');
  if (typing || e.key !== 'Enter' || !search.value.trim()) return;
  e.preventDefault();
  submitSearch();
}

// ---------- Items that do not come from a product tile ----------
/** Adds a product looked up by its barcode or SKU. Returns false when no product has that code. */
function addByCode(code: string): boolean {
  return scanCode(code);
}

/** Adds an item typed in by the cashier, such as a service or something not kept in stock. */
function addManualItem(item: { name: string; price: number; qty: number; unit: string }) {
  cart.value = [
    ...cart.value,
    {
      key: `manual-${Date.now()}`,
      inventory_item_id: null,
      sku: null,
      item_name: item.name,
      unit: item.unit,
      unit_price: Math.round(item.price),
      qty: Math.max(1, Math.round(item.qty)),
      max_stock: null,
    },
  ];
}

defineExpose({ addByCode, addManualItem });

// ---------- Payment ----------
const PAYMENT_METHODS: Array<{ id: PosPaymentMethod; label: string; icon: typeof Banknote }> = [
  { id: 'cash', label: 'Tunai', icon: Banknote },
  { id: 'qris', label: 'QRIS', icon: QrCode },
  { id: 'transfer', label: 'Transfer', icon: Landmark },
  { id: 'ewallet', label: 'E-Wallet', icon: Smartphone },
];

const paying = ref(false);
const paymentMethod = ref<PosPaymentMethod>('cash');
const lowStockAlerts = ref<Array<{ name: string; qty: number }>>([]);

function openPayment(method: PosPaymentMethod) {
  const blocked = methodBlocked(method);
  if (blocked) {
    emit('notice', 'error', blocked);
    return;
  }
  lowStockAlerts.value = [];
  paymentMethod.value = method;
  paying.value = true;
}

/** The account the money of a method goes to; null when none of the right kind is active. */
const accountIdFor = (method: PosPaymentMethod) => accountFor(method, props.accounts);

const accountId = computed(() => accountIdFor(paymentMethod.value));

/** Why a payment method cannot be used right now, or null when it can. */
function methodBlocked(method: PosPaymentMethod): string | null {
  if (cart.value.length === 0) return 'Keranjang masih kosong.';
  if (!props.canCreate) return 'Anda tidak berwenang mencatat penjualan.';
  if (accountIdFor(method) === null) {
    const kind = method === 'cash' ? 'kas' : method === 'transfer' ? 'bank' : method === 'ewallet' ? 'e-wallet' : 'QRIS atau bank';
    return `Belum ada akun ${kind} yang aktif. Tambahkan di modul Keuangan.`;
  }
  return null;
}

const saleMut = useMutation({
  // The dialog only opens for a method that has an account, so there is always one here.
  mutationFn: (paidAmount: number) =>
    erpApi.finance.createPosSale({
      warehouse_id: props.warehouseId,
      account_id: accountId.value ?? '',
      payment_method: paymentMethod.value,
      paid_amount: paidAmount,
      items: cart.value.map((c) => ({
        inventory_item_id: c.inventory_item_id,
        sku: c.sku,
        item_name: c.item_name,
        unit: c.unit,
        qty: c.qty,
        unit_price: c.unit_price,
      })),
    }),
  onSuccess: (res) => {
    const sale = res.sale;
    lowStockAlerts.value = res.low_stock_alerts ?? [];
    cart.value = [];
    paying.value = false;
    void qc.invalidateQueries({ queryKey: ['finance'] });
    emit('paid', sale, lowStockAlerts.value);
  },
  onError: (err: unknown) => {
    emit('notice', 'error', err instanceof Error ? err.message : 'Gagal menyimpan penjualan.');
  },
});

// ---------- Emptying the cart takes a second tap, so one stray tap cannot wipe a sale ----------
const confirmClear = ref(false);
let clearTimer: ReturnType<typeof setTimeout> | null = null;

function requestClear() {
  if (confirmClear.value) {
    cart.value = [];
    confirmClear.value = false;
    return;
  }
  confirmClear.value = true;
  if (clearTimer) clearTimeout(clearTimer);
  clearTimer = setTimeout(() => {
    confirmClear.value = false;
  }, 3000);
}

// A different warehouse means different stock, so the cart cannot be carried over.
watch(
  () => props.warehouseId,
  () => {
    cart.value = [];
  },
);

onMounted(() => window.addEventListener('keydown', onGlobalKeydown));
onUnmounted(() => {
  window.removeEventListener('keydown', onGlobalKeydown);
  if (flashTimer) clearTimeout(flashTimer);
  if (clearTimer) clearTimeout(clearTimer);
});
</script>
<template>
  <div class="grid h-full min-h-0 grid-cols-1 gap-4 lg:grid-cols-12">
    <!-- Products -->
    <section class="flex min-h-0 flex-col lg:col-span-7" aria-label="Produk">
      <div class="relative">
        <Search class="pointer-events-none absolute left-4 top-1/2 h-5 w-5 -translate-y-1/2 text-text-muted" aria-hidden="true" />
        <input
          v-model="search"
          type="search"
          placeholder="Cari produk atau scan barcode"
          aria-label="Cari produk atau scan barcode"
          class="h-14 w-full rounded-xl border border-border-strong bg-surface pl-12 pr-12 text-base text-text-primary placeholder:text-text-muted focus:border-accent"
          @keydown.enter.prevent="submitSearch"
        />
        <button
          v-if="search"
          type="button"
          class="absolute right-3 top-1/2 flex h-8 w-8 -translate-y-1/2 items-center justify-center rounded-md text-text-muted hover:bg-surface-subtle hover:text-text-primary"
          aria-label="Hapus pencarian"
          @click="search = ''"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
      <div class="mt-3 grid grid-cols-2 gap-2">
        <button type="button" class="flex min-h-12 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface px-3 text-sm font-semibold text-text-primary hover:border-accent" @click="emit('scan')">
          <Camera class="h-5 w-5 text-accent" aria-hidden="true" />
          Scan barcode
        </button>
        <button type="button" class="flex min-h-12 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface px-3 text-sm font-semibold text-text-primary hover:border-accent disabled:cursor-not-allowed disabled:opacity-50" :disabled="!canCreate" @click="emit('manual')">
          <Pencil class="h-5 w-5 text-accent" aria-hidden="true" />
          Item manual
        </button>
      </div>

      <ErrorState v-if="loadError" :message="loadError" @retry="emit('retry')" />
      <div v-else-if="loading" class="mt-4 grid grid-cols-2 gap-3 xl:grid-cols-3 2xl:grid-cols-4">
        <div v-for="n in 8" :key="n" class="ep-shimmer h-36 rounded-xl border border-border" />
      </div>
      <p v-else-if="visibleProducts.length === 0" class="mt-6 rounded-xl border border-dashed border-border p-8 text-center text-sm text-text-secondary">
        Tidak ada produk yang cocok. Tambahkan produk di modul Inventaris.
      </p>
      <div v-else class="mt-4 grid min-h-0 flex-1 grid-cols-2 content-start gap-3 overflow-y-auto pb-4 xl:grid-cols-3 2xl:grid-cols-4">
        <button
          v-for="p in visibleProducts"
          :key="p.id"
          type="button"
          :disabled="!canCreate || stockOf(p) <= 0"
          class="relative flex min-h-36 flex-col justify-between rounded-xl border p-4 text-left transition-colors disabled:cursor-not-allowed"
          :class="[
            stockOf(p) <= 0
              ? 'border-border bg-surface-subtle opacity-50'
              : 'border-border bg-surface hover:border-accent active:bg-accent-soft',
            flashKey === `inv-${p.id}` ? 'ring-4 ring-accent' : '',
          ]"
          @click="addProduct(p)"
        >
          <span class="text-base font-semibold leading-snug text-text-primary">{{ p.name }}</span>
          <span class="mt-2 font-mono text-xl font-bold tabular-nums text-text-primary">{{ formatRupiah(p.sell_price) }}</span>
          <span class="mt-1 text-sm text-text-secondary">per {{ p.unit }}</span>
          <span
            class="absolute right-3 top-3 rounded-md px-2 py-0.5 text-xs font-semibold tabular-nums"
            :class="stockOf(p) <= 10 ? 'bg-warning-soft text-warning' : 'bg-surface-subtle text-text-secondary'"
          >
            {{ stockOf(p) <= 0 ? 'Habis' : `Stok ${stockOf(p)}` }}
          </span>
          <span
            v-if="qtyInCart(p) > 0"
            class="absolute -right-2 -top-2 flex h-8 min-w-8 items-center justify-center rounded-full bg-accent px-2 text-sm font-bold text-on-accent"
          >
            {{ qtyInCart(p) }}
          </span>
        </button>
      </div>
    </section>

    <!-- Cart -->
    <section class="flex min-h-0 flex-col rounded-xl border border-border bg-surface lg:col-span-5" aria-label="Keranjang">
      <header class="flex items-center justify-between border-b border-border px-4 py-3">
        <h2 class="flex items-center gap-2 text-base font-semibold text-text-primary">
          <ShoppingBag class="h-5 w-5 text-accent" aria-hidden="true" />
          Keranjang
          <span class="rounded-md bg-surface-subtle px-2 py-0.5 text-sm tabular-nums text-text-secondary">{{ totals.itemCount }}</span>
        </h2>
        <button
          v-if="cart.length > 0"
          type="button"
          class="min-h-11 rounded-lg px-3 text-sm font-semibold"
          :class="confirmClear ? 'bg-danger-soft text-danger' : 'text-text-secondary hover:bg-surface-subtle hover:text-danger'"
          @click="requestClear"
        >
          {{ confirmClear ? 'Tekan lagi untuk kosongkan' : 'Kosongkan' }}
        </button>
      </header>

      <div v-if="cart.length === 0" class="flex flex-1 flex-col items-center justify-center gap-1 px-6 text-center">
        <ShoppingBag class="h-10 w-10 text-text-muted" aria-hidden="true" />
        <p class="mt-2 text-base font-semibold text-text-primary">Keranjang kosong</p>
        <p class="text-sm text-text-secondary">Tekan produk di kiri untuk menambahkannya.</p>
      </div>
      <ul v-else class="min-h-0 flex-1 divide-y divide-border overflow-y-auto">
        <li
          v-for="item in cart"
          :key="item.key"
          class="flex items-center gap-3 px-4 py-3 transition-colors"
          :class="flashKey === item.key ? 'bg-accent-soft' : ''"
        >
          <div class="min-w-0 flex-1">
            <p class="truncate text-base font-medium text-text-primary">{{ item.item_name }}</p>
            <p class="text-sm tabular-nums text-text-secondary">{{ formatRupiah(item.unit_price) }} / {{ item.unit }}</p>
          </div>
          <div class="flex items-center gap-1" role="group" :aria-label="`Jumlah ${item.item_name}`">
            <button type="button" class="flex h-12 w-12 items-center justify-center rounded-lg border border-border-strong text-text-primary hover:border-accent" :aria-label="`Kurangi ${item.item_name}`" @click="setQty(item.key, item.qty - 1)">
              <Minus class="h-5 w-5" aria-hidden="true" />
            </button>
            <span class="w-10 text-center text-lg font-bold tabular-nums text-text-primary">{{ item.qty }}</span>
            <button type="button" class="flex h-12 w-12 items-center justify-center rounded-lg border border-border-strong text-text-primary hover:border-accent" :aria-label="`Tambah ${item.item_name}`" @click="setQty(item.key, item.qty + 1)">
              <Plus class="h-5 w-5" aria-hidden="true" />
            </button>
          </div>
          <p class="w-28 text-right font-mono text-base font-semibold tabular-nums text-text-primary">{{ formatRupiah(item.unit_price * item.qty) }}</p>
          <button type="button" class="flex h-12 w-12 items-center justify-center rounded-lg text-text-muted hover:bg-danger-soft hover:text-danger" :aria-label="`Hapus ${item.item_name}`" @click="setQty(item.key, 0)">
            <Trash2 class="h-5 w-5" aria-hidden="true" />
          </button>
        </li>
      </ul>

      <div class="space-y-3 border-t border-border p-4">
        <div class="flex items-baseline justify-between">
          <span class="text-base text-text-secondary">Total</span>
          <span class="font-mono text-3xl font-bold tabular-nums text-text-primary">{{ formatRupiah(totals.totalAmount) }}</span>
        </div>
        <div class="grid grid-cols-2 gap-2">
          <button
            v-for="method in PAYMENT_METHODS"
            :key="method.id"
            type="button"
            :disabled="cart.length === 0 || !canCreate"
            class="flex min-h-14 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface px-3 text-base font-semibold text-text-primary hover:border-accent disabled:cursor-not-allowed disabled:opacity-50"
            @click="openPayment(method.id)"
          >
            <component :is="method.icon" class="h-5 w-5 text-accent" aria-hidden="true" />
            {{ method.label }}
          </button>
        </div>
      </div>
    </section>

    <PosPaymentDialog
      v-if="paying"
      :cart="cart"
      :total="totals.totalAmount"
      :method="paymentMethod"
      :submitting="saleMut.isPending.value"
      :block-reason="null"
      :low-stock-alerts="lowStockAlerts"
      @close="paying = false"
      @confirm="(paid) => saleMut.mutate(paid)"
    />
  </div>
</template>
