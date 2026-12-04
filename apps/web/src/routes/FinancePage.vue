<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import {
  AlertTriangle,
  Banknote,
  Barcode,
  Camera,
  CheckCircle2,
  Download,
  Minus,
  Plus,
  Printer,
  QrCode,
  Receipt,
  Search,
  ShoppingCart,
  Smartphone,
  Store,
  Trash2,
  TrendingUp,
  Undo2,
  Wallet,
  X,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId, watch } from 'vue';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  erpApi,
  type FinanceAccount,
  type MeResponse,
  type PosCatalogProduct,
  type PosDiscountType,
  type PosPaymentMethod,
  type PosSaleRow,
} from '../lib/api.ts';
import { formatDateTimeId, formatRupiah, parseBigIntSafe } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import { useErpRealtime } from '../lib/realtime.ts';

type PosTab = 'pos' | 'reports';

interface CartItem {
  key: string;
  inventory_item_id: string | null;
  sku: string | null;
  item_name: string;
  unit: string;
  unit_price: number;
  qty: number;
  max_stock: number | null;
}

const PAYMENT_OPTIONS: Array<{
  id: PosPaymentMethod;
  label: string;
  preferredTypes: FinanceAccount['type'][];
  icon: typeof Banknote;
}> = [
  { id: 'cash', label: 'Tunai', preferredTypes: ['cash'], icon: Banknote },
  { id: 'qris', label: 'QRIS', preferredTypes: ['qris', 'ewallet', 'bank'], icon: QrCode },
  { id: 'transfer', label: 'Transfer', preferredTypes: ['bank'], icon: Wallet },
  { id: 'ewallet', label: 'E-Wallet', preferredTypes: ['ewallet', 'qris'], icon: Smartphone },
];

function paymentMethodLabel(method: PosPaymentMethod): string {
  switch (method) {
    case 'cash':
      return 'Tunai';
    case 'qris':
      return 'QRIS';
    case 'transfer':
      return 'Transfer Bank';
    case 'ewallet':
      return 'E-Wallet';
  }
}

function defaultAccountForMethod(
  accounts: FinanceAccount[],
  method: PosPaymentMethod,
): string {
  if (accounts.length === 0) return '';
  const spec = PAYMENT_OPTIONS.find((o) => o.id === method);
  if (spec) {
    for (const accType of spec.preferredTypes) {
      const hit = accounts.find((a) => a.is_active && a.type === accType);
      if (hit) return hit.id;
    }
  }
  return accounts.find((a) => a.is_active)?.id ?? accounts[0]!.id;
}

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const canView = computed(() => hasPermission(me.value.permissions, 'finance', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'finance', 'create'));
const canApprove = computed(() => hasPermission(me.value.permissions, 'finance', 'approve'));

const scannerTitleId = useId();
const receiptTitleId = useId();

const tab = ref<PosTab>('pos');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);

// Catalog & POS checkout state
const selectedWarehouseId = ref('');
const searchQuery = ref('');
const scannerOpen = ref(false);
const manualDrawerOpen = ref(false);
const manualName = ref('');
const manualPrice = ref('');
const manualUnit = ref('pcs');
const manualQty = ref('1');

const cart = ref<CartItem[]>([]);
const customerName = ref('');
const saleNote = ref('');
const discountType = ref<PosDiscountType>('none');
const discountInput = ref('');
const taxPercent = ref(0);
const paymentMethod = ref<PosPaymentMethod>('cash');
const accountId = ref('');
const cashPaidInput = ref('');

// Receipt & Void modals
const activeReceipt = ref<PosSaleRow | null>(null);
const pdfLoading = ref(false);
const statusFilter = ref('');
const methodFilter = ref('');
const historySearch = ref('');
const voidTarget = ref<PosSaleRow | null>(null);
const voidReason = ref('');

// Scanner modal refs & state
const scannerDialogRef = ref<HTMLDivElement | null>(null);
const scannerInputRef = ref<HTMLInputElement | null>(null);
const videoRef = ref<HTMLVideoElement | null>(null);
let streamRef: MediaStream | null = null;
const scannerErrorMsg = ref<string | null>(null);
const manualCode = ref('');
const nativeSupport = ref(true);

const receiptDialogRef = ref<HTMLDivElement | null>(null);
const voidDialogRef = ref<HTMLDivElement | null>(null);

const catalogQuery = useQuery({
  queryKey: ['finance', 'pos', 'catalog'],
  queryFn: erpApi.finance.posCatalog,
  enabled: canView,
});

const salesQuery = useQuery({
  queryKey: computed(() => ['finance', 'pos', 'sales', statusFilter.value, methodFilter.value]),
  queryFn: () =>
    erpApi.finance.posSales({
      status: statusFilter.value || undefined,
      payment_method: methodFilter.value || undefined,
    }),
  enabled: canView,
});

useErpRealtime({
  feed: 'erp:finance',
  enabled: canView,
  queryKeysToInvalidate: [['finance'], ['inventory'], ['me']],
});

const warehouses = computed(() => catalogQuery.data.value?.warehouses ?? []);
const activeWarehouseId = computed(
  () =>
    selectedWarehouseId.value ||
    catalogQuery.data.value?.default_warehouse_id ||
    warehouses.value[0]?.id ||
    '',
);
const accounts = computed(() => catalogQuery.data.value?.accounts ?? []);
const products = computed(() => catalogQuery.data.value?.products ?? []);

watch(
  [accounts, accountId, paymentMethod],
  ([accs, accId, method]) => {
    if (accs.length > 0 && !accId) {
      accountId.value = defaultAccountForMethod(accs, method);
    }
  },
  { immediate: true },
);

function stopScannerStream() {
  if (streamRef) {
    for (const t of streamRef.getTracks()) t.stop();
    streamRef = null;
  }
  if (videoRef.value) {
    videoRef.value.srcObject = null;
  }
}

// Barcode scanner camera lifecycle + Escape key + focus restoration
watch(
  scannerOpen,
  (isOpen, _prev, onCleanup) => {
    if (!isOpen) {
      stopScannerStream();
      return;
    }

    const previousFocus = document.activeElement as HTMLElement | null;
    let cancelled = false;
    let timerId: number | null = null;
    scannerErrorMsg.value = null;
    manualCode.value = '';
    nativeSupport.value = true;

    const focusTimer = window.setTimeout(() => {
      (scannerInputRef.value ?? scannerDialogRef.value)?.focus();
    }, 20);

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        scannerOpen.value = false;
      }
    };
    window.addEventListener('keydown', onKeyDown);

    const BarcodeDetectorCtor = (
      window as unknown as {
        BarcodeDetector?: new (opts?: { formats?: string[] }) => {
          detect: (src: HTMLVideoElement) => Promise<Array<{ rawValue?: string }>>;
        };
      }
    ).BarcodeDetector;

    async function start() {
      if (!BarcodeDetectorCtor) {
        nativeSupport.value = false;
        return;
      }
      if (!navigator.mediaDevices?.getUserMedia) {
        scannerErrorMsg.value =
          'Kamera browser tidak tersedia. Masukkan kode barcode secara manual.';
        return;
      }
      try {
        const stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: 'environment' },
          audio: false,
        });
        if (cancelled) {
          for (const t of stream.getTracks()) t.stop();
          return;
        }
        streamRef = stream;
        if (videoRef.value) {
          videoRef.value.srcObject = stream;
          await videoRef.value.play().catch(() => null);
        }
        const detector = new BarcodeDetectorCtor({
          formats: ['ean_13', 'ean_8', 'code_128', 'code_39', 'qr_code', 'upc_a', 'upc_e'],
        });

        const loop = async () => {
          if (cancelled || !videoRef.value) return;
          try {
            if (videoRef.value.readyState >= 2) {
              const hits = await detector.detect(videoRef.value);
              const val = hits[0]?.rawValue?.trim();
              if (val) {
                handleBarcodeOrSearchSubmit(val);
                scannerOpen.value = false;
                return;
              }
            }
          } catch {
            // Abaikan frame yang gagal didekode
          }
          timerId = window.setTimeout(() => void loop(), 260);
        };
        timerId = window.setTimeout(() => void loop(), 300);
      } catch (err) {
        if (!cancelled) {
          scannerErrorMsg.value =
            err instanceof Error
              ? `Kamera tidak dapat dibuka (${err.message}).`
              : 'Kamera gagal diakses.';
        }
      }
    }

    void start();
    onCleanup(() => {
      cancelled = true;
      window.clearTimeout(focusTimer);
      window.removeEventListener('keydown', onKeyDown);
      if (timerId !== null) window.clearTimeout(timerId);
      stopScannerStream();
      if (previousFocus?.isConnected) previousFocus.focus();
    });
  },
  { flush: 'post' },
);

