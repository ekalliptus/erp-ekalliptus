<script setup lang="ts">
import {
  accountFor,
  computeCatalogUnitPrice,
  formatCatalogLineName,
  posTotals,
  type PosCartItem,
  type PosPaymentMethod,
} from '@ekalliptus/contracts/pos';
import { servicePriceRange, type PercentBasis } from '@ekalliptus/contracts/service-pricing';
import { useMutation, useQueryClient } from '@tanstack/vue-query';
import { Banknote, Camera, ChevronDown, ChevronUp, Landmark, Minus, Pencil, Plus, QrCode, Search, ShoppingBag, SlidersHorizontal, Smartphone, Trash2, Wrench, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { ErrorState } from '../components/StateViews.ts';
import PosCustomPriceDialog from './PosCustomPriceDialog.vue';
import PosIntakeDialog from './PosIntakeDialog.vue';
import PosPaymentDialog from './PosPaymentDialog.vue';
import PosServiceDialog from './PosServiceDialog.vue';
import { ApiError, erpApi, type FinanceAccount, type PosCatalogProduct, type PosSaleRow, type WorkOrderRow } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import {
  createRequestIdKeeper,
  intakePayload,
  isWorkOrderCart,
  opensServiceDialog,
  priceConflict,
  repriceCart,
  serviceCartLine,
  toServiceDefinition,
  workOrderBlocker,
  workOrderItems,
  type IntakeForm,
  type RegisterLine,
  type ServiceLine,
} from '../lib/serviceOrders.ts';

const TILE_PAGE_SIZE = 60;

const props = withDefaults(
  defineProps<{
    products: PosCatalogProduct[];
    accounts: FinanceAccount[];
    warehouseId: string | null;
    canCreate: boolean;
    canManageCatalog?: boolean;
    loading: boolean;
    loadError: string | null;
    /** What a percent option is a percent of, as the catalog sends it. */
    percentBasis?: PercentBasis;
  }>(),
  { percentBasis: 'base' },
);

const emit = defineEmits<{
  (event: 'retry'): void;
  (event: 'scan'): void;
  (event: 'manual'): void;
  (event: 'manage-catalog'): void;
  (event: 'notice', kind: 'success' | 'error', text: string): void;
  (event: 'paid', sale: PosSaleRow, alerts: Array<{ name: string; qty: number }>): void;
}>();

const qc = useQueryClient();

// ---------- Catalog ----------
const search = ref('');
const typeFilter = ref<'all' | 'service' | 'product'>('all');
const tileLimit = ref(TILE_PAGE_SIZE);

const isService = (p: PosCatalogProduct) => p.item_type === 'service';
const hasServices = computed(() => props.products.some(isService));

watch([search, typeFilter, () => props.warehouseId], () => {
  tileLimit.value = TILE_PAGE_SIZE;
});

watch(hasServices, (present) => {
  if (!present) typeFilter.value = 'all';
});

const visibleProducts = computed(() => {
  const q = search.value.trim().toLowerCase();
  return props.products.filter((p) => {
    if (typeFilter.value === 'service' && !isService(p)) return false;
    if (typeFilter.value === 'product' && isService(p)) return false;
    if (!q) return true;
    return (
      p.name.toLowerCase().includes(q) ||
      p.sku.toLowerCase().includes(q) ||
      (p.barcode ?? '').toLowerCase().includes(q)
    );
  });
});

const displayedProducts = computed(() => visibleProducts.value.slice(0, tileLimit.value));
const remainingProducts = computed(() =>
  Math.max(0, visibleProducts.value.length - displayedProducts.value.length),
);

const stockOf = (p: PosCatalogProduct) =>
  props.warehouseId ? (p.stocks_by_warehouse[props.warehouseId] ?? 0) : p.total_stock;

function stockPercent(p: PosCatalogProduct): number {
  const stock = stockOf(p);
  if (stock <= 0) return 0;
  const cap = Math.max(20, (p.min_stock || 0) * 4);
  return Math.min(100, Math.max(8, Math.round((stock / cap) * 100)));
}

// ---------- Cart ----------
// A line of a job keeps its options in `service`; those lines are charged through a work order.
const cart = ref<RegisterLine[]>([]);
const mobileCartOpen = ref(false);
const cartError = ref<string | null>(null);
const customPriceTarget = ref<PosCatalogProduct | null>(null);
const editingCartAddon = ref<PosCartItem | null>(null);
let customLineSeq = 0;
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

const qtyInProductCart = (itemId: string) =>
  cart.value
    .filter((c) => c.inventory_item_id === itemId)
    .reduce((sum, c) => sum + c.qty, 0);

const qtyInCart = (p: PosCatalogProduct) => qtyInProductCart(p.id);

function addCatalogLine(p: PosCatalogProduct, extraPrice = 0, addonNote = '') {
  const basePrice = Number(p.sell_price);
  if (!(basePrice > 0)) {
    emit('notice', 'error', `Harga jual ${p.name} belum diatur di Inventaris.`);
    return;
  }
  const service = isService(p);
  const stock = stockOf(p);
  if (!service && qtyInProductCart(p.id) + 1 > stock) {
    emit('notice', 'error', `Stok ${p.name} di gudang ini tersisa ${stock} ${p.unit}.`);
    return;
  }

  const unitPrice = computeCatalogUnitPrice(basePrice, extraPrice);
  const itemName = formatCatalogLineName(p.name, addonNote);
  cartError.value = null;

  const existing = cart.value.find(
    (c) => c.inventory_item_id === p.id && c.unit_price === unitPrice && c.item_name === itemName,
  );
  if (existing) {
    cart.value = cart.value.map((c) =>
      c.key === existing.key
        ? { ...c, qty: c.qty + 1, max_stock: service ? null : stock }
        : c,
    );
    flash(existing.key);
    return;
  }

  const baseKey = `inv-${p.id}`;
  const key = cart.value.some((c) => c.key === baseKey)
    ? `${baseKey}-${++customLineSeq}`
    : baseKey;

  cart.value = [
    ...cart.value,
    {
      key,
      inventory_item_id: p.id,
      sku: p.sku,
      item_name: itemName,
      unit: p.unit,
      unit_price: unitPrice,
      qty: 1,
      max_stock: service ? null : stock,
      item_type: service ? 'service' : 'product',
      base_name: p.name,
      base_price: basePrice,
      custom_addon: extraPrice,
      addon_note: addonNote.trim() || null,
      allow_custom_price: Boolean(p.allow_custom_price),
    },
  ];
  flash(key);
}

function addProduct(p: PosCatalogProduct) {
  const price = Number(p.sell_price);
  // The price is judged first: a product without one cannot be sold however much is in stock.
  if (!(price > 0)) {
    emit('notice', 'error', `Harga jual ${p.name} belum diatur di Inventaris.`);
    return;
  }
  if (!isService(p) && qtyInProductCart(p.id) + 1 > stockOf(p)) {
    emit('notice', 'error', `Stok ${p.name} di gudang ini tersisa ${stockOf(p)} ${p.unit}.`);
    return;
  }
  if (p.allow_custom_price) {
    customPriceTarget.value = p;
    return;
  }
  if (opensServiceDialog(p)) {
    serviceTarget.value = { product: p, key: null, line: null };
    return;
  }
  addCatalogLine(p, 0, '');
}

// ---------- Jobs with options ----------
const serviceTarget = ref<{ product: PosCatalogProduct; key: string | null; line: ServiceLine | null } | null>(null);
/** The intake form of the order being taken in. */
const intake = ref<{ mode: 'checkout' | 'diagnosis'; lines: ServiceLine[]; total: number; estimate: { min: number; max: number } | null } | null>(null);
const pendingIntake = ref<IntakeForm | null>(null);
/** Set when the catalog changed under the cashier; the cart is priced again once it arrives. */
const stalePrices = ref(false);
let jobSeq = 0;
const requestIds = createRequestIdKeeper(() => crypto.randomUUID());

function confirmService(line: ServiceLine) {
  const target = serviceTarget.value;
  if (!target) return;
  const product = props.products.find((p) => p.id === target.product.id) ?? target.product;
  const key = target.key ?? `job-${++jobSeq}`;
  const priced = serviceCartLine(product, line, props.percentBasis, key);
  cartError.value = null;
  cart.value = target.key ? cart.value.map((c) => (c.key === key ? priced : c)) : [...cart.value, priced];
  flash(key);
  serviceTarget.value = null;
}

/** The job is taken in on its own and waits for a technician; the cart is left as it is. */
function startDiagnosis(line: ServiceLine) {
  const target = serviceTarget.value;
  if (!target) return;
  const range = servicePriceRange(toServiceDefinition(target.product), props.percentBasis);
  const parts = line.parts.reduce((sum, part) => sum + part.qty * part.unit_price, 0);
  intake.value = { mode: 'diagnosis', lines: [line], total: 0, estimate: { min: range.min + parts, max: range.max + parts } };
  serviceTarget.value = null;
}

function editService(item: RegisterLine) {
  const product = props.products.find((p) => p.id === item.inventory_item_id);
  if (!product || !item.service) {
    emit('notice', 'error', `Jasa ${item.item_name} tidak lagi ada di katalog. Hapus baris ini dari keranjang.`);
    return;
  }
  serviceTarget.value = { product, key: item.key, line: item.service };
}

watch(
  () => props.products,
  (products) => {
    if (!stalePrices.value) return;
    stalePrices.value = false;
    cart.value = repriceCart(cart.value, products, props.percentBasis);
  },
);

function confirmCustomPrice(payload: {
  extraPrice: number;
  addonNote: string;
  unitPrice: number;
  itemName: string;
}) {
  if (customPriceTarget.value) {
    addCatalogLine(customPriceTarget.value, payload.extraPrice, payload.addonNote);
    customPriceTarget.value = null;
    return;
  }
  const line = editingCartAddon.value;
  if (line) {
    cart.value = cart.value.map((c) =>
      c.key === line.key
        ? {
            ...c,
            item_name: payload.itemName,
            unit_price: payload.unitPrice,
            custom_addon: payload.extraPrice,
            addon_note: payload.addonNote || null,
          }
        : c,
    );
    flash(line.key);
    editingCartAddon.value = null;
  }
}

function setQty(key: string, qty: number) {
  const line = cart.value.find((c) => c.key === key);
  if (!line) return;
  if (qty > line.qty && line.max_stock !== null) {
    const otherQty = line.inventory_item_id
      ? cart.value
          .filter((c) => c.inventory_item_id === line.inventory_item_id && c.key !== key)
          .reduce((sum, c) => sum + c.qty, 0)
      : 0;
    if (otherQty + qty > line.max_stock) {
      emit('notice', 'error', `Stok ${line.base_name ?? line.item_name} tersisa ${line.max_stock} ${line.unit}.`);
      return;
    }
  }
  cartError.value = null;
  cart.value = qty <= 0 ? cart.value.filter((c) => c.key !== key) : cart.value.map((c) => (c.key === key ? { ...c, qty } : c));
  flash(key);
}

const totals = computed(() => posTotals(cart.value));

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
  if (e.key === 'Escape' && mobileCartOpen.value && !paying.value && !customPriceTarget.value && !editingCartAddon.value && !serviceTarget.value && !intake.value) {
    mobileCartOpen.value = false;
    return;
  }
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
  cartError.value = null;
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
    cartError.value = blocked;
    emit('notice', 'error', blocked);
    return;
  }
  cartError.value = null;
  lowStockAlerts.value = [];
  paymentMethod.value = method;

  // A cart with a job in it is charged through a work order, which needs who brought the unit in.
  if (isWorkOrderCart(cart.value)) {
    const blocker = workOrderBlocker(cart.value);
    if (blocker) {
      cartError.value = blocker;
      emit('notice', 'error', blocker);
      return;
    }
    intake.value = { mode: 'checkout', lines: [], total: totals.value.totalAmount, estimate: null };
    return;
  }
  paying.value = true;
}

