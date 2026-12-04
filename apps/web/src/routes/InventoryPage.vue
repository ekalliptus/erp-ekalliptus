<script setup lang="ts">
import {
  createItemSchema,
  createMovementSchema,
  createPurchaseOrderSchema,
  createSupplierSchema,
  createWarehouseSchema,
  hasPermission,
} from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import type { ColumnDef } from '@tanstack/vue-table';
import { AlertTriangle, ArrowLeftRight, Boxes, PackagePlus, Plus, Truck } from 'lucide-vue-next';
import { computed, h, ref } from 'vue';
import DataTable from '../components/DataTable.vue';
import type { DataTableExportConfig } from '../components/dataTableTypes.ts';
import { TableSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  erpApi,
  uploadFileViaPresign,
  type InventoryItem,
  type InventoryStockRow,
  type MeResponse,
  type PurchaseOrderRow,
  type StockMovementRow,
} from '../lib/api.ts';
import { formatDateTimeId, formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import { useErpRealtime } from '../lib/realtime.ts';

type InventoryTab = 'stocks' | 'catalog' | 'movements' | 'purchasing';

const INVENTORY_TABS: ReadonlyArray<readonly [InventoryTab, string]> = [
  ['stocks', 'Stok Gudang'],
  ['catalog', 'Katalog Barang'],
  ['movements', 'Riwayat Mutasi'],
  ['purchasing', 'Gudang, Supplier & PO'],
];

const INVENTORY_REALTIME_KEYS = [['inventory'], ['me']] as const;

const props = defineProps<{
  me?: MeResponse;
}>();

const injectedMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? injectedMe!.value);

const queryClient = useQueryClient();
const canView = computed(() => hasPermission(me.value.permissions, 'inventory', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'inventory', 'create'));
const canApprove = computed(() => hasPermission(me.value.permissions, 'inventory', 'approve'));

useErpRealtime({
  feed: 'erp:inventory',
  enabled: canView,
  queryKeysToInvalidate: INVENTORY_REALTIME_KEYS,
});

const tab = ref<InventoryTab>('stocks');
const warehouseFilter = ref('all');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);

const itemDrawerOpen = ref(false);
const moveDrawerOpen = ref(false);
const whDrawerOpen = ref(false);
const supDrawerOpen = ref(false);
const poDrawerOpen = ref(false);
const receiveTarget = ref<PurchaseOrderRow | null>(null);

const itemFormError = ref<string | null>(null);
const moveFormError = ref<string | null>(null);
const whFormError = ref<string | null>(null);
const supFormError = ref<string | null>(null);
const poFormError = ref<string | null>(null);
const rcvFormError = ref<string | null>(null);

// Item form
const sku = ref('');
const barcode = ref('');
const itemName = ref('');
const unit = ref('pcs');
const costPrice = ref('');
const sellPrice = ref('');
const minStock = ref('5');
const itemImageKey = ref<string | null>(null);
const uploadingImg = ref(false);

// Movement form
const moveItemId = ref('');
const moveWhId = ref('');
const moveTargetWhId = ref('');
const moveType = ref<'in' | 'out' | 'adjustment' | 'transfer'>('in');
const moveQty = ref('');
const moveNote = ref('');

// Warehouse form
const whName = ref('');
const whAddr = ref('');

// Supplier form
const supName = ref('');
const supEmail = ref('');
const supPhone = ref('');
const supAddr = ref('');

// PO form
const poSupId = ref('');
const poWhId = ref('');
const poAmount = ref('');
const poNote = ref('');

// Receive PO form
const rcvItemId = ref('');
const rcvQty = ref('');

const warehousesQuery = useQuery({
  queryKey: ['inventory', 'warehouses'],
  queryFn: erpApi.inventory.warehouses,
  enabled: canView,
});

const itemsQuery = useQuery({
  queryKey: ['inventory', 'items'],
  queryFn: erpApi.inventory.items,
  enabled: canView,
});

const stocksQuery = useQuery({
  queryKey: ['inventory', 'stocks'],
  queryFn: erpApi.inventory.stocks,
  enabled: canView,
});

const movementsQuery = useQuery({
  queryKey: ['inventory', 'movements'],
  queryFn: erpApi.inventory.movements,
  enabled: canView,
});

const suppliersQuery = useQuery({
  queryKey: ['inventory', 'suppliers'],
  queryFn: erpApi.inventory.suppliers,
  enabled: canView,
});

const posQuery = useQuery({
  queryKey: ['inventory', 'purchase-orders'],
  queryFn: erpApi.inventory.purchaseOrders,
  enabled: canView,
});

async function invalidateInv(): Promise<void> {
  await queryClient.invalidateQueries({ queryKey: ['inventory'] });
  await queryClient.invalidateQueries({ queryKey: ['me'] });
}