// Receipt modal Escape key + focus restoration
watch(
  activeReceipt,
  (sale, _prev, onCleanup) => {
    if (!sale) return;
    const previousFocus = document.activeElement as HTMLElement | null;
    const timer = window.setTimeout(() => receiptDialogRef.value?.focus(), 20);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        activeReceipt.value = null;
      }
    };
    window.addEventListener('keydown', onKeyDown);
    onCleanup(() => {
      window.clearTimeout(timer);
      window.removeEventListener('keydown', onKeyDown);
      if (previousFocus?.isConnected) previousFocus.focus();
    });
  },
  { flush: 'post' },
);

// Void modal Escape key + focus restoration
watch(
  voidTarget,
  (target, _prev, onCleanup) => {
    if (!target) return;
    const previousFocus = document.activeElement as HTMLElement | null;
    const timer = window.setTimeout(() => voidDialogRef.value?.focus(), 20);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !voidSaleMut.isPending.value) {
        e.preventDefault();
        voidTarget.value = null;
      }
    };
    window.addEventListener('keydown', onKeyDown);
    onCleanup(() => {
      window.clearTimeout(timer);
      window.removeEventListener('keydown', onKeyDown);
      if (previousFocus?.isConnected) previousFocus.focus();
    });
  },
  { flush: 'post' },
);

let printFallbackTimer: number | null = null;
let afterPrintCleanup: (() => void) | null = null;

function handlePrintReceipt() {
  document.body.classList.add('ep-printing-receipt');
  const cleanup = () => {
    document.body.classList.remove('ep-printing-receipt');
    window.removeEventListener('afterprint', cleanup);
    if (printFallbackTimer !== null) {
      window.clearTimeout(printFallbackTimer);
      printFallbackTimer = null;
    }
    afterPrintCleanup = null;
  };
  afterPrintCleanup = cleanup;
  window.addEventListener('afterprint', cleanup);
  window.print();
  printFallbackTimer = window.setTimeout(cleanup, 1500);
}

onUnmounted(() => {
  stopScannerStream();
  afterPrintCleanup?.();
});

async function invalidatePos() {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['finance'] }),
    queryClient.invalidateQueries({ queryKey: ['inventory'] }),
    queryClient.invalidateQueries({ queryKey: ['me'] }),
  ]);
}