function closeIntake() {
  intake.value = null;
  pendingIntake.value = null;
}

/** The unit is taken in: a job that costs nothing is closed at once, the rest moves on to payment. */
function submitIntake(form: IntakeForm) {
  pendingIntake.value = form;
  if (intake.value?.mode === 'checkout' && totals.value.totalAmount > 0) {
    intake.value = null;
    paying.value = true;
    return;
  }
  // The form stays up, disabled, until the order is saved: it still says which mode this is.
  saleMut.mutate({ paid: 0 });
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

type Booked = { sale: PosSaleRow | null; low_stock_alerts: Array<{ name: string; sku: string; qty: number }>; work_order?: WorkOrderRow };

const saleMut = useMutation({
  mutationFn: ({ paid: paidAmount, qrisPaymentId }: { paid: number; qrisPaymentId?: string }): Promise<Booked> => {
    // A cart with a job, or a job waiting for diagnosis, goes on a work order.
    if (pendingIntake.value) {
      const diagnosis = intake.value?.mode === 'diagnosis';
      const items = diagnosis ? { lines: intake.value!.lines, parts: [] } : workOrderItems(cart.value);
      // One request id per submission, so a retry is not booked twice.
      const submission = JSON.stringify([paymentMethod.value, items, pendingIntake.value]);
      return erpApi.finance.createWorkOrder({
        request_id: requestIds.idFor(submission),
        status: diagnosis ? 'pending_diagnosis' : 'in_progress',
        ...intakePayload(pendingIntake.value),
        ...items,
        // A job that comes to nothing is closed without a payment.
        checkout:
          diagnosis || totals.value.totalAmount === 0
            ? undefined
            : {
                account_id: accountId.value ?? '',
                payment_method: paymentMethod.value,
                paid_amount: paidAmount,
                warehouse_id: props.warehouseId,
                expected_total: totals.value.totalAmount,
                qris_payment_id: qrisPaymentId ?? null,
              },
      }) as Promise<Booked>;
    }
    return erpApi.finance.createPosSale({
      warehouse_id: props.warehouseId,
      account_id: accountId.value ?? '',
      payment_method: paymentMethod.value,
      paid_amount: paidAmount,
      qris_payment_id: qrisPaymentId ?? null,
      items: cart.value.map((c) => ({
        inventory_item_id: c.inventory_item_id,
        sku: c.sku,
        item_name: c.item_name,
        unit: c.unit,
        qty: c.qty,
        unit_price: c.unit_price,
      })),
    }) as Promise<Booked>;
  },
  onSuccess: (res) => {
    const sale = res.sale;
    lowStockAlerts.value = res.low_stock_alerts ?? [];
    cartError.value = null;
    const diagnosis = intake.value?.mode === 'diagnosis';
    const order = res.work_order;
    cart.value = diagnosis ? cart.value : [];
    intake.value = null;
    pendingIntake.value = null;
    requestIds.reset();
    paying.value = false;
    mobileCartOpen.value = false;
    void qc.invalidateQueries({ queryKey: ['finance'] });
    void qc.invalidateQueries({ queryKey: ['work-orders'] });
    if (order) {
      const estimate =
        diagnosis && Number(order.estimate_min) !== Number(order.estimate_max)
          ? ` Perkiraan ${formatRupiah(order.estimate_min)} sampai ${formatRupiah(order.estimate_max)}.`
          : '';
      emit('notice', 'success', `Work order ${order.wo_number} tersimpan.${estimate}`);
    }
    if (sale) emit('paid', sale, lowStockAlerts.value);
  },
  onError: (err: unknown) => {
    paying.value = false;
    const conflict = err instanceof ApiError ? priceConflict(err.details) : null;
    if (conflict) {
      // The catalog moved on: the cashier sees the new prices before paying again.
      stalePrices.value = true;
      pendingIntake.value = null;
      intake.value = null;
      emit('notice', 'error', `Harga berubah sejak dihitung, katalog sekarang ${formatRupiah(conflict.actual)}. Katalog dimuat ulang, periksa keranjang lalu bayar lagi.`);
      emit('retry');
      return;
    }
    if (pendingIntake.value) {
      // The order was not taken in, so the form is shown again rather than reused.
      pendingIntake.value = null;
      intake.value = null;
    }
    emit('notice', 'error', err instanceof Error ? err.message : 'Gagal menyimpan penjualan.');
  },
});

// ---------- Emptying the cart takes a second tap, so one stray tap cannot wipe a sale ----------
const confirmClear = ref(false);
let clearTimer: ReturnType<typeof setTimeout> | null = null;

function requestClear() {
  if (confirmClear.value) {
    cartError.value = null;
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
    cartError.value = null;
    cart.value = [];
    mobileCartOpen.value = false;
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
  <div class="grid min-h-0 grid-cols-1 gap-3 sm:gap-4 lg:grid-cols-12">
    <!-- Products -->
    <section class="flex min-h-0 flex-col lg:col-span-7" aria-label="Produk">
      <div class="flex items-center gap-2 sm:block">
        <div class="relative min-w-0 flex-1">
          <Search class="pointer-events-none absolute left-3.5 top-1/2 h-4 w-4 -translate-y-1/2 text-text-muted sm:left-4 sm:h-5 sm:w-5" aria-hidden="true" />
          <input
            v-model="search"
            type="search"
            placeholder="Cari produk / SKU"
            aria-label="Cari produk atau scan barcode"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface pl-10 pr-10 text-sm text-text-primary placeholder:text-text-muted focus:border-accent sm:h-14 sm:pl-12 sm:pr-12 sm:text-base"
            @keydown.enter.prevent="submitSearch"
          />
          <button
            v-if="search"
            type="button"
            class="absolute right-1.5 top-1/2 flex h-9 w-9 -translate-y-1/2 items-center justify-center rounded-md text-text-muted hover:bg-surface-subtle hover:text-text-primary sm:right-2 sm:h-10 sm:w-10"
            aria-label="Hapus pencarian"
            @click="search = ''"
          >
            <X class="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
        <div
          class="flex shrink-0 items-center gap-1.5 sm:mt-3 sm:grid sm:gap-2"
          :class="canManageCatalog ? 'sm:grid-cols-3' : 'sm:grid-cols-2'"
        >
          <button
            type="button"
            aria-label="Scan barcode"
            title="Scan barcode"
            class="flex h-11 w-11 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface text-sm font-semibold text-text-primary hover:border-accent sm:h-auto sm:min-h-12 sm:w-auto sm:px-3"
            @click="emit('scan')"
          >
            <Camera class="h-5 w-5 shrink-0 text-accent" aria-hidden="true" />
            <span class="hidden sm:inline">Scan barcode</span>
          </button>
          <button
            type="button"
            aria-label="Item manual"
            title="Item manual"
            class="flex h-11 w-11 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface text-sm font-semibold text-text-primary hover:border-accent disabled:cursor-not-allowed disabled:opacity-50 sm:h-auto sm:min-h-12 sm:w-auto sm:px-3"
            :disabled="!canCreate"
            @click="emit('manual')"
          >
            <Pencil class="h-5 w-5 shrink-0 text-accent" aria-hidden="true" />
            <span class="hidden sm:inline">Item manual</span>
          </button>
          <button
            v-if="canManageCatalog"
            type="button"
            aria-label="Kelola Katalog"
            title="Kelola Katalog"
            class="flex h-11 w-11 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface text-sm font-semibold text-text-primary hover:border-accent sm:h-auto sm:min-h-12 sm:w-auto sm:px-3"
            @click="emit('manage-catalog')"
          >
            <SlidersHorizontal class="h-5 w-5 shrink-0 text-accent" aria-hidden="true" />
            <span class="hidden sm:inline">Kelola Katalog</span>
          </button>
        </div>
      </div>

      <div
        v-if="hasServices && !loading && !loadError"
        class="mt-2.5 flex flex-wrap items-center gap-1.5"
        role="group"
        aria-label="Filter jenis katalog"
      >
        <button
          v-for="filterOpt in [
            { id: 'all', label: 'Semua' },
            { id: 'service', label: 'Jasa' },
            { id: 'product', label: 'Produk' },
          ]"
          :key="filterOpt.id"
          type="button"
          class="min-h-11 rounded-full border px-3.5 text-xs font-semibold transition-colors sm:min-h-10"
          :class="
            typeFilter === filterOpt.id
              ? 'border-accent bg-accent text-on-accent'
              : 'border-border-strong bg-surface text-text-secondary hover:border-accent hover:text-text-primary'
          "
          @click="typeFilter = filterOpt.id as 'all' | 'service' | 'product'"
        >
          {{ filterOpt.label }}
        </button>
      </div>

      <ErrorState v-if="loadError" :message="loadError" @retry="emit('retry')" />
      <div v-else-if="loading" class="mt-3 grid grid-cols-2 gap-2 sm:mt-4 sm:grid-cols-3 sm:gap-3 lg:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
        <div v-for="n in 8" :key="n" class="ep-shimmer h-28 rounded-xl border border-border sm:h-36" />
      </div>
      <p v-else-if="visibleProducts.length === 0" class="mt-6 rounded-xl border border-dashed border-border p-8 text-center text-sm text-text-secondary">
        Tidak ada produk atau jasa yang cocok. {{ canManageCatalog ? 'Tekan Kelola Katalog untuk menambahkan.' : 'Tambahkan produk di modul Inventaris.' }}
      </p>
      <div v-else class="mt-3 grid min-h-0 flex-1 grid-cols-2 content-start gap-2 overflow-y-auto pb-20 sm:mt-4 sm:grid-cols-3 sm:gap-3 lg:grid-cols-2 lg:pb-4 xl:grid-cols-3 2xl:grid-cols-4">
        <button
          v-for="p in displayedProducts"
          :key="p.id"
          type="button"
          :data-pos-item-type="isService(p) ? 'service' : 'product'"
          :disabled="!canCreate || (!isService(p) && stockOf(p) <= 0)"
          class="flex min-h-[108px] flex-col justify-between rounded-xl border p-2.5 text-left transition-colors disabled:cursor-not-allowed sm:min-h-36 sm:p-4"
          :class="[
            !isService(p) && stockOf(p) <= 0
              ? 'border-border bg-surface-subtle opacity-50'
              : 'border-border bg-surface hover:border-accent active:bg-accent-soft',
            flashKey === `inv-${p.id}` || flashKey?.startsWith(`inv-${p.id}-`) ? 'ring-4 ring-accent' : '',
          ]"
          @click="addProduct(p)"
        >
          <div class="flex w-full items-start justify-between gap-1.5 sm:gap-2">
            <span data-pos-tile-name class="min-w-0 flex-1 break-words text-sm font-semibold leading-snug text-text-primary sm:text-base">{{ p.name }}</span>
            <span
              v-if="qtyInCart(p) > 0"
              data-pos-tile-qty
              class="flex h-6 min-w-6 shrink-0 items-center justify-center rounded-full bg-accent px-1.5 text-xs font-bold tabular-nums text-on-accent sm:h-7 sm:min-w-7 sm:px-2"
            >
              {{ qtyInCart(p) }}
            </span>
          </div>
          <div class="mt-2 w-full sm:mt-3">
            <span class="block font-mono text-base font-bold tabular-nums text-text-primary sm:text-xl">{{ formatRupiah(p.sell_price) }}</span>
            <div v-if="isService(p)" class="mt-0.5 flex flex-wrap items-center justify-between gap-1 sm:mt-1">
              <span class="min-w-0 truncate text-[11px] text-text-secondary sm:text-sm">per {{ p.unit }}</span>
              <div class="flex shrink-0 items-center gap-1">
                <span
                  v-if="p.allow_custom_price"
                  class="rounded-md bg-warning-soft px-1.5 py-0.5 text-[10px] font-semibold text-warning sm:text-[11px]"
                >
                  + Custom
                </span>
                <span
                  data-pos-tile-stock
                  class="inline-flex items-center gap-1 rounded-md bg-accent-soft px-1.5 py-0.5 text-[11px] font-semibold text-accent sm:px-2 sm:text-xs"
                >
                  <Wrench class="h-3 w-3" aria-hidden="true" />
                  Jasa
                </span>
              </div>
            </div>
            <template v-else>
              <div class="mt-0.5 flex items-center justify-between gap-1.5 sm:mt-1 sm:gap-2">
                <span class="min-w-0 truncate text-[11px] text-text-secondary sm:text-sm">per {{ p.unit }}</span>
                <div class="flex shrink-0 items-center gap-1">
                  <span
                    v-if="p.allow_custom_price"
                    class="rounded-md bg-warning-soft px-1.5 py-0.5 text-[10px] font-semibold text-warning sm:text-[11px]"
                  >
                    + Custom
                  </span>
                  <span
                    data-pos-tile-stock
                    class="shrink-0 rounded-md px-1.5 py-0.5 text-[11px] font-semibold tabular-nums sm:px-2 sm:text-xs"
                    :class="stockOf(p) <= 10 ? 'bg-warning-soft text-warning' : 'bg-surface-subtle text-text-secondary'"
                  >
                    {{ stockOf(p) <= 0 ? 'Habis' : `Stok ${stockOf(p)}` }}
                  </span>
                </div>
              </div>
              <div data-pos-stock-bar class="mt-2 h-1 w-full overflow-hidden rounded-full bg-surface-subtle" aria-hidden="true">
                <div
                  class="h-full rounded-full transition-[width]"
                  :class="stockOf(p) <= 0 ? 'bg-transparent' : stockOf(p) <= Math.max(10, p.min_stock || 0) ? 'bg-warning' : 'bg-accent'"
                  :style="{ width: `${stockPercent(p)}%` }"
                />
              </div>
            </template>
          </div>
        </button>
        <div v-if="remainingProducts > 0" class="col-span-full flex justify-center pt-2">
          <button
            type="button"
            data-pos-load-more
            class="inline-flex min-h-11 items-center justify-center rounded-xl border border-border-strong bg-surface px-5 text-sm font-semibold text-text-primary hover:border-accent hover:bg-surface-subtle"
            @click="tileLimit += TILE_PAGE_SIZE"
          >
            Tampilkan lainnya ({{ remainingProducts }} tersisa)
          </button>
        </div>
      </div>
    </section>

    <!-- Mobile / Tablet compact floating Cart Bar (< 1024px) -->
    <div class="fixed inset-x-3 bottom-[84px] z-30 lg:hidden">
      <button
        type="button"
        data-pos-mobile-cart-bar
        :aria-expanded="mobileCartOpen"
        class="flex min-h-[52px] w-full items-center justify-between gap-3 rounded-xl border px-3.5 py-2.5 text-left transition-colors active:scale-[0.99]"
        :class="cart.length > 0 ? 'border-accent bg-accent text-on-accent shadow-lg' : 'border-border-strong bg-surface text-text-secondary shadow-md'"
        @click="mobileCartOpen = true"
      >
        <span class="flex min-w-0 items-center gap-2.5">
          <ShoppingBag class="h-5 w-5 shrink-0" :class="cart.length > 0 ? 'text-on-accent' : 'text-text-muted'" aria-hidden="true" />
          <span class="truncate text-sm font-semibold">
            {{ cart.length === 0 ? 'Keranjang kosong' : `${totals.itemCount} item di keranjang` }}
          </span>
        </span>
        <span class="flex shrink-0 items-center gap-1.5">
          <span class="font-mono text-base font-bold tabular-nums">{{ formatRupiah(totals.totalAmount) }}</span>
          <ChevronUp class="h-4 w-4 shrink-0" aria-hidden="true" />
        </span>
      </button>
    </div>

    <!-- Mobile / Tablet Cart backdrop -->
    <div
      v-if="mobileCartOpen"
      class="fixed inset-0 z-[45] bg-black/55 lg:hidden"
      aria-hidden="true"
      @click="mobileCartOpen = false"
    />

    <!-- Cart (bottom sheet on < 1024px, right sticky panel on desktop >= 1024px) -->
    <section
      aria-label="Keranjang"
      class="min-h-0 flex-col border border-border bg-surface lg:sticky lg:top-20 lg:col-span-5 lg:max-h-[calc(100dvh-6.5rem)] lg:self-start lg:rounded-xl lg:shadow-none"
      :class="mobileCartOpen ? 'fixed inset-x-0 bottom-0 z-[46] flex max-h-[86dvh] rounded-t-2xl border-b-0 shadow-2xl lg:static lg:z-auto' : 'hidden rounded-xl lg:flex'"
    >
      <header class="flex items-center justify-between gap-2 border-b border-border px-4 py-2.5 sm:py-3">
        <h2 class="flex items-center gap-2 text-base font-semibold text-text-primary">
          <ShoppingBag class="h-5 w-5 text-accent" aria-hidden="true" />
          Keranjang
          <span class="rounded-md bg-surface-subtle px-2 py-0.5 text-sm tabular-nums text-text-secondary">{{ totals.itemCount }}</span>
        </h2>
        <div class="flex shrink-0 items-center gap-1">
          <button
            v-if="cart.length > 0"
            type="button"
            class="min-h-11 rounded-lg px-2.5 text-xs font-semibold sm:px-3 sm:text-sm"
            :class="confirmClear ? 'bg-danger-soft text-danger' : 'text-text-secondary hover:bg-surface-subtle hover:text-danger'"
            @click="requestClear"
          >
            <template v-if="confirmClear">
              <span class="sm:hidden">Konfirmasi?</span>
              <span class="hidden sm:inline">Tekan lagi untuk kosongkan</span>
            </template>
            <span v-else>Kosongkan</span>
          </button>
          <button
            type="button"
            class="flex h-11 w-11 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary lg:hidden"
            aria-label="Tutup keranjang"
            @click="mobileCartOpen = false"
          >
            <ChevronDown class="h-5 w-5" aria-hidden="true" />
          </button>
        </div>
      </header>

      <div v-if="cart.length === 0" class="flex flex-1 flex-col items-center justify-center gap-1 px-6 py-8 text-center lg:min-h-[340px]">
        <ShoppingBag class="h-10 w-10 text-text-muted" aria-hidden="true" />
        <p class="mt-2 text-base font-semibold text-text-primary">Keranjang kosong</p>
        <p class="text-sm text-text-secondary">Tekan produk untuk menambahkannya.</p>
      </div>
      <ul v-else class="min-h-0 flex-1 divide-y divide-border overflow-y-auto">
        <li
          v-for="item in cart"
          :key="item.key"
          data-pos-cart-row
          :data-pos-service-line="item.service ? '' : undefined"
          class="flex flex-col gap-2 px-4 py-3 transition-colors"
          :class="flashKey === item.key ? 'bg-accent-soft' : ''"
        >
          <div class="flex items-start justify-between gap-2">
            <div class="min-w-0 flex-1">
              <p data-pos-cart-name class="break-words text-sm font-medium leading-snug text-text-primary sm:text-base">{{ item.item_name }}</p>
              <p data-pos-cart-unit class="mt-0.5 text-xs tabular-nums text-text-secondary sm:text-sm">{{ formatRupiah(item.unit_price) }} / {{ item.unit }}</p>
              <p v-if="item.custom_addon && item.custom_addon > 0" class="mt-0.5 text-[11px] tabular-nums text-text-muted">
                Patokan {{ formatRupiah(item.base_price ?? 0) }} + {{ formatRupiah(item.custom_addon) }}
              </p>
              <p v-if="item.service?.summary" data-pos-cart-options class="mt-0.5 text-[11px] leading-snug text-text-secondary">
                {{ item.service.summary }}
              </p>
              <p v-if="item.service?.error" class="mt-0.5 text-[11px] font-semibold text-danger" role="alert">{{ item.service.error }}</p>
            </div>
            <div class="flex shrink-0 items-center gap-0.5">
              <button
                v-if="item.service"
                type="button"
                class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-muted hover:bg-accent-soft hover:text-accent"
                :aria-label="`Ubah opsi ${item.item_name}`"
                @click="editService(item)"
              >
                <Pencil class="h-4 w-4" aria-hidden="true" />
              </button>
              <button
                v-if="item.allow_custom_price"
                type="button"
                class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-muted hover:bg-accent-soft hover:text-accent"
                :aria-label="`Ubah harga tambahan ${item.item_name}`"
                @click="editingCartAddon = item"
              >
                <Pencil class="h-4 w-4" aria-hidden="true" />
              </button>
              <button type="button" class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-muted hover:bg-danger-soft hover:text-danger" :aria-label="`Hapus ${item.item_name}`" @click="setQty(item.key, 0)">
                <Trash2 class="h-5 w-5" aria-hidden="true" />
              </button>
            </div>
          </div>
          <div class="flex items-center justify-between gap-3">
            <div v-if="!item.service" class="flex shrink-0 items-center gap-1" role="group" :aria-label="`Jumlah ${item.item_name}`">
              <button type="button" class="flex h-11 w-11 items-center justify-center rounded-lg border border-border-strong text-text-primary hover:border-accent" :aria-label="`Kurangi ${item.item_name}`" @click="setQty(item.key, item.qty - 1)">
                <Minus class="h-5 w-5" aria-hidden="true" />
              </button>
              <span class="w-9 text-center text-base font-bold tabular-nums text-text-primary">{{ item.qty }}</span>
              <button type="button" class="flex h-11 w-11 items-center justify-center rounded-lg border border-border-strong text-text-primary hover:border-accent" :aria-label="`Tambah ${item.item_name}`" @click="setQty(item.key, item.qty + 1)">
                <Plus class="h-5 w-5" aria-hidden="true" />
              </button>
            </div>
            <p v-else class="text-xs text-text-secondary">
              Satu jasa<template v-if="item.service?.parts.length">, {{ item.service.parts.length }} sparepart</template><template v-if="item.service?.customer_supplied_part">, sparepart dari customer</template>
            </p>
            <p data-pos-cart-subtotal class="min-w-0 truncate text-right font-mono text-base font-semibold tabular-nums text-text-primary">{{ formatRupiah(item.unit_price * item.qty) }}</p>
          </div>
        </li>
      </ul>

      <div class="space-y-2.5 border-t border-border p-3.5 sm:space-y-3 sm:p-4">
        <p v-if="cartError" role="alert" class="rounded-lg bg-danger-soft px-3 py-2 text-xs font-semibold text-danger">{{ cartError }}</p>
        <div class="flex items-baseline justify-between">
          <span class="text-sm text-text-secondary sm:text-base">Total</span>
          <span class="font-mono text-2xl font-bold tabular-nums text-text-primary sm:text-3xl">{{ formatRupiah(totals.totalAmount) }}</span>
        </div>
        <div class="grid grid-cols-2 gap-2">
          <button
            v-for="method in PAYMENT_METHODS"
            :key="method.id"
            type="button"
            :disabled="cart.length === 0 || !canCreate"
            class="flex min-h-12 items-center justify-center gap-2 rounded-xl border border-border-strong bg-surface px-3 text-sm font-semibold text-text-primary hover:border-accent disabled:cursor-not-allowed disabled:opacity-50 sm:min-h-14 sm:text-base"
            @click="openPayment(method.id)"
          >
            <component :is="method.icon" class="h-5 w-5 text-accent" aria-hidden="true" />
            {{ method.label }}
          </button>
        </div>
      </div>
    </section>

    <PosServiceDialog
      v-if="serviceTarget"
      :key="`${serviceTarget.product.id}-${serviceTarget.key ?? 'new'}`"
      :product="serviceTarget.product"
      :basis="percentBasis"
      :parts="products"
      :initial="serviceTarget.line"
      :mode="serviceTarget.key ? 'edit' : 'add'"
      @close="serviceTarget = null"
      @confirm="confirmService"
      @diagnosis="startDiagnosis"
    />

    <PosIntakeDialog
      v-if="intake"
      :mode="intake.mode"
      :total="intake.total"
      :estimate="intake.estimate"
      :busy="saleMut.isPending.value"
      @close="closeIntake"
      @submit="submitIntake"
    />

    <PosCustomPriceDialog
      v-if="customPriceTarget"
      :name="customPriceTarget.name"
      :base-price="Number(customPriceTarget.sell_price)"
      :unit="customPriceTarget.unit"
      mode="add"
      @close="customPriceTarget = null"
      @confirm="confirmCustomPrice"
    />

    <PosCustomPriceDialog
      v-else-if="editingCartAddon"
      :name="editingCartAddon.base_name ?? editingCartAddon.item_name"
      :base-price="editingCartAddon.base_price ?? editingCartAddon.unit_price"
      :unit="editingCartAddon.unit"
      :initial-addon="editingCartAddon.custom_addon ?? 0"
      :initial-note="editingCartAddon.addon_note ?? ''"
      mode="edit"
      @close="editingCartAddon = null"
      @confirm="confirmCustomPrice"
    />

    <PosPaymentDialog
      v-if="paying"
      :cart="cart"
      :total="totals.totalAmount"
      :method="paymentMethod"
      :submitting="saleMut.isPending.value"
      :block-reason="null"
      :low-stock-alerts="lowStockAlerts"
      @close="paying = false"
      @confirm="(paid, qrisPaymentId) => saleMut.mutate({ paid, qrisPaymentId })"
    />
  </div>
</template>