const createItemMut = useMutation({
  mutationFn: erpApi.inventory.createItem,
  onSuccess: async () => {
    await invalidateInv();
    itemDrawerOpen.value = false;
    itemFormError.value = null;
    sku.value = '';
    barcode.value = '';
    itemName.value = '';
    unit.value = 'pcs';
    costPrice.value = '';
    sellPrice.value = '';
    minStock.value = '5';
    itemImageKey.value = null;
    feedback.value = { kind: 'success', text: 'Item inventaris berhasil ditambahkan ke katalog.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    itemFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const createMoveMut = useMutation({
  mutationFn: erpApi.inventory.createMovement,
  onSuccess: async (res) => {
    await invalidateInv();
    moveDrawerOpen.value = false;
    moveFormError.value = null;
    moveQty.value = '';
    moveNote.value = '';
    feedback.value = {
      kind: res.low_stock_alert ? 'error' : 'success',
      text: res.low_stock_alert
        ? `Mutasi tersimpan. Peringatan: stok gudang tersisa ${res.qty} (di bawah minimum).`
        : `Mutasi stok berhasil diproses. Stok terbaru: ${res.qty}.`,
    };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    moveFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const createWhMut = useMutation({
  mutationFn: erpApi.inventory.createWarehouse,
  onSuccess: async () => {
    await invalidateInv();
    whDrawerOpen.value = false;
    whFormError.value = null;
    whName.value = '';
    whAddr.value = '';
    feedback.value = { kind: 'success', text: 'Gudang baru berhasil dibuat.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    whFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const createSupMut = useMutation({
  mutationFn: erpApi.inventory.createSupplier,
  onSuccess: async () => {
    await invalidateInv();
    supDrawerOpen.value = false;
    supFormError.value = null;
    supName.value = '';
    supEmail.value = '';
    supPhone.value = '';
    supAddr.value = '';
    feedback.value = { kind: 'success', text: 'Supplier baru berhasil didaftarkan.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    supFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const createPoMut = useMutation({
  mutationFn: erpApi.inventory.createPurchaseOrder,
  onSuccess: async (res) => {
    await invalidateInv();
    poDrawerOpen.value = false;
    poFormError.value = null;
    poAmount.value = '';
    poNote.value = '';
    feedback.value = {
      kind: 'success',
      text: `Purchase Order ${res.purchase_order.po_number} berhasil dibuat.`,
    };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    poFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const receivePoMut = useMutation({
  mutationFn: (vars: { id: string; itemId: string; qty: number }) =>
    erpApi.inventory.receivePurchaseOrder(vars.id, [{ item_id: vars.itemId, qty: vars.qty }]),
  onSuccess: async (res) => {
    await invalidateInv();
    receiveTarget.value = null;
    rcvFormError.value = null;
    rcvQty.value = '';
    feedback.value = {
      kind: 'success',
      text: `PO ${res.purchase_order.po_number} diterima dan stok gudang diperbarui atomik.`,
    };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    rcvFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const warehouses = computed(() => warehousesQuery.data.value?.warehouses ?? []);
const items = computed(() => itemsQuery.data.value?.items ?? []);
const stocks = computed(() => stocksQuery.data.value?.stocks ?? []);
const movements = computed(() => movementsQuery.data.value?.movements ?? []);
const suppliers = computed(() => suppliersQuery.data.value?.suppliers ?? []);
const pos = computed(() => posQuery.data.value?.purchase_orders ?? []);

const filteredStocks = computed(() => {
  if (warehouseFilter.value === 'all') return stocks.value;
  return stocks.value.filter((s) => s.warehouse_id === warehouseFilter.value);
});

const lowStockCount = computed(() => stocks.value.filter((s) => s.is_low_stock).length);

const warehouseFilterOptions = computed(() => [
  { value: 'all', label: 'Semua Gudang' },
  ...warehouses.value.map((w) => ({ value: w.id, label: w.name })),
]);

const transferTargetWarehouses = computed(() =>
  warehouses.value.filter((w) => w.id !== moveWhId.value),
);

const stockExportConfig: DataTableExportConfig<InventoryStockRow> = {
  filename: 'stok-gudang-myekalliptus.csv',
  headers: ['SKU', 'Nama', 'Gudang', 'Qty', 'Satuan', 'MinStok', 'HargaJual'],
  mapRow: (s) => [s.sku, s.name, s.warehouse_name, s.qty, s.unit, s.min_stock, s.sell_price],
};

const stockColumns: Array<ColumnDef<InventoryStockRow, any>> = [
  { accessorKey: 'sku', header: 'SKU' },
  {
    accessorKey: 'name',
    header: 'Nama Barang',
    cell: ({ row }) =>
      h('div', [
        h('p', { class: 'font-semibold text-text-primary' }, row.original.name),
        h('p', { class: 'text-xs text-text-secondary' }, row.original.warehouse_name),
      ]),
  },
  {
    accessorKey: 'qty',
    header: 'Stok',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-bold tabular-nums text-text-primary' },
        `${row.original.qty} ${row.original.unit}`,
      ),
  },
  {
    accessorKey: 'min_stock',
    header: 'Min',
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, String(row.original.min_stock)),
  },
  {
    accessorKey: 'sell_price',
    header: 'Harga Jual',
    cell: ({ row }) =>
      h('span', { class: 'tabular-nums' }, formatRupiah(row.original.sell_price)),
  },
  {
    accessorKey: 'is_low_stock',
    header: 'Status',
    cell: ({ row }) =>
      row.original.is_low_stock
        ? h(StatusBadge, { tone: 'danger', label: 'Stok Kritis' })
        : h(StatusBadge, { tone: 'success', label: 'Aman' }),
  },
];

const catalogColumns: Array<ColumnDef<InventoryItem, any>> = [
  { accessorKey: 'sku', header: 'SKU' },
  { accessorKey: 'name', header: 'Produk' },
  { accessorKey: 'unit', header: 'Satuan' },
  {
    accessorKey: 'cost_price',
    header: 'HPP',
    cell: ({ row }) =>
      h('span', { class: 'tabular-nums' }, formatRupiah(row.original.cost_price)),
  },
  {
    accessorKey: 'sell_price',
    header: 'Harga Jual',
    cell: ({ row }) =>
      h('span', { class: 'tabular-nums' }, formatRupiah(row.original.sell_price)),
  },
  {
    accessorKey: 'min_stock',
    header: 'Min Stok',
    cell: ({ row }) => h('span', { class: 'tabular-nums' }, String(row.original.min_stock)),
  },
];

const movementColumns: Array<ColumnDef<StockMovementRow, any>> = [
  {
    accessorKey: 'created_at',
    header: 'Waktu',
    cell: ({ row }) =>
      h('span', { class: 'text-xs text-text-secondary' }, formatDateTimeId(row.original.created_at)),
  },
  { accessorKey: 'sku', header: 'SKU' },
  { accessorKey: 'item_name', header: 'Barang' },
  { accessorKey: 'warehouse_name', header: 'Gudang' },
  {
    accessorKey: 'movement_type',
    header: 'Tipe',
    cell: ({ row }) =>
      h(StatusBadge, {
        tone: row.original.qty_delta >= 0 ? 'success' : 'warning',
        label: row.original.movement_type.toUpperCase(),
      }),
  },
  {
    accessorKey: 'qty_delta',
    header: 'Delta',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-bold tabular-nums' },
        row.original.qty_delta > 0 ? `+${row.original.qty_delta}` : String(row.original.qty_delta),
      ),
  },
  { accessorKey: 'note', header: 'Catatan' },
];

function openItemDrawer(): void {
  itemFormError.value = null;
  itemDrawerOpen.value = true;
}

function openMoveDrawer(): void {
  moveFormError.value = null;
  moveItemId.value = items.value[0]?.id ?? '';
  const firstWh = warehouses.value[0]?.id ?? '';
  moveWhId.value = firstWh;
  moveTargetWhId.value = warehouses.value.find((w) => w.id !== firstWh)?.id ?? '';
  moveDrawerOpen.value = true;
}

function openWhDrawer(): void {
  whFormError.value = null;
  whDrawerOpen.value = true;
}

function openSupDrawer(): void {
  supFormError.value = null;
  supDrawerOpen.value = true;
}

function openPoDrawer(): void {
  poFormError.value = null;
  poSupId.value = suppliers.value[0]?.id ?? '';
  poWhId.value = warehouses.value[0]?.id ?? '';
  poDrawerOpen.value = true;
}

function openReceiveDrawer(po: PurchaseOrderRow): void {
  rcvFormError.value = null;
  receiveTarget.value = po;
  rcvItemId.value = items.value[0]?.id ?? '';
  rcvQty.value = '10';
}

function handleEmptyStockAction(): void {
  if (!canCreate.value) return;
  if (items.value.length > 0) {
    openMoveDrawer();
  } else {
    openItemDrawer();
  }
}

async function handleItemImageChange(event: Event): Promise<void> {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  uploadingImg.value = true;
  itemFormError.value = null;
  try {
    const key = await uploadFileViaPresign('product', file);
    itemImageKey.value = key;
  } catch (err) {
    const msg = (err as Error).message;
    itemFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  } finally {
    uploadingImg.value = false;
  }
}

function submitCreateItem(): void {
  itemFormError.value = null;
  const costNum = Math.trunc(Number(costPrice.value));
  const sellNum = Math.trunc(Number(sellPrice.value));
  const minNum = Math.trunc(Number(minStock.value));

  if (!Number.isFinite(costNum) || costNum < 0 || !Number.isFinite(sellNum) || sellNum < 0) {
    itemFormError.value = 'Harga HPP dan Harga Jual harus berupa angka non-negatif.';
    return;
  }
  if (!Number.isFinite(minNum) || minNum < 0) {
    itemFormError.value = 'Minimum stok harus berupa angka 0 atau lebih.';
    return;
  }

  const parsed = createItemSchema.safeParse({
    sku: sku.value.trim(),
    barcode: barcode.value.trim() || null,
    name: itemName.value.trim(),
    unit: unit.value.trim() || 'pcs',
    cost_price: costNum,
    sell_price: sellNum,
    min_stock: minNum,
    image_object_key: itemImageKey.value,
  });

  if (!parsed.success) {
    itemFormError.value =
      parsed.error.issues[0]?.message ?? 'Periksa kembali data SKU, nama barang, dan harga.';
    return;
  }

  createItemMut.mutate({
    sku: parsed.data.sku,
    barcode: parsed.data.barcode ?? null,
    name: parsed.data.name,
    unit: parsed.data.unit,
    cost_price: Number(parsed.data.cost_price),
    sell_price: Number(parsed.data.sell_price),
    min_stock: parsed.data.min_stock,
    image_object_key: parsed.data.image_object_key ?? null,
  });
}

function submitCreateMovement(): void {
  moveFormError.value = null;
  const qtyNum = Math.trunc(Number(moveQty.value));
  if (!Number.isFinite(qtyNum)) {
    moveFormError.value = 'Jumlah unit harus berupa angka bulat.';
    return;
  }
  if (moveType.value === 'transfer' && (!moveTargetWhId.value || moveTargetWhId.value === moveWhId.value)) {
    moveFormError.value = 'Pilih gudang tujuan yang berbeda dari gudang asal untuk transfer.';
    return;
  }

  const parsed = createMovementSchema.safeParse({
    item_id: moveItemId.value,
    warehouse_id: moveWhId.value,
    target_warehouse_id: moveType.value === 'transfer' ? moveTargetWhId.value || null : null,
    movement_type: moveType.value,
    qty: qtyNum,
    note: moveNote.value.trim() || null,
  });

  if (!parsed.success) {
    moveFormError.value =
      parsed.error.issues[0]?.message ??
      'Jumlah mutasi tidak valid. Gunakan angka positif (atau non-nol untuk penyesuaian).';
    return;
  }

  createMoveMut.mutate({
    item_id: parsed.data.item_id,
    warehouse_id: parsed.data.warehouse_id,
    target_warehouse_id: parsed.data.target_warehouse_id ?? null,
    movement_type: parsed.data.movement_type,
    qty: parsed.data.qty,
    note: parsed.data.note ?? null,
  });
}

function submitCreateWarehouse(): void {
  whFormError.value = null;
  const parsed = createWarehouseSchema.safeParse({
    name: whName.value.trim(),
    address: whAddr.value.trim() || null,
  });

  if (!parsed.success) {
    whFormError.value = parsed.error.issues[0]?.message ?? 'Nama gudang minimal 2 karakter.';
    return;
  }

  createWhMut.mutate({
    name: parsed.data.name,
    address: parsed.data.address ?? null,
  });
}

function submitCreateSupplier(): void {
  supFormError.value = null;
  const parsed = createSupplierSchema.safeParse({
    name: supName.value.trim(),
    email: supEmail.value.trim() || null,
    phone: supPhone.value.trim() || null,
    address: supAddr.value.trim() || null,
  });

  if (!parsed.success) {
    supFormError.value =
      parsed.error.issues[0]?.message ?? 'Periksa nama supplier dan format email.';
    return;
  }

  createSupMut.mutate({
    name: parsed.data.name,
    email: parsed.data.email ?? null,
    phone: parsed.data.phone ?? null,
    address: parsed.data.address ?? null,
  });
}

function submitCreatePo(): void {
  poFormError.value = null;
  const amountNum = Math.trunc(Number(poAmount.value));
  if (!Number.isFinite(amountNum) || amountNum < 1) {
    poFormError.value = 'Nilai Purchase Order minimal Rp 1.';
    return;
  }

  const parsed = createPurchaseOrderSchema.safeParse({
    supplier_id: poSupId.value,
    warehouse_id: poWhId.value,
    total_amount: amountNum,
    note: poNote.value.trim() || null,
  });

  if (!parsed.success) {
    poFormError.value =
      parsed.error.issues[0]?.message ?? 'Pilih supplier, gudang tujuan, dan nilai PO yang valid.';
    return;
  }

  createPoMut.mutate({
    supplier_id: parsed.data.supplier_id,
    warehouse_id: parsed.data.warehouse_id,
    total_amount: Number(parsed.data.total_amount),
    note: parsed.data.note ?? null,
  });
}

function submitReceivePo(): void {
  if (!receiveTarget.value) return;
  rcvFormError.value = null;
  const qtyNum = Math.trunc(Number(rcvQty.value));
  if (!rcvItemId.value) {
    rcvFormError.value = 'Pilih item barang yang diterima.';
    return;
  }
  if (!Number.isFinite(qtyNum) || qtyNum < 1) {
    rcvFormError.value = 'Jumlah barang diterima minimal 1 unit.';
    return;
  }
  receivePoMut.mutate({
    id: receiveTarget.value.id,
    itemId: rcvItemId.value,
    qty: qtyNum,
  });
}

function handleSourceWarehouseChange(event: Event): void {
  const nextId = (event.target as HTMLSelectElement).value;
  moveWhId.value = nextId;
  if (moveTargetWhId.value === nextId) {
    moveTargetWhId.value = warehouses.value.find((w) => w.id !== nextId)?.id ?? '';
  }
}
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Inventaris Ditolak"
    description="Role Anda tidak memiliki izin inventory:view."
  />

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <h2 class="font-display text-lg font-bold text-text-primary">
          Inventaris &amp; Supply Chain
        </h2>
        <p class="text-xs text-text-secondary">
          Katalog SKU/Barcode, mutasi stok multi-gudang ACID, HPP, supplier, dan Purchase Order
        </p>
      </div>

      <div v-if="canCreate" class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          :disabled="items.length === 0 || warehouses.length === 0"
          class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:h-9"
          @click="openMoveDrawer"
        >
          <ArrowLeftRight class="h-3.5 w-3.5" aria-hidden="true" />
          Mutasi Stok
        </button>
        <button
          type="button"
          class="inline-flex h-11 items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
          @click="openItemDrawer"
        >
          <PackagePlus class="h-4 w-4" aria-hidden="true" />
          Tambah Barang
        </button>
      </div>
    </div>

    <div
      v-if="lowStockCount > 0"
      role="status"
      class="flex items-center gap-2.5 rounded-lg border border-[#FDE68A] bg-warning-soft px-4 py-3 text-xs font-medium text-[#78350F] dark:border-[#78350F] dark:text-[#FCD34D]"
    >
      <AlertTriangle class="h-4 w-4 shrink-0" aria-hidden="true" />
      <span>
        Perhatian: terdapat <strong>{{ lowStockCount }}</strong> baris stok gudang pada atau di
        bawah batas minimum.
      </span>
    </div>

    <div
      v-if="feedback"
      :role="feedback.kind === 'error' ? 'alert' : 'status'"
      :class="[
        'flex items-center justify-between gap-3 rounded-md border px-3.5 py-2.5 text-xs font-medium',
        feedback.kind === 'error'
          ? 'border-[#FECACA] bg-danger-soft text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]'
          : 'border-[#BBF7D0] bg-success-soft text-[#14532D] dark:border-[#14532D] dark:text-[#86EFAC]',
      ]"
    >
      <span class="min-w-0">{{ feedback.text }}</span>
      <button
        type="button"
        class="min-h-11 shrink-0 px-1 underline sm:min-h-0"
        @click="feedback = null"
      >
        Tutup
      </button>
    </div>

    <div
      role="tablist"
      aria-label="Submodul inventaris"
      class="flex flex-wrap gap-1 border-b border-border pb-2"
    >
      <button
        v-for="[k, label] in INVENTORY_TABS"
        :key="k"
        type="button"
        role="tab"
        :aria-selected="tab === k"
        :class="[
          'min-h-11 rounded-md px-3 py-1.5 text-xs font-semibold sm:min-h-0',
          tab === k
            ? 'bg-accent text-on-accent'
            : 'bg-surface-subtle text-text-primary hover:bg-surface',
        ]"
        @click="tab = k"
      >
        {{ label }}
      </button>
    </div>

    <template v-if="tab === 'stocks'">
      <TableSkeleton
        v-if="stocksQuery.isLoading.value"
        :columns="6"
        :rows="6"
        label="Memuat stok gudang..."
      />
      <ErrorState
        v-else-if="stocksQuery.isError.value"
        :message="(stocksQuery.error.value as Error).message"
        @retry="() => void stocksQuery.refetch()"
      />
      <DataTable
        v-else
        :data="filteredStocks"
        :columns="stockColumns"
        search-placeholder="Cari SKU atau nama barang..."
        filter-label="Gudang"
        :filter-value="warehouseFilter"
        :filter-options="warehouseFilterOptions"
        :export-config="stockExportConfig"
        @filter-change="(val) => (warehouseFilter = val)"
      >
        <template #empty>
          <EmptyState
            title="Belum ada stok tercatat di gudang"
            description="Tambahkan barang ke katalog lalu catat mutasi stok masuk agar inventaris mulai terpantau."
            :action-label="
              canCreate && items.length > 0
                ? 'Catat Stok Masuk'
                : canCreate
                  ? 'Tambah Barang Pertama'
                  : undefined
            "
            @action="handleEmptyStockAction"
          />
        </template>
      </DataTable>
    </template>

    <template v-else-if="tab === 'catalog'">
      <TableSkeleton
        v-if="itemsQuery.isLoading.value"
        :columns="6"
        :rows="6"
        label="Memuat katalog produk..."
      />
      <ErrorState
        v-else-if="itemsQuery.isError.value"
        :message="(itemsQuery.error.value as Error).message"
        @retry="() => void itemsQuery.refetch()"
      />
      <DataTable
        v-else
        :data="items"
        :columns="catalogColumns"
        search-placeholder="Cari SKU, barcode, atau produk..."
      >
        <template #empty>
          <EmptyState
            title="Katalog barang masih kosong"
            description="Tambahkan master produk atau bahan baku dengan harga HPP dan minimum stok."
            :action-label="canCreate ? 'Tambah Barang' : undefined"
            @action="openItemDrawer"
          />
        </template>
      </DataTable>
    </template>

    <template v-else-if="tab === 'movements'">
      <TableSkeleton
        v-if="movementsQuery.isLoading.value"
        :columns="5"
        :rows="5"
        label="Memuat histori mutasi stok..."
      />
      <ErrorState
        v-else-if="movementsQuery.isError.value"
        :message="(movementsQuery.error.value as Error).message"
        @retry="() => void movementsQuery.refetch()"
      />
      <DataTable
        v-else
        :data="movements"
        :columns="movementColumns"
        search-placeholder="Cari barang, gudang, catatan..."
      >
        <template #empty>
          <EmptyState
            title="Belum ada mutasi stok"
            description="Catat pergerakan barang masuk, keluar, penyesuaian, atau transfer antar gudang."
          />
        </template>
      </DataTable>
    </template>

    <div v-else-if="tab === 'purchasing'" class="space-y-6">
      <div class="grid grid-cols-1 gap-6 lg:grid-cols-2">
        <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="font-display text-sm font-bold text-text-primary">Daftar Gudang</h3>
            <button
              v-if="canCreate"
              type="button"
              class="inline-flex min-h-11 items-center gap-1 rounded-md border border-border-strong bg-surface-subtle px-2.5 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface sm:min-h-0"
              @click="openWhDrawer"
            >
              <Boxes class="h-3.5 w-3.5" aria-hidden="true" />
              Tambah Gudang
            </button>
          </div>

          <p v-if="warehousesQuery.isLoading.value" class="text-xs text-text-secondary">
            Memuat daftar gudang...
          </p>
          <ErrorState
            v-else-if="warehousesQuery.isError.value"
            :message="(warehousesQuery.error.value as Error).message"
            @retry="() => void warehousesQuery.refetch()"
          />
          <p v-else-if="warehouses.length === 0" class="text-xs text-text-secondary">
            Belum ada gudang terdaftar.
          </p>
          <ul v-else class="divide-y divide-border text-sm">
            <li
              v-for="w in warehouses"
              :key="w.id"
              class="flex items-center justify-between gap-2 py-2"
            >
              <div class="min-w-0">
                <p class="font-semibold text-text-primary">{{ w.name }}</p>
                <p class="text-xs text-text-secondary">{{ w.address || 'Alamat belum diisi' }}</p>
              </div>
              <StatusBadge v-if="w.is_default" tone="accent" label="Default" />
            </li>
          </ul>
        </div>

        <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="font-display text-sm font-bold text-text-primary">Direktori Supplier</h3>
            <button
              v-if="canCreate"
              type="button"
              class="inline-flex min-h-11 items-center gap-1 rounded-md border border-border-strong bg-surface-subtle px-2.5 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface sm:min-h-0"
              @click="openSupDrawer"
            >
              <Plus class="h-3.5 w-3.5" aria-hidden="true" />
              Tambah Supplier
            </button>
          </div>

          <p v-if="suppliersQuery.isLoading.value" class="text-xs text-text-secondary">
            Memuat direktori supplier...
          </p>
          <ErrorState
            v-else-if="suppliersQuery.isError.value"
            :message="(suppliersQuery.error.value as Error).message"
            @retry="() => void suppliersQuery.refetch()"
          />
          <p v-else-if="suppliers.length === 0" class="text-xs text-text-secondary">
            Belum ada data supplier terdaftar.
          </p>
          <ul v-else class="divide-y divide-border text-sm">
            <li v-for="s in suppliers" :key="s.id" class="py-2">
              <p class="font-semibold text-text-primary">{{ s.name }}</p>
              <p class="text-xs text-text-secondary">
                {{ [s.phone, s.email, s.address].filter(Boolean).join(' | ') || '-' }}
              </p>
            </li>
          </ul>
        </div>
      </div>

      <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="font-display text-sm font-bold text-text-primary">Purchase Orders</h3>
          <button
            v-if="canCreate"
            type="button"
            :disabled="suppliers.length === 0 || warehouses.length === 0"
            class="inline-flex min-h-11 items-center gap-1 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-0"
            @click="openPoDrawer"
          >
            <Truck class="h-3.5 w-3.5" aria-hidden="true" />
            Buat PO Baru
          </button>
        </div>

        <p v-if="posQuery.isLoading.value" class="text-xs text-text-secondary">
          Memuat daftar Purchase Order...
        </p>
        <ErrorState
          v-else-if="posQuery.isError.value"
          :message="(posQuery.error.value as Error).message"
          @retry="() => void posQuery.refetch()"
        />
        <p v-else-if="pos.length === 0" class="text-xs text-text-secondary">
          Belum ada Purchase Order. Tambahkan minimal 1 supplier lalu buat PO pembelian barang.
        </p>
        <div v-else class="space-y-2">
          <div
            v-for="po in pos"
            :key="po.id"
            class="flex flex-wrap items-center justify-between gap-3 rounded-md border border-border px-3.5 py-2.5 text-sm"
          >
            <div class="min-w-0">
              <p class="font-semibold text-text-primary">
                {{ po.po_number }} - {{ po.supplier_name }}
              </p>
              <p class="text-xs text-text-secondary tabular-nums">
                Tujuan: {{ po.warehouse_name }} | Total: {{ formatRupiah(po.total_amount) }}
              </p>
            </div>
            <div class="flex items-center gap-2">
              <StatusBadge
                :tone="po.status === 'received' ? 'success' : 'warning'"
                :label="po.status.toUpperCase()"
              />
              <button
                v-if="canApprove && po.status === 'ordered'"
                type="button"
                class="min-h-11 rounded border border-border-strong bg-surface-subtle px-2.5 py-1 text-xs font-semibold text-text-primary hover:bg-surface sm:min-h-0"
                @click="openReceiveDrawer(po)"
              >
                Terima Barang
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <SlideOver
      :open="itemDrawerOpen"
      title="Tambah Barang Baru"
      @close="itemDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateItem">
        <p
          v-if="itemFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ itemFormError }}
        </p>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1">
            <label for="item-sku" class="block text-xs font-semibold">Kode SKU</label>
            <input
              id="item-sku"
              v-model="sku"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="item-bc" class="block text-xs font-semibold">Barcode (Opsional)</label>
            <input
              id="item-bc"
              v-model="barcode"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
            />
          </div>
        </div>
        <div class="space-y-1">
          <label for="item-name" class="block text-xs font-semibold">Nama Barang</label>
          <input
            id="item-name"
            v-model="itemName"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1">
            <label for="item-unit" class="block text-xs font-semibold">Satuan</label>
            <input
              id="item-unit"
              v-model="unit"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="item-min" class="block text-xs font-semibold">Minimum Stok</label>
            <input
              id="item-min"
              v-model="minStock"
              type="number"
              min="0"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1">
            <label for="item-cost" class="block text-xs font-semibold">Harga HPP (IDR)</label>
            <input
              id="item-cost"
              v-model="costPrice"
              type="number"
              min="0"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="item-sell" class="block text-xs font-semibold">Harga Jual (IDR)</label>
            <input
              id="item-sell"
              v-model="sellPrice"
              type="number"
              min="0"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>
        </div>
        <div class="space-y-1">
          <label for="item-img" class="block text-xs font-semibold">Foto Produk (Opsional)</label>
          <input
            id="item-img"
            type="file"
            accept="image/*"
            class="block w-full text-xs text-text-secondary"
            @change="handleItemImageChange"
          />
          <p v-if="uploadingImg" class="text-xs text-text-secondary">Mengunggah foto produk...</p>
          <p v-else-if="itemImageKey" class="text-xs text-success">
            Foto tersimpan: {{ itemImageKey }}
          </p>
        </div>
        <button
          type="submit"
          :disabled="createItemMut.isPending.value || uploadingImg"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ createItemMut.isPending.value ? 'Menyimpan...' : 'Simpan Barang' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="moveDrawerOpen"
      title="Catat Mutasi Stok Gudang"
      @close="moveDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateMovement">
        <p
          v-if="moveFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ moveFormError }}
        </p>
        <div class="space-y-1">
          <label for="mv-type" class="block text-xs font-semibold">Tipe Mutasi</label>
          <select
            id="mv-type"
            v-model="moveType"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option value="in">Stok Masuk (IN)</option>
            <option value="out">Stok Keluar (OUT)</option>
            <option value="adjustment">Penyesuaian (+/-)</option>
            <option value="transfer">Transfer Antar Gudang</option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="mv-item" class="block text-xs font-semibold">Barang</label>
          <select
            id="mv-item"
            v-model="moveItemId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option v-for="it in items" :key="it.id" :value="it.id">
              {{ it.sku }} - {{ it.name }}
            </option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="mv-wh" class="block text-xs font-semibold">Gudang</label>
          <select
            id="mv-wh"
            :value="moveWhId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
            @change="handleSourceWarehouseChange"
          >
            <option v-for="w in warehouses" :key="w.id" :value="w.id">{{ w.name }}</option>
          </select>
        </div>
        <div v-if="moveType === 'transfer'" class="space-y-1">
          <label for="mv-target-wh" class="block text-xs font-semibold">Gudang Tujuan</label>
          <select
            id="mv-target-wh"
            v-model="moveTargetWhId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option v-for="w in transferTargetWarehouses" :key="w.id" :value="w.id">
              {{ w.name }}
            </option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="mv-qty" class="block text-xs font-semibold">Jumlah Unit</label>
          <input
            id="mv-qty"
            v-model="moveQty"
            type="number"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="mv-note" class="block text-xs font-semibold">Catatan</label>
          <input
            id="mv-note"
            v-model="moveNote"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="createMoveMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ createMoveMut.isPending.value ? 'Memproses...' : 'Eksekusi Mutasi' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="whDrawerOpen"
      title="Tambah Gudang Baru"
      @close="whDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateWarehouse">
        <p
          v-if="whFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ whFormError }}
        </p>
        <div class="space-y-1">
          <label for="wh-name" class="block text-xs font-semibold">Nama Gudang</label>
          <input
            id="wh-name"
            v-model="whName"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="wh-addr" class="block text-xs font-semibold">Alamat</label>
          <input
            id="wh-addr"
            v-model="whAddr"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="createWhMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ createWhMut.isPending.value ? 'Menyimpan...' : 'Simpan Gudang' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="supDrawerOpen"
      title="Tambah Supplier Baru"
      @close="supDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateSupplier">
        <p
          v-if="supFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ supFormError }}
        </p>
        <div class="space-y-1">
          <label for="sup-name" class="block text-xs font-semibold">Nama Supplier</label>
          <input
            id="sup-name"
            v-model="supName"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="sup-email" class="block text-xs font-semibold">Email</label>
          <input
            id="sup-email"
            v-model="supEmail"
            type="email"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="sup-phone" class="block text-xs font-semibold">Telepon</label>
          <input
            id="sup-phone"
            v-model="supPhone"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="sup-addr" class="block text-xs font-semibold">Alamat</label>
          <input
            id="sup-addr"
            v-model="supAddr"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="createSupMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ createSupMut.isPending.value ? 'Menyimpan...' : 'Simpan Supplier' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="poDrawerOpen"
      title="Buat Purchase Order"
      @close="poDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreatePo">
        <p
          v-if="poFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ poFormError }}
        </p>
        <div class="space-y-1">
          <label for="po-sup" class="block text-xs font-semibold">Supplier</label>
          <select
            id="po-sup"
            v-model="poSupId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option v-for="s in suppliers" :key="s.id" :value="s.id">{{ s.name }}</option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="po-wh" class="block text-xs font-semibold">Gudang Tujuan</label>
          <select
            id="po-wh"
            v-model="poWhId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option v-for="w in warehouses" :key="w.id" :value="w.id">{{ w.name }}</option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="po-amt" class="block text-xs font-semibold">Nilai PO (IDR)</label>
          <input
            id="po-amt"
            v-model="poAmount"
            type="number"
            min="1"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="po-note" class="block text-xs font-semibold">Catatan PO</label>
          <input
            id="po-note"
            v-model="poNote"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="createPoMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ createPoMut.isPending.value ? 'Menyimpan...' : 'Terbitkan PO' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="Boolean(receiveTarget)"
      :title="receiveTarget ? `Terima PO ${receiveTarget.po_number}` : 'Terima PO'"
      @close="receiveTarget = null"
    >
      <form v-if="receiveTarget" class="space-y-4" @submit.prevent="submitReceivePo">
        <p
          v-if="rcvFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ rcvFormError }}
        </p>
        <div class="space-y-1">
          <label for="rcv-item" class="block text-xs font-semibold">
            Item yang Diterima ke {{ receiveTarget.warehouse_name }}
          </label>
          <select
            id="rcv-item"
            v-model="rcvItemId"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option v-for="it in items" :key="it.id" :value="it.id">
              {{ it.sku }} - {{ it.name }}
            </option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="rcv-qty" class="block text-xs font-semibold">Jumlah Diterima</label>
          <input
            id="rcv-qty"
            v-model="rcvQty"
            type="number"
            min="1"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="receivePoMut.isPending.value || !rcvItemId"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ receivePoMut.isPending.value ? 'Memproses...' : 'Konfirmasi Penerimaan PO' }}
        </button>
      </form>
    </SlideOver>
  </div>
</template>