const createSaleMut = useMutation({
  mutationFn: erpApi.finance.createPosSale,
  onSuccess: async (res) => {
    await invalidatePos();
    cart.value = [];
    customerName.value = '';
    saleNote.value = '';
    discountType.value = 'none';
    discountInput.value = '';
    taxPercent.value = 0;
    cashPaidInput.value = '';
    activeReceipt.value = res.sale;
    const alertInfo =
      res.low_stock_alerts.length > 0
        ? ` Peringatan stok menipis: ${res.low_stock_alerts.map((a) => `${a.name} (${a.qty})`).join(', ')}.`
        : '';
    feedback.value = {
      kind: 'success',
      text: `Transaksi ${res.sale.sale_number} berhasil dicatat.${alertInfo}`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const voidSaleMut = useMutation({
  mutationFn: ({ id, reason }: { id: string; reason: string }) =>
    erpApi.finance.voidPosSale(id, reason),
  onSuccess: async (res) => {
    await invalidatePos();
    voidTarget.value = null;
    voidReason.value = '';
    feedback.value = {
      kind: 'success',
      text: `Transaksi ${res.sale.sale_number} berhasil dibatalkan (void) dan stok/kas telah dikembalikan.`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

function productStock(product: PosCatalogProduct): number {
  if (!activeWarehouseId.value) return product.total_stock;
  return product.stocks_by_warehouse[activeWarehouseId.value] ?? 0;
}

function addCatalogProduct(product: PosCatalogProduct) {
  const avail = productStock(product);
  if (avail <= 0) {
    feedback.value = { kind: 'error', text: `Stok ${product.name} di gudang terpilih habis.` };
    return;
  }
  const unitPrice = Number(product.sell_price);
  if (!Number.isFinite(unitPrice) || unitPrice <= 0) {
    feedback.value = {
      kind: 'error',
      text: `Harga jual ${product.name} belum diatur (> Rp 0) di Inventaris.`,
    };
    return;
  }

  const prev = cart.value;
  const idx = prev.findIndex((c) => c.inventory_item_id === product.id);
  if (idx >= 0) {
    const current = prev[idx]!;
    if (current.qty + 1 > avail) {
      feedback.value = {
        kind: 'error',
        text: `Stok ${product.name} di gudang tersisa ${avail} ${product.unit}.`,
      };
      return;
    }
    cart.value = prev.map((c, i) => (i === idx ? { ...c, qty: c.qty + 1, max_stock: avail } : c));
    return;
  }
  cart.value = [
    ...prev,
    {
      key: `inv-${product.id}`,
      inventory_item_id: product.id,
      sku: product.sku,
      item_name: product.name,
      unit: product.unit,
      unit_price: unitPrice,
      qty: 1,
      max_stock: avail,
    },
  ];
}

function handleBarcodeOrSearchSubmit(rawCode: string) {
  const q = rawCode.trim().toLowerCase();
  if (!q) return;
  const exactMatch = products.value.find(
    (p) => (p.barcode && p.barcode.toLowerCase() === q) || p.sku.toLowerCase() === q,
  );
  if (exactMatch) {
    addCatalogProduct(exactMatch);
    searchQuery.value = '';
    return;
  }
  const partialMatches = products.value.filter(
    (p) =>
      p.name.toLowerCase().includes(q) ||
      p.sku.toLowerCase().includes(q) ||
      (p.barcode && p.barcode.toLowerCase().includes(q)),
  );
  if (partialMatches.length === 1) {
    addCatalogProduct(partialMatches[0]!);
    searchQuery.value = '';
  } else if (partialMatches.length === 0) {
    feedback.value = {
      kind: 'error',
      text: `Produk dengan kode/nama "${rawCode}" tidak ditemukan.`,
    };
  }
}

function handleManualBarcodeSubmit() {
  if (!manualCode.value.trim()) return;
  handleBarcodeOrSearchSubmit(manualCode.value.trim());
  scannerOpen.value = false;
}

function handleAddManualItem() {
  const price = Math.round(Number(manualPrice.value));
  const qty = Math.max(1, Math.round(Number(manualQty.value) || 1));
  if (!manualName.value.trim() || !Number.isFinite(price) || price <= 0) {
    feedback.value = { kind: 'error', text: 'Nama item dan harga jual (> 0) wajib diisi.' };
    return;
  }
  cart.value = [
    ...cart.value,
    {
      key: `manual-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
      inventory_item_id: null,
      sku: null,
      item_name: manualName.value.trim(),
      unit: manualUnit.value.trim() || 'pcs',
      unit_price: price,
      qty,
      max_stock: null,
    },
  ];
  manualName.value = '';
  manualPrice.value = '';
  manualUnit.value = 'pcs';
  manualQty.value = '1';
  manualDrawerOpen.value = false;
}

function updateCartQty(key: string, nextQty: number) {
  cart.value = cart.value.flatMap((c) => {
    if (c.key !== key) return [c];
    if (nextQty <= 0) return [];
    if (c.max_stock !== null && nextQty > c.max_stock) {
      feedback.value = {
        kind: 'error',
        text: `Qty ${c.item_name} melebihi stok gudang (${c.max_stock} ${c.unit}).`,
      };
      return [c];
    }
    return [{ ...c, qty: nextQty }];
  });
}

function handleWarehouseChange(e: Event) {
  selectedWarehouseId.value = (e.target as HTMLSelectElement).value;
  cart.value = cart.value.filter((c) => c.inventory_item_id === null);
}

const filteredProducts = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  if (!q) return products.value;
  return products.value.filter(
    (p) =>
      p.name.toLowerCase().includes(q) ||
      p.sku.toLowerCase().includes(q) ||
      (p.barcode && p.barcode.toLowerCase().includes(q)),
  );
});

const totals = computed(() => {
  const subtotal = cart.value.reduce((acc, c) => acc + c.unit_price * c.qty, 0);
  const rawDisc = Math.max(0, Math.round(Number(discountInput.value) || 0));
  let discountAmount = 0;
  if (discountType.value === 'percent') {
    const pct = Math.min(100, rawDisc);
    discountAmount = Math.floor((subtotal * pct) / 100);
  } else if (discountType.value === 'amount') {
    discountAmount = Math.min(subtotal, rawDisc);
  }
  const taxable = Math.max(0, subtotal - discountAmount);
  const taxAmount = Math.floor((taxable * Math.max(0, taxPercent.value)) / 100);
  const totalAmount = taxable + taxAmount;
  const cashPaid = Math.max(0, Math.round(Number(cashPaidInput.value) || 0));
  const paidAmount =
    paymentMethod.value === 'cash' ? (cashPaidInput.value ? cashPaid : totalAmount) : totalAmount;
  const changeAmount = Math.max(0, paidAmount - totalAmount);
  return {
    subtotal,
    rawDisc: discountType.value === 'percent' ? Math.min(100, rawDisc) : discountAmount,
    discountAmount,
    taxAmount,
    totalAmount,
    paidAmount,
    changeAmount,
    cashInsufficient:
      paymentMethod.value === 'cash' &&
      cashPaidInput.value.trim() !== '' &&
      cashPaid < totalAmount,
  };
});

async function handleCheckout() {
  if (!canCreate.value || cart.value.length === 0 || createSaleMut.isPending.value) return;
  if (!accountId.value) {
    feedback.value = { kind: 'error', text: 'Pilih akun kas/rekening penerima terlebih dahulu.' };
    return;
  }
  if (totals.value.totalAmount <= 0) {
    feedback.value = { kind: 'error', text: 'Total transaksi harus lebih dari Rp 0.' };
    return;
  }
  if (totals.value.cashInsufficient) {
    feedback.value = { kind: 'error', text: 'Uang tunai diterima kurang dari total tagihan.' };
    return;
  }
  feedback.value = null;
  await createSaleMut.mutateAsync({
    warehouse_id: activeWarehouseId.value || null,
    account_id: accountId.value,
    customer_name: customerName.value.trim() || null,
    payment_method: paymentMethod.value,
    discount_type: discountType.value,
    discount_value: discountType.value === 'none' ? 0 : totals.value.rawDisc,
    tax_percent: taxPercent.value,
    paid_amount: totals.value.paidAmount,
    note: saleNote.value.trim() || null,
    items: cart.value.map((c) => ({
      inventory_item_id: c.inventory_item_id,
      sku: c.sku,
      item_name: c.item_name,
      unit: c.unit,
      qty: c.qty,
      unit_price: c.unit_price,
    })),
  });
}

async function handleDownloadReceiptPdf(saleId: string) {
  pdfLoading.value = true;
  try {
    const res = await erpApi.finance.posReceiptPdf(saleId);
    window.open(res.download_url, '_blank', 'noopener,noreferrer');
  } catch (err) {
    feedback.value = { kind: 'error', text: (err as Error).message };
  } finally {
    pdfLoading.value = false;
  }
}

const report = computed(() => salesQuery.data.value?.report);
const salesList = computed(() => {
  const rows = salesQuery.data.value?.sales ?? [];
  const q = historySearch.value.trim().toLowerCase();
  if (!q) return rows;
  return rows.filter(
    (s) =>
      s.sale_number.toLowerCase().includes(q) ||
      (s.customer_name && s.customer_name.toLowerCase().includes(q)) ||
      s.cashier_name.toLowerCase().includes(q),
  );
});

const cartTotalCount = computed(() => cart.value.reduce((a, b) => a + b.qty, 0));
const catalogErrorMessage = computed(() =>
  catalogQuery.error.value instanceof Error
    ? catalogQuery.error.value.message
    : 'Gagal memuat katalog POS.',
);
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Kasir / POS Ditolak"
    description="Role akun Anda tidak memiliki izin finance:view."
  />

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="font-display text-lg font-bold text-text-primary">
          Kasir / Point of Sale (POS)
        </h2>
        <p class="text-xs text-text-secondary">
          Penjualan terhubung ke stok Inventaris dan masuk otomatis ke akun kas.
        </p>
      </div>

      <div
        role="tablist"
        aria-label="Mode kasir dan laporan"
        class="inline-flex rounded-lg border border-border bg-surface p-1"
      >
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'pos'"
          class="inline-flex h-11 items-center gap-1.5 rounded-md px-3 text-xs font-semibold sm:h-8"
          :class="
            tab === 'pos' ? 'bg-accent text-on-accent' : 'text-text-secondary hover:text-text-primary'
          "
          @click="tab = 'pos'"
        >
          <Store class="h-3.5 w-3.5" aria-hidden="true" />
          Mesin Kasir
        </button>
        <button
          type="button"
          role="tab"
          :aria-selected="tab === 'reports'"
          class="inline-flex h-11 items-center gap-1.5 rounded-md px-3 text-xs font-semibold sm:h-8"
          :class="
            tab === 'reports'
              ? 'bg-accent text-on-accent'
              : 'text-text-secondary hover:text-text-primary'
          "
          @click="tab = 'reports'"
        >
          <TrendingUp class="h-3.5 w-3.5" aria-hidden="true" />
          Laporan &amp; Riwayat
        </button>
      </div>
    </div>

    <div
      v-if="feedback"
      :role="feedback.kind === 'error' ? 'alert' : 'status'"
      class="flex items-start justify-between gap-3 rounded-lg border px-4 py-3 text-xs font-medium"
      :class="
        feedback.kind === 'success'
          ? 'border-[#BBF7D0] bg-success-soft text-[#166534] dark:border-[#14532D] dark:text-[#4ADE80]'
          : 'border-[#FECACA] bg-danger-soft text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]'
      "
    >
      <span>{{ feedback.text }}</span>
      <button
        type="button"
        aria-label="Tutup pesan"
        class="shrink-0 opacity-80 hover:opacity-100"
        @click="feedback = null"
      >
        <X class="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>

    <div v-if="tab === 'pos'" class="grid grid-cols-1 gap-6 xl:grid-cols-12">
      <div class="min-w-0 space-y-4 xl:col-span-7">
        <section class="space-y-3 rounded-xl border border-border bg-surface p-4">
          <div class="flex flex-wrap items-center gap-2">
            <form
              class="relative min-w-[200px] flex-1"
              @submit.prevent="handleBarcodeOrSearchSubmit(searchQuery)"
            >
              <Search
                class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-text-secondary"
                aria-hidden="true"
              />
              <input
                v-model="searchQuery"
                placeholder="Cari nama produk, SKU, atau scan barcode lalu Enter..."
                class="h-11 w-full rounded-lg border border-border-strong bg-surface-subtle pl-9 pr-3 text-sm text-text-primary sm:h-10"
              />
            </form>

            <button
              type="button"
              class="inline-flex h-11 items-center gap-1.5 rounded-lg border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent sm:h-10"
              @click="scannerOpen = true"
            >
              <Camera class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>Scan Barcode</span>
            </button>

            <button
              v-if="canCreate"
              type="button"
              class="inline-flex h-11 items-center gap-1.5 rounded-lg border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent sm:h-10"
              @click="manualDrawerOpen = true"
            >
              <Plus class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>Item Manual</span>
            </button>
          </div>

          <div
            v-if="warehouses.length > 0"
            class="flex flex-wrap items-center justify-between gap-2 text-xs"
          >
            <label for="pos-warehouse" class="font-semibold text-text-secondary">
              Gudang / Outlet Stok:
            </label>
            <select
              id="pos-warehouse"
              :value="activeWarehouseId"
              class="h-9 rounded-md border border-border-strong bg-surface px-2.5 text-xs font-medium text-text-primary sm:h-8"
              @change="handleWarehouseChange"
            >
              <option v-for="w in warehouses" :key="w.id" :value="w.id">
                {{ w.name }}{{ w.is_default ? ' (Utama)' : '' }}
              </option>
            </select>
          </div>
        </section>

        <div
          v-if="catalogQuery.isLoading.value"
          class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3"
        >
          <div v-for="n in [1, 2, 3, 4, 5, 6]" :key="n" class="ep-shimmer h-32 rounded-xl border border-border" />
        </div>

        <ErrorState
          v-else-if="catalogQuery.isError.value"
          :message="catalogErrorMessage"
          @retry="() => void catalogQuery.refetch()"
        />

        <EmptyState
          v-else-if="filteredProducts.length === 0"
          title="Tidak ada produk ditemukan"
          description="Tambahkan item di modul Inventaris atau gunakan tombol Item Manual untuk menjual jasa/produk non-stok."
          :action-label="canCreate ? 'Tambah Item Manual' : undefined"
          @action="manualDrawerOpen = true"
        />

        <div v-else class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          <button
            v-for="p in filteredProducts"
            :key="p.id"
            type="button"
            :disabled="!canCreate || productStock(p) <= 0"
            class="group flex flex-col justify-between rounded-xl border p-3.5 text-left transition-colors"
            :class="
              productStock(p) <= 0
                ? 'border-border bg-surface-subtle opacity-60'
                : (cart.find((c) => c.inventory_item_id === p.id)?.qty ?? 0) > 0
                  ? 'border-accent bg-accent-soft/40 hover:border-accent-hover'
                  : 'border-border bg-surface hover:border-accent'
            "
            @click="addCatalogProduct(p)"
          >
            <div class="space-y-1.5">
              <div class="flex items-start justify-between gap-2">
                <span class="font-mono text-[11px] font-medium text-text-secondary">
                  {{ p.sku }}
                </span>
                <StatusBadge
                  :tone="
                    productStock(p) <= 0
                      ? 'danger'
                      : productStock(p) <= p.min_stock
                        ? 'warning'
                        : 'success'
                  "
                  :label="productStock(p) <= 0 ? 'Habis' : `${productStock(p)} ${p.unit}`"
                />
              </div>
              <p class="line-clamp-2 text-sm font-semibold text-text-primary">
                {{ p.name }}
              </p>
            </div>

            <div class="mt-3 flex items-center justify-between gap-2 border-t border-border pt-2">
              <span class="font-mono text-sm font-bold text-[#115E59] tabular-nums dark:text-[#34D399]">
                {{ formatRupiah(p.sell_price) }}
              </span>
              <span
                v-if="(cart.find((c) => c.inventory_item_id === p.id)?.qty ?? 0) > 0"
                class="inline-flex h-6 min-w-6 items-center justify-center rounded-full bg-accent px-2 text-xs font-bold text-on-accent tabular-nums"
              >
                {{ cart.find((c) => c.inventory_item_id === p.id)?.qty ?? 0 }}x
              </span>
              <span
                v-else
                class="inline-flex h-6 w-6 items-center justify-center rounded-full bg-surface-subtle text-text-primary group-hover:bg-accent group-hover:text-on-accent"
              >
                <Plus class="h-3.5 w-3.5" aria-hidden="true" />
              </span>
            </div>
          </button>
        </div>
      </div>

      <div class="min-w-0 xl:col-span-5">
        <section class="sticky top-20 space-y-4 rounded-xl border border-border bg-surface p-4 shadow-sm">
          <div class="flex items-center justify-between gap-2 border-b border-border pb-3">
            <div class="flex items-center gap-2">
              <ShoppingCart class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-sm font-bold text-text-primary">
                Keranjang Belanja
              </h3>
              <StatusBadge tone="accent" :label="`${cartTotalCount} item`" />
            </div>
            <button
              v-if="cart.length > 0"
              type="button"
              class="text-xs font-semibold text-[#991B1B] hover:underline dark:text-[#FCA5A5]"
              @click="cart = []"
            >
              Kosongkan
            </button>
          </div>

          <div
            v-if="cart.length === 0"
            class="rounded-lg border border-dashed border-border bg-surface-subtle px-4 py-8 text-center"
          >
            <Barcode class="mx-auto h-7 w-7 text-text-secondary" aria-hidden="true" />
            <p class="mt-2 text-xs font-semibold text-text-primary">
              Keranjang masih kosong
            </p>
            <p class="mt-1 text-xs text-text-secondary">
              Pilih produk di sebelah kiri, scan barcode, atau tambah item manual.
            </p>
          </div>

          <div v-else class="max-h-64 space-y-2 overflow-y-auto pr-1">
            <div
              v-for="item in cart"
              :key="item.key"
              class="flex items-center justify-between gap-2 rounded-lg border border-border bg-surface-subtle px-3 py-2"
            >
              <div class="min-w-0 flex-1">
                <p class="truncate text-xs font-semibold text-text-primary">
                  {{ item.item_name }}
                </p>
                <p class="font-mono text-[11px] text-text-secondary">
                  {{ formatRupiah(item.unit_price) }} / {{ item.unit }}
                  {{ item.inventory_item_id === null ? ' · Manual' : '' }}
                </p>
              </div>

              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  :aria-label="`Kurangi ${item.item_name}`"
                  class="inline-flex h-8 w-8 items-center justify-center rounded border border-border-strong bg-surface text-text-primary sm:h-7 sm:w-7"
                  @click="updateCartQty(item.key, item.qty - 1)"
                >
                  <Minus class="h-3 w-3" aria-hidden="true" />
                </button>
                <span class="w-7 text-center font-mono text-xs font-bold tabular-nums">
                  {{ item.qty }}
                </span>
                <button
                  type="button"
                  :aria-label="`Tambah ${item.item_name}`"
                  class="inline-flex h-8 w-8 items-center justify-center rounded border border-border-strong bg-surface text-text-primary sm:h-7 sm:w-7"
                  @click="updateCartQty(item.key, item.qty + 1)"
                >
                  <Plus class="h-3 w-3" aria-hidden="true" />
                </button>
                <button
                  type="button"
                  :aria-label="`Hapus ${item.item_name}`"
                  class="ml-1 inline-flex h-8 w-8 items-center justify-center rounded text-[#991B1B] hover:bg-danger-soft dark:text-[#FCA5A5] sm:h-7 sm:w-7"
                  @click="updateCartQty(item.key, 0)"
                >
                  <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>

          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <div class="space-y-1">
              <label for="pos-customer" class="block text-[11px] font-semibold text-text-secondary">
                Nama Pelanggan (Opsional)
              </label>
              <input
                id="pos-customer"
                v-model="customerName"
                placeholder="Umum"
                class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
              />
            </div>
            <div class="space-y-1">
              <label for="pos-note" class="block text-[11px] font-semibold text-text-secondary">
                Catatan Struk (Opsional)
              </label>
              <input
                id="pos-note"
                v-model="saleNote"
                placeholder="Catatan kasir..."
                class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
              />
            </div>
          </div>

          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
            <div class="space-y-1">
              <span class="block text-[11px] font-semibold text-text-secondary">
                Diskon
              </span>
              <div class="flex items-center gap-1">
                <select
                  aria-label="Tipe diskon"
                  :value="discountType"
                  class="h-9 rounded-md border border-border-strong bg-surface px-2 text-xs"
                  @change="
                    discountType = ($event.target as HTMLSelectElement).value as PosDiscountType;
                    discountInput = '';
                  "
                >
                  <option value="none">Tanpa</option>
                  <option value="amount">Rp</option>
                  <option value="percent">%</option>
                </select>
                <input
                  v-if="discountType !== 'none'"
                  v-model="discountInput"
                  type="number"
                  min="0"
                  :max="discountType === 'percent' ? 100 : undefined"
                  :placeholder="discountType === 'percent' ? '0-100' : 'Nominal'"
                  class="h-9 min-w-0 flex-1 rounded-md border border-border-strong bg-surface px-2.5 font-mono text-xs"
                />
              </div>
            </div>

            <div class="space-y-1">
              <label for="pos-tax" class="block text-[11px] font-semibold text-text-secondary">
                PPN / Pajak (%)
              </label>
              <select
                id="pos-tax"
                :value="taxPercent"
                class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
                @change="taxPercent = Number(($event.target as HTMLSelectElement).value)"
              >
                <option :value="0">0% (Tanpa PPN)</option>
                <option :value="11">11% (PPN)</option>
              </select>
            </div>
          </div>

          <div class="space-y-2 border-t border-border pt-3">
            <span class="block text-[11px] font-semibold text-text-secondary">
              Metode Pembayaran
            </span>
            <div class="grid grid-cols-2 gap-1.5 sm:grid-cols-4">
              <button
                v-for="opt in PAYMENT_OPTIONS"
                :key="opt.id"
                type="button"
                class="flex h-10 items-center justify-center gap-1 rounded-md border text-xs font-semibold sm:h-9"
                :class="
                  paymentMethod === opt.id
                    ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                    : 'border-border-strong bg-surface-subtle text-text-primary'
                "
                @click="
                  paymentMethod = opt.id;
                  accountId = defaultAccountForMethod(accounts, opt.id);
                "
              >
                <component :is="opt.icon" class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ opt.label }}</span>
              </button>
            </div>

            <div class="space-y-1">
              <label for="pos-account" class="block text-[11px] font-semibold text-text-secondary">
                Masuk ke Akun Kas / Rekening
              </label>
              <select
                id="pos-account"
                v-model="accountId"
                class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
              >
                <option v-for="acc in accounts" :key="acc.id" :value="acc.id">
                  {{ acc.name }} ({{ acc.type.toUpperCase() }}) · {{ formatRupiah(acc.balance) }}
                </option>
              </select>
            </div>
          </div>

          <div
            v-if="paymentMethod === 'cash'"
            class="space-y-2 rounded-lg border border-border bg-surface-subtle p-3"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <label for="pos-cash-paid" class="text-[11px] font-semibold text-text-secondary">
                Uang Tunai Diterima
              </label>
              <div class="flex flex-wrap gap-1">
                <button
                  type="button"
                  class="rounded border border-border-strong bg-surface px-2 py-0.5 text-[11px] font-semibold text-text-primary hover:border-accent"
                  @click="cashPaidInput = String(totals.totalAmount || '')"
                >
                  Pas
                </button>
                <button
                  v-for="amt in [50000, 100000, 200000]"
                  :key="amt"
                  type="button"
                  class="rounded border border-border-strong bg-surface px-2 py-0.5 font-mono text-[11px] font-semibold text-text-primary hover:border-accent"
                  @click="cashPaidInput = String(amt)"
                >
                  {{ amt / 1000 }}rb
                </button>
              </div>
            </div>
            <input
              id="pos-cash-paid"
              v-model="cashPaidInput"
              type="number"
              min="0"
              :placeholder="totals.totalAmount > 0 ? String(totals.totalAmount) : 'Nominal tunai'"
              class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 font-mono text-sm font-semibold"
            />
            <p
              v-if="totals.cashInsufficient"
              class="text-[11px] font-semibold text-[#991B1B] dark:text-[#FCA5A5]"
            >
              Nominal kurang dari total tagihan.
            </p>
            <div v-else class="flex items-center justify-between text-xs">
              <span class="text-text-secondary">Kembalian</span>
              <span class="font-mono font-bold text-[#115E59] tabular-nums dark:text-[#34D399]">
                {{ formatRupiah(totals.changeAmount) }}
              </span>
            </div>
          </div>

          <div class="space-y-1.5 border-t border-border pt-3 text-xs">
            <div class="flex justify-between text-text-secondary">
              <span>Subtotal</span>
              <span class="font-mono tabular-nums">{{ formatRupiah(totals.subtotal) }}</span>
            </div>
            <div
              v-if="totals.discountAmount > 0"
              class="flex justify-between text-[#115E59] dark:text-[#34D399]"
            >
              <span>Diskon</span>
              <span class="font-mono tabular-nums">-{{ formatRupiah(totals.discountAmount) }}</span>
            </div>
            <div v-if="totals.taxAmount > 0" class="flex justify-between text-text-secondary">
              <span>PPN ({{ taxPercent }}%)</span>
              <span class="font-mono tabular-nums">{{ formatRupiah(totals.taxAmount) }}</span>
            </div>
            <div class="flex items-baseline justify-between border-t border-border pt-2">
              <span class="font-display text-sm font-bold text-text-primary">Total Bayar</span>
              <span class="font-mono text-xl font-bold text-[#115E59] tabular-nums dark:text-[#34D399]">
                {{ formatRupiah(totals.totalAmount) }}
              </span>
            </div>
          </div>

          <button
            type="button"
            :disabled="
              !canCreate ||
              cart.length === 0 ||
              totals.totalAmount <= 0 ||
              totals.cashInsufficient ||
              createSaleMut.isPending.value
            "
            class="inline-flex h-11 w-full items-center justify-center gap-2 rounded-lg bg-accent px-4 text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50"
            @click="() => void handleCheckout()"
          >
            <CheckCircle2 class="h-4 w-4" aria-hidden="true" />
            {{ createSaleMut.isPending.value ? 'Memproses Penjualan...' : 'Bayar & Terbitkan Struk' }}
          </button>
        </section>
      </div>
    </div>

    <div v-else class="space-y-6">
      <section class="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
        <div class="rounded-xl border border-border bg-surface p-4">
          <p class="text-xs font-medium text-text-secondary">Omzet Hari Ini</p>
          <p class="mt-1.5 font-mono text-xl font-bold text-text-primary tabular-nums">
            {{ formatRupiah(report?.today_revenue ?? '0') }}
          </p>
          <p class="mt-1 text-xs text-text-secondary">
            {{ report?.today_count ?? 0 }} transaksi selesai hari ini
          </p>
        </div>
        <div class="rounded-xl border border-border bg-surface p-4">
          <p class="text-xs font-medium text-text-secondary">Rata-Rata Belanja</p>
          <p class="mt-1.5 font-mono text-xl font-bold text-text-primary tabular-nums">
            {{ formatRupiah(report?.today_avg_ticket ?? '0') }}
          </p>
          <p class="mt-1 text-xs text-text-secondary">Rata-rata nilai struk hari ini</p>
        </div>
        <div class="rounded-xl border border-border bg-surface p-4">
          <p class="text-xs font-medium text-text-secondary">Total Penjualan POS</p>
          <p class="mt-1.5 font-mono text-xl font-bold text-[#115E59] tabular-nums dark:text-[#34D399]">
            {{ formatRupiah(report?.period_revenue ?? '0') }}
          </p>
          <p class="mt-1 text-xs text-text-secondary">
            {{ report?.period_count ?? 0 }} transaksi selesai · Diskon
            {{ formatRupiah(report?.period_discount_total ?? '0') }}
          </p>
        </div>
        <div class="rounded-xl border border-border bg-surface p-4">
          <p class="text-xs font-medium text-text-secondary">Retur / Void</p>
          <p class="mt-1.5 font-mono text-xl font-bold text-text-primary tabular-nums">
            {{ report?.void_count ?? 0 }} transaksi
          </p>
          <p class="mt-1 text-xs text-text-secondary">
            PPN terhimpun {{ formatRupiah(report?.period_tax_total ?? '0') }}
          </p>
        </div>
      </section>

      <div class="grid grid-cols-1 gap-4 lg:grid-cols-12">
        <section class="space-y-3 rounded-xl border border-border bg-surface p-4 lg:col-span-7">
          <h3 class="font-display text-sm font-bold text-text-primary">
            Ringkasan Metode Bayar &amp; Saldo Kas
          </h3>
          <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
            <div
              v-for="m in (['cash', 'qris', 'transfer', 'ewallet'] as PosPaymentMethod[])"
              :key="m"
              class="rounded-lg border border-border bg-surface-subtle p-2.5"
            >
              <p class="text-[11px] font-semibold text-text-secondary">
                {{ paymentMethodLabel(m) }}
              </p>
              <p class="mt-1 font-mono text-xs font-bold text-text-primary tabular-nums">
                {{ formatRupiah(report?.by_payment_method[m]?.total ?? '0') }}
              </p>
              <p class="text-[11px] text-text-secondary">
                {{ report?.by_payment_method[m]?.count ?? 0 }}x
              </p>
            </div>
          </div>

          <div class="flex flex-wrap gap-2 pt-1">
            <span
              v-for="acc in report?.accounts ?? accounts"
              :key="acc.id"
              class="inline-flex items-center gap-1.5 rounded-full border border-border bg-surface-subtle px-3 py-1 text-xs"
            >
              <span class="font-semibold text-text-primary">{{ acc.name }}:</span>
              <span class="font-mono font-bold text-[#115E59] tabular-nums dark:text-[#34D399]">
                {{ formatRupiah(acc.balance) }}
              </span>
            </span>
          </div>
        </section>

        <section class="space-y-3 rounded-xl border border-border bg-surface p-4 lg:col-span-5">
          <h3 class="font-display text-sm font-bold text-text-primary">
            Top Produk Terlaris
          </h3>
          <p v-if="!report || report.top_products.length === 0" class="text-xs text-text-secondary">
            Belum ada data penjualan produk POS.
          </p>
          <div v-else class="space-y-2">
            <div
              v-for="(tp, idx) in report.top_products"
              :key="`${tp.sku}-${tp.item_name}-${idx}`"
              class="flex items-center justify-between gap-2 rounded-lg border border-border bg-surface-subtle px-3 py-2 text-xs"
            >
              <div class="min-w-0">
                <p class="truncate font-semibold text-text-primary">{{ tp.item_name }}</p>
                <p class="text-[11px] text-text-secondary">
                  {{ tp.qty_sold }} {{ tp.unit }} terjual
                </p>
              </div>
              <span class="shrink-0 font-mono font-bold text-text-primary tabular-nums">
                {{ formatRupiah(tp.revenue) }}
              </span>
            </div>
          </div>
        </section>
      </div>

      <section class="space-y-4 rounded-xl border border-border bg-surface p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <h3 class="font-display text-sm font-bold text-text-primary">
            Riwayat Transaksi Kasir
          </h3>
          <div class="flex flex-wrap items-center gap-2">
            <input
              v-model="historySearch"
              placeholder="Cari no. struk / kasir / pelanggan..."
              class="h-10 rounded-md border border-border-strong bg-surface px-3 text-xs sm:h-9"
            />
            <select
              v-model="statusFilter"
              aria-label="Filter status POS"
              class="h-10 rounded-md border border-border-strong bg-surface px-2.5 text-xs sm:h-9"
            >
              <option value="">Semua Status</option>
              <option value="completed">Selesai</option>
              <option value="void">Void / Retur</option>
            </select>
            <select
              v-model="methodFilter"
              aria-label="Filter metode bayar POS"
              class="h-10 rounded-md border border-border-strong bg-surface px-2.5 text-xs sm:h-9"
            >
              <option value="">Semua Metode</option>
              <option value="cash">Tunai</option>
              <option value="qris">QRIS</option>
              <option value="transfer">Transfer</option>
              <option value="ewallet">E-Wallet</option>
            </select>
          </div>
        </div>

        <div v-if="salesQuery.isLoading.value" class="space-y-2">
          <div v-for="n in [1, 2, 3]" :key="n" class="ep-shimmer h-14 rounded-lg border border-border" />
        </div>

        <EmptyState
          v-else-if="salesList.length === 0"
          title="Belum ada transaksi kasir"
          description="Mulai penjualan pertama melalui tab Mesin Kasir."
          action-label="Buka Mesin Kasir"
          @action="tab = 'pos'"
        />

        <div v-else class="overflow-x-auto">
          <table class="w-full text-left text-xs">
            <thead>
              <tr class="border-b border-border text-[11px] uppercase text-text-secondary">
                <th class="py-2 pr-3">No. Struk</th>
                <th class="py-2 pr-3">Waktu</th>
                <th class="py-2 pr-3">Kasir &amp; Pelanggan</th>
                <th class="py-2 pr-3">Item</th>
                <th class="py-2 pr-3">Metode</th>
                <th class="py-2 pr-3">Total</th>
                <th class="py-2 pr-3">Status</th>
                <th class="py-2 text-right">Aksi</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-border">
              <tr v-for="s in salesList" :key="s.id" class="hover:bg-surface-subtle/60">
                <td class="py-2.5 pr-3 font-mono font-semibold text-text-primary">
                  {{ s.sale_number }}
                </td>
                <td class="py-2.5 pr-3 text-text-secondary tabular-nums">
                  {{ formatDateTimeId(s.created_at) }}
                </td>
                <td class="py-2.5 pr-3">
                  <p class="font-semibold text-text-primary">{{ s.cashier_name }}</p>
                  <p class="text-[11px] text-text-secondary">
                    {{ s.customer_name || 'Pelanggan Umum' }}
                  </p>
                </td>
                <td class="py-2.5 pr-3 text-text-secondary tabular-nums">
                  {{ s.items.length }} item ({{ s.items.reduce((a, b) => a + b.qty, 0) }} qty)
                </td>
                <td class="py-2.5 pr-3">
                  <StatusBadge tone="neutral" :label="paymentMethodLabel(s.payment_method)" />
                </td>
                <td class="py-2.5 pr-3 font-mono font-bold text-text-primary tabular-nums">
                  {{ formatRupiah(s.total_amount) }}
                </td>
                <td class="py-2.5 pr-3">
                  <StatusBadge
                    :tone="s.status === 'completed' ? 'success' : 'danger'"
                    :label="s.status === 'completed' ? 'Selesai' : 'Void'"
                  />
                </td>
                <td class="py-2.5 text-right">
                  <div class="inline-flex items-center gap-1.5">
                    <button
                      type="button"
                      class="inline-flex h-9 items-center gap-1 rounded border border-border-strong bg-surface px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:h-8"
                      @click="activeReceipt = s"
                    >
                      <Receipt class="h-3.5 w-3.5" aria-hidden="true" />
                      Struk
                    </button>
                    <button
                      v-if="canApprove && s.status === 'completed'"
                      type="button"
                      class="inline-flex h-9 items-center gap-1 rounded border border-border-strong bg-surface px-2.5 text-xs font-semibold text-[#991B1B] hover:bg-danger-soft dark:text-[#FCA5A5] sm:h-8"
                      @click="
                        voidTarget = s;
                        voidReason = '';
                      "
                    >
                      <Undo2 class="h-3.5 w-3.5" aria-hidden="true" />
                      Void
                    </button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>
    </div>

    <SlideOver
      :open="manualDrawerOpen"
      title="Tambah Item / Jasa Manual"
      subtitle="Item manual masuk ke struk tanpa mengurangi stok gudang"
      @close="manualDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="handleAddManualItem">
        <div class="space-y-1">
          <label for="pos-manual-name" class="block text-xs font-semibold">
            Nama Produk / Jasa
          </label>
          <input
            id="pos-manual-name"
            v-model="manualName"
            required
            placeholder="Contoh: Ongkir Kurir / Jasa Pasang"
            class="h-10 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="grid grid-cols-2 gap-3">
          <div class="space-y-1">
            <label for="pos-manual-price" class="block text-xs font-semibold">
              Harga Satuan (Rp)
            </label>
            <input
              id="pos-manual-price"
              v-model="manualPrice"
              type="number"
              min="1"
              required
              class="h-10 w-full rounded-md border border-border-strong bg-surface px-3 font-mono text-sm sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="pos-manual-qty" class="block text-xs font-semibold">
              Qty
            </label>
            <input
              id="pos-manual-qty"
              v-model="manualQty"
              type="number"
              min="1"
              required
              class="h-10 w-full rounded-md border border-border-strong bg-surface px-3 font-mono text-sm sm:h-9"
            />
          </div>
        </div>
        <div class="space-y-1">
          <label for="pos-manual-unit" class="block text-xs font-semibold">
            Satuan
          </label>
          <input
            id="pos-manual-unit"
            v-model="manualUnit"
            placeholder="pcs / paket / jam"
            class="h-10 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <button
          type="submit"
          class="h-11 w-full rounded-lg bg-accent text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-10"
        >
          Tambahkan ke Keranjang
        </button>
      </form>
    </SlideOver>

    <Teleport to="body">
      <div v-if="scannerOpen" class="fixed inset-0 z-50 flex items-center justify-center p-4">
        <div
          class="fixed inset-0 bg-black/60"
          aria-hidden="true"
          @click="scannerOpen = false"
        />
        <div
          ref="scannerDialogRef"
          role="dialog"
          aria-modal="true"
          :aria-labelledby="scannerTitleId"
          tabindex="-1"
          class="relative z-10 w-full max-w-md space-y-4 rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
        >
          <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
            <div>
              <h3 :id="scannerTitleId" class="font-display text-base font-bold text-text-primary">
                Scan Barcode / SKU Produk
              </h3>
              <p class="mt-0.5 text-xs text-text-secondary">
                Arahkan kamera ke barcode atau masukkan kode SKU secara manual.
              </p>
            </div>
            <button
              type="button"
              aria-label="Tutup scanner barcode"
              class="inline-flex h-11 w-11 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary sm:h-8 sm:w-8"
              @click="scannerOpen = false"
            >
              <X class="h-4 w-4" aria-hidden="true" />
            </button>
          </div>

          <div
            v-if="scannerErrorMsg"
            class="rounded-lg border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
          >
            {{ scannerErrorMsg }}
          </div>
          <div
            v-else-if="nativeSupport"
            class="relative aspect-[4/3] overflow-hidden rounded-lg border border-border bg-black"
          >
            <video ref="videoRef" autoplay playsinline muted class="h-full w-full object-cover" />
          </div>
          <div
            v-else
            class="rounded-lg border border-border bg-surface-subtle p-3 text-xs text-text-secondary"
          >
            Browser desktop ini belum mendukung API BarcodeDetector kamera. Gunakan scanner
            USB/Bluetooth langsung di kolom pencarian atau ketik kodenya di bawah.
          </div>

          <form class="flex items-center gap-2" @submit.prevent="handleManualBarcodeSubmit">
            <input
              ref="scannerInputRef"
              v-model="manualCode"
              placeholder="Ketik / scan barcode atau SKU..."
              class="h-10 flex-1 rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
            />
            <button
              type="submit"
              class="inline-flex h-10 items-center rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
            >
              Tambah
            </button>
          </form>
        </div>
      </div>

      <div v-if="activeReceipt" class="fixed inset-0 z-50 flex items-center justify-center p-4">
        <div
          class="fixed inset-0 bg-black/60"
          aria-hidden="true"
          @click="activeReceipt = null"
        />
        <div
          ref="receiptDialogRef"
          role="dialog"
          aria-modal="true"
          :aria-labelledby="receiptTitleId"
          tabindex="-1"
          class="relative z-10 max-h-[92vh] w-full max-w-md space-y-4 overflow-y-auto rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
        >
          <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
            <div class="flex items-center gap-2">
              <Receipt class="h-5 w-5 text-accent" aria-hidden="true" />
              <div>
                <h3 :id="receiptTitleId" class="font-display text-base font-bold text-text-primary">
                  Struk Penjualan Digital
                </h3>
                <p class="font-mono text-xs text-text-secondary">
                  {{ activeReceipt.sale_number }}
                </p>
              </div>
            </div>
            <button
              type="button"
              aria-label="Tutup struk"
              class="inline-flex h-11 w-11 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary sm:h-8 sm:w-8"
              @click="activeReceipt = null"
            >
              <X class="h-4 w-4" aria-hidden="true" />
            </button>
          </div>

          <div class="pos-receipt-print space-y-3 rounded-lg border border-dashed border-border-strong bg-surface-subtle p-4 font-mono text-xs">
            <div class="text-center">
              <p class="font-display text-sm font-bold text-text-primary">EKALLIPTUS DIGITAL</p>
              <p class="text-[11px] text-text-secondary">STRUK KASIR RESMI (POS)</p>
              <p
                v-if="activeReceipt.status === 'void'"
                class="mt-1 inline-block rounded bg-danger-soft px-2 py-0.5 text-[11px] font-bold text-[#991B1B] dark:text-[#FCA5A5]"
              >
                TRANSAKSI VOID / DIBATALKAN
              </p>
            </div>

            <div class="space-y-1 border-t border-dashed border-border pt-2 text-[11px]">
              <div class="flex justify-between gap-2">
                <span class="text-text-secondary">No. Struk</span>
                <span class="font-semibold text-text-primary">{{ activeReceipt.sale_number }}</span>
              </div>
              <div class="flex justify-between gap-2">
                <span class="text-text-secondary">Waktu</span>
                <span class="text-text-primary">{{ formatDateTimeId(activeReceipt.created_at) }}</span>
              </div>
              <div class="flex justify-between gap-2">
                <span class="text-text-secondary">Kasir</span>
                <span class="text-text-primary">{{ activeReceipt.cashier_name }}</span>
              </div>
              <div v-if="activeReceipt.customer_name" class="flex justify-between gap-2">
                <span class="text-text-secondary">Pelanggan</span>
                <span class="text-text-primary">{{ activeReceipt.customer_name }}</span>
              </div>
              <div class="flex justify-between gap-2">
                <span class="text-text-secondary">Metode</span>
                <span class="text-text-primary">
                  {{ paymentMethodLabel(activeReceipt.payment_method) }} ({{ activeReceipt.account_name }})
                </span>
              </div>
            </div>

            <div class="space-y-2 border-t border-dashed border-border pt-2">
              <div v-for="item in activeReceipt.items" :key="item.id" class="space-y-0.5">
                <p class="font-semibold text-text-primary">{{ item.item_name }}</p>
                <div class="flex justify-between text-[11px] text-text-secondary">
                  <span>
                    {{ item.qty }} {{ item.unit }} x {{ formatRupiah(item.unit_price) }}
                  </span>
                  <span class="font-semibold text-text-primary tabular-nums">
                    {{ formatRupiah(item.line_total) }}
                  </span>
                </div>
              </div>
            </div>

            <div class="space-y-1 border-t border-dashed border-border pt-2 text-[11px]">
              <div class="flex justify-between">
                <span class="text-text-secondary">Subtotal</span>
                <span class="tabular-nums">{{ formatRupiah(activeReceipt.subtotal) }}</span>
              </div>
              <div
                v-if="parseBigIntSafe(activeReceipt.discount_amount) > 0n"
                class="flex justify-between text-accent"
              >
                <span>
                  Diskon{{ activeReceipt.discount_type === 'percent' ? ` (${activeReceipt.discount_value}%)` : '' }}
                </span>
                <span class="tabular-nums">-{{ formatRupiah(activeReceipt.discount_amount) }}</span>
              </div>
              <div
                v-if="parseBigIntSafe(activeReceipt.tax_amount) > 0n"
                class="flex justify-between"
              >
                <span class="text-text-secondary">PPN ({{ activeReceipt.tax_percent }}%)</span>
                <span class="tabular-nums">{{ formatRupiah(activeReceipt.tax_amount) }}</span>
              </div>
              <div class="flex justify-between border-t border-border pt-1.5 text-sm font-bold text-text-primary">
                <span>TOTAL</span>
                <span class="tabular-nums">{{ formatRupiah(activeReceipt.total_amount) }}</span>
              </div>
              <div class="flex justify-between pt-1">
                <span class="text-text-secondary">Dibayar</span>
                <span class="tabular-nums">{{ formatRupiah(activeReceipt.paid_amount) }}</span>
              </div>
              <div class="flex justify-between font-semibold">
                <span class="text-text-secondary">Kembalian</span>
                <span class="tabular-nums">{{ formatRupiah(activeReceipt.change_amount) }}</span>
              </div>
            </div>

            <p
              v-if="activeReceipt.note"
              class="border-t border-dashed border-border pt-2 text-[11px] text-text-secondary"
            >
              Catatan: {{ activeReceipt.note }}
            </p>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent sm:h-10"
              @click="handlePrintReceipt"
            >
              <Printer class="h-4 w-4" aria-hidden="true" />
              Cetak Struk
            </button>
            <button
              type="button"
              :disabled="pdfLoading"
              class="inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:h-10"
              @click="() => activeReceipt && void handleDownloadReceiptPdf(activeReceipt.id)"
            >
              <Download class="h-4 w-4" aria-hidden="true" />
              {{ pdfLoading ? 'Membuat PDF...' : 'Unduh PDF' }}
            </button>
            <button
              type="button"
              class="inline-flex h-11 w-full items-center justify-center rounded-lg bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-10"
              @click="activeReceipt = null"
            >
              Selesai
            </button>
          </div>
        </div>
      </div>

      <div v-if="voidTarget" class="fixed inset-0 z-50 flex items-center justify-center p-4">
        <div
          class="fixed inset-0 bg-black/60"
          aria-hidden="true"
          @click="!voidSaleMut.isPending.value && (voidTarget = null)"
        />
        <div
          ref="voidDialogRef"
          role="dialog"
          aria-modal="true"
          aria-labelledby="pos-void-title"
          tabindex="-1"
          class="relative z-10 w-full max-w-md space-y-4 rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
        >
          <div class="flex items-start gap-3">
            <div
              class="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]"
            >
              <AlertTriangle class="h-5 w-5" aria-hidden="true" />
            </div>
            <div>
              <h3 id="pos-void-title" class="font-display text-base font-bold text-text-primary">
                Void / Retur Transaksi {{ voidTarget.sale_number }}?
              </h3>
              <p class="mt-1 text-xs text-text-secondary">
                Saldo kas ({{ formatRupiah(voidTarget.total_amount) }}) akan ditarik kembali dan
                stok produk gudang akan dipulihkan otomatis.
              </p>
            </div>
          </div>
          <div class="space-y-1">
            <label for="pos-void-reason" class="block text-xs font-semibold">
              Alasan Retur / Void (Opsional)
            </label>
            <input
              id="pos-void-reason"
              v-model="voidReason"
              placeholder="Contoh: Salah input metode bayar / barang dikembalikan"
              class="h-10 w-full rounded-md border border-border-strong bg-surface px-3 text-xs sm:h-9"
            />
          </div>
          <div class="flex justify-end gap-2">
            <button
              type="button"
              :disabled="voidSaleMut.isPending.value"
              class="h-11 rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:h-9"
              @click="voidTarget = null"
            >
              Batal
            </button>
            <button
              type="button"
              :disabled="voidSaleMut.isPending.value"
              class="h-11 rounded-md bg-[#B91C1C] px-3.5 text-xs font-semibold text-white hover:opacity-90 disabled:opacity-50 sm:h-9"
              @click="voidSaleMut.mutate({ id: voidTarget.id, reason: voidReason })"
            >
              {{ voidSaleMut.isPending.value ? 'Memproses...' : 'Ya, Void & Kembalikan Stok' }}
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
