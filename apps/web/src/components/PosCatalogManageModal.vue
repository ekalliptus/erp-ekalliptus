<script setup lang="ts">
import { parseMoney } from '@ekalliptus/contracts/pos';
import { useMutation, useQueryClient } from '@tanstack/vue-query';
import { ArrowLeft, Package, Pencil, Plus, Search, Trash2, Wrench } from 'lucide-vue-next';
import { computed, ref, watch } from 'vue';
import SlideOver from './SlideOver.vue';
import {
  erpApi,
  type PosCatalogItemType,
  type PosCatalogProduct,
  type Warehouse,
} from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';

const props = defineProps<{
  open: boolean;
  products: PosCatalogProduct[];
  warehouses: Warehouse[];
  activeWarehouseId: string;
}>();

const emit = defineEmits<{
  (event: 'close'): void;
  (event: 'notice', kind: 'success' | 'error', text: string): void;
}>();

const qc = useQueryClient();

type ModalMode = 'list' | 'form';
type FilterType = 'all' | PosCatalogItemType;

const mode = ref<ModalMode>('list');
const searchQuery = ref('');
const typeFilter = ref<FilterType>('all');
const editingItem = ref<PosCatalogProduct | null>(null);
const confirmDeleteId = ref<string | null>(null);

// Form fields
const itemType = ref<PosCatalogItemType>('service');
const nameRaw = ref('');
const sellPriceRaw = ref('');
const costPriceRaw = ref('');
const unitRaw = ref('jasa');
const allowCustomPrice = ref(true);
const skuRaw = ref('');
const barcodeRaw = ref('');
const stockRaw = ref('0');
const minStockRaw = ref('0');
const formError = ref<string | null>(null);

const warehouseName = computed(
  () => props.warehouses.find((w) => w.id === props.activeWarehouseId)?.name ?? 'Gudang Utama',
);

const stockOf = (p: PosCatalogProduct) =>
  props.activeWarehouseId ? (p.stocks_by_warehouse[props.activeWarehouseId] ?? 0) : p.total_stock;

const filteredProducts = computed(() => {
  const q = searchQuery.value.trim().toLowerCase();
  return props.products.filter((p) => {
    const pType: PosCatalogItemType = p.item_type === 'service' ? 'service' : 'product';
    if (typeFilter.value !== 'all' && pType !== typeFilter.value) return false;
    if (!q) return true;
    return (
      p.name.toLowerCase().includes(q) ||
      p.sku.toLowerCase().includes(q) ||
      (p.barcode ?? '').toLowerCase().includes(q)
    );
  });
});

function selectType(nextType: PosCatalogItemType) {
  const prevType = itemType.value;
  itemType.value = nextType;
  if (!editingItem.value && prevType !== nextType) {
    if (nextType === 'service') {
      if (!unitRaw.value.trim() || unitRaw.value.trim() === 'pcs') unitRaw.value = 'jasa';
      allowCustomPrice.value = true;
    } else {
      if (!unitRaw.value.trim() || unitRaw.value.trim() === 'jasa') unitRaw.value = 'pcs';
      allowCustomPrice.value = false;
    }
  }
}

function openCreateForm() {
  editingItem.value = null;
  itemType.value = 'service';
  nameRaw.value = '';
  sellPriceRaw.value = '';
  costPriceRaw.value = '';
  unitRaw.value = 'jasa';
  allowCustomPrice.value = true;
  skuRaw.value = '';
  barcodeRaw.value = '';
  stockRaw.value = '0';
  minStockRaw.value = '0';
  formError.value = null;
  confirmDeleteId.value = null;
  mode.value = 'form';
}

function openEditForm(item: PosCatalogProduct) {
  editingItem.value = item;
  itemType.value = item.item_type === 'service' ? 'service' : 'product';
  nameRaw.value = item.name;
  sellPriceRaw.value = item.sell_price;
  costPriceRaw.value = item.cost_price === '0' ? '' : item.cost_price;
  unitRaw.value = item.unit;
  allowCustomPrice.value = Boolean(item.allow_custom_price);
  skuRaw.value = item.sku;
  barcodeRaw.value = item.barcode ?? '';
  stockRaw.value = String(stockOf(item));
  minStockRaw.value = String(item.min_stock ?? 0);
  formError.value = null;
  confirmDeleteId.value = null;
  mode.value = 'form';
}

function backToList() {
  mode.value = 'list';
  editingItem.value = null;
  formError.value = null;
}

const saveMut = useMutation({
  mutationFn: async () => {
    const cleanName = nameRaw.value.trim();
    if (cleanName.length < 2) {
      throw new Error('Nama produk/jasa minimal 2 karakter.');
    }
    const cleanSell = parseMoney(sellPriceRaw.value);
    if (!cleanSell || cleanSell <= 0) {
      throw new Error('Harga patokan fixed harus lebih dari Rp 0.');
    }
    const cleanCost = costPriceRaw.value.trim() ? parseMoney(costPriceRaw.value) : 0;
    if (cleanCost === null || cleanCost < 0) {
      throw new Error('Harga modal harus berupa angka >= 0.');
    }
    const cleanUnit = unitRaw.value.trim() || (itemType.value === 'service' ? 'jasa' : 'pcs');
    const cleanBarcode = barcodeRaw.value.trim() || null;
    const cleanSku = skuRaw.value.trim();

    if (editingItem.value) {
      const stockNum =
        itemType.value === 'product'
          ? Math.max(0, Number.parseInt(stockRaw.value.trim() || '0', 10) || 0)
          : undefined;
      const minStockNum =
        itemType.value === 'product'
          ? Math.max(0, Number.parseInt(minStockRaw.value.trim() || '0', 10) || 0)
          : 0;
      return erpApi.finance.updatePosCatalogItem(editingItem.value.id, {
        name: cleanName,
        item_type: itemType.value,
        sell_price: cleanSell,
        cost_price: cleanCost,
        unit: cleanUnit,
        allow_custom_price: allowCustomPrice.value,
        ...(cleanSku ? { sku: cleanSku } : {}),
        barcode: cleanBarcode,
        min_stock: minStockNum,
        ...(stockNum !== undefined
          ? {
              stock_qty: stockNum,
              warehouse_id: props.activeWarehouseId || null,
            }
          : {}),
      });
    }

    const initialStock =
      itemType.value === 'product'
        ? Math.max(0, Number.parseInt(stockRaw.value.trim() || '0', 10) || 0)
        : 0;
    const minStock =
      itemType.value === 'product'
        ? Math.max(0, Number.parseInt(minStockRaw.value.trim() || '0', 10) || 0)
        : 0;
    return erpApi.finance.createPosCatalogItem({
      name: cleanName,
      item_type: itemType.value,
      sell_price: cleanSell,
      cost_price: cleanCost,
      unit: cleanUnit,
      allow_custom_price: allowCustomPrice.value,
      sku: cleanSku || null,
      barcode: cleanBarcode,
      min_stock: minStock,
      initial_stock: initialStock,
      warehouse_id: initialStock > 0 ? props.activeWarehouseId || null : null,
    });
  },
  onSuccess: async (res) => {
    formError.value = null;
    await Promise.all([
      qc.invalidateQueries({ queryKey: ['finance'] }),
      qc.invalidateQueries({ queryKey: ['inventory'] }),
    ]);
    const label = editingItem.value ? 'diperbarui' : 'ditambahkan';
    emit('notice', 'success', `${res.item.name} berhasil ${label} di katalog.`);
    backToList();
  },
  onError: (err: unknown) => {
    formError.value = err instanceof Error ? err.message : 'Gagal menyimpan item katalog.';
  },
});

const deleteMut = useMutation({
  mutationFn: (id: string) => erpApi.finance.deletePosCatalogItem(id),
  onSuccess: async (res) => {
    confirmDeleteId.value = null;
    await Promise.all([
      qc.invalidateQueries({ queryKey: ['finance'] }),
      qc.invalidateQueries({ queryKey: ['inventory'] }),
    ]);
    emit(
      'notice',
      'success',
      res.mode === 'archived'
        ? 'Item diarsipkan agar riwayat transaksi dan stok tetap terjaga.'
        : 'Item katalog berhasil dihapus permanen.',
    );
  },
  onError: (err: unknown) => {
    emit('notice', 'error', err instanceof Error ? err.message : 'Gagal menghapus item katalog.');
  },
});

watch(
  () => props.open,
  (isOpen) => {
    if (!isOpen) {
      confirmDeleteId.value = null;
      formError.value = null;
      mode.value = 'list';
      editingItem.value = null;
    }
  },
);

function handleClose() {
  if (saveMut.isPending.value || deleteMut.isPending.value) return;
  emit('close');
}
</script>

<template>
  <SlideOver
    data-pos-catalog-modal
    :open="open"
    title="Kelola Katalog Produk & Jasa"
    subtitle="Khusus Owner: atur jasa layanan tanpa stok dan produk fisik beserta harga patokan."
    size="lg"
    @close="handleClose"
  >
    <div v-if="mode === 'list'" class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="relative min-w-[180px] flex-1">
          <Search
            class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-text-muted"
            aria-hidden="true"
          />
          <input
            v-model="searchQuery"
            type="search"
            placeholder="Cari nama, SKU, atau barcode..."
            aria-label="Cari item katalog"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface pl-9 pr-3 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>
        <button
          type="button"
          class="inline-flex min-h-11 items-center gap-1.5 rounded-xl bg-accent px-4 text-sm font-semibold text-on-accent hover:bg-accent-hover"
          @click="openCreateForm"
        >
          <Plus class="h-4 w-4" aria-hidden="true" />
          Tambah Produk / Jasa
        </button>
      </div>

      <div class="flex flex-wrap gap-2" role="group" aria-label="Filter tipe katalog">
        <button
          v-for="tabOpt in [
            { id: 'all', label: 'Semua' },
            { id: 'service', label: 'Jasa / Layanan' },
            { id: 'product', label: 'Produk Fisik' },
          ]"
          :key="tabOpt.id"
          type="button"
          class="min-h-11 rounded-full border px-3.5 text-xs font-semibold transition-colors"
          :class="
            typeFilter === tabOpt.id
              ? 'border-accent bg-accent text-on-accent'
              : 'border-border-strong bg-surface text-text-secondary hover:text-text-primary'
          "
          @click="typeFilter = tabOpt.id as FilterType"
        >
          {{ tabOpt.label }}
        </button>
      </div>

      <p
        v-if="filteredProducts.length === 0"
        class="rounded-xl border border-dashed border-border p-6 text-center text-sm text-text-secondary"
      >
        Belum ada item yang cocok. Tekan "Tambah Produk / Jasa" untuk membuat item baru.
      </p>

      <ul v-else class="divide-y divide-border rounded-xl border border-border bg-surface">
        <li
          v-for="item in filteredProducts"
          :key="item.id"
          class="flex flex-col gap-2.5 p-3.5 sm:flex-row sm:items-center sm:justify-between"
        >
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <span
                class="inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] font-semibold"
                :class="
                  item.item_type === 'service'
                    ? 'bg-accent-soft text-accent'
                    : 'bg-surface-subtle text-text-secondary'
                "
              >
                <Wrench v-if="item.item_type === 'service'" class="h-3 w-3" aria-hidden="true" />
                <Package v-else class="h-3 w-3" aria-hidden="true" />
                {{ item.item_type === 'service' ? 'Jasa' : 'Produk' }}
              </span>
              <span
                v-if="item.allow_custom_price"
                class="rounded-md bg-warning-soft px-2 py-0.5 text-[11px] font-semibold text-warning"
              >
                + Custom
              </span>
              <span class="font-mono text-[11px] text-text-muted">{{ item.sku }}</span>
            </div>
            <p class="break-words text-sm font-semibold text-text-primary">{{ item.name }}</p>
            <p class="text-xs tabular-nums text-text-secondary">
              Patokan: <span class="font-mono font-bold text-text-primary">{{ formatRupiah(item.sell_price) }}</span> / {{ item.unit }}
              <template v-if="item.item_type !== 'service'">
                · Stok: {{ stockOf(item) }}
              </template>
            </p>
          </div>

          <div class="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              data-pos-edit-item
              :aria-label="`Edit ${item.name}`"
              class="inline-flex min-h-11 items-center gap-1 rounded-lg border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent"
              @click="openEditForm(item)"
            >
              <Pencil class="h-3.5 w-3.5" aria-hidden="true" />
              Edit
            </button>

            <template v-if="confirmDeleteId === item.id">
              <button
                type="button"
                :disabled="deleteMut.isPending.value"
                class="inline-flex min-h-11 items-center rounded-lg bg-[#B91C1C] px-3 text-xs font-semibold text-white hover:opacity-90 disabled:opacity-50"
                @click="deleteMut.mutate(item.id)"
              >
                {{ deleteMut.isPending.value ? 'Menghapus...' : 'Konfirmasi Hapus' }}
              </button>
              <button
                type="button"
                class="inline-flex min-h-11 items-center rounded-lg border border-border-strong px-2.5 text-xs font-semibold text-text-secondary hover:text-text-primary"
                @click="confirmDeleteId = null"
              >
                Batal
              </button>
            </template>
            <button
              v-else
              type="button"
              data-pos-delete-item
              :aria-label="`Hapus ${item.name}`"
              class="inline-flex h-11 w-11 items-center justify-center rounded-lg border border-border text-text-secondary hover:border-danger hover:bg-danger-soft hover:text-danger"
              @click="confirmDeleteId = item.id"
            >
              <Trash2 class="h-4 w-4" aria-hidden="true" />
            </button>
          </div>
        </li>
      </ul>
    </div>

    <form v-else class="space-y-4" @submit.prevent="saveMut.mutate()">
      <button
        type="button"
        class="inline-flex min-h-11 items-center gap-1.5 rounded-lg px-2 text-xs font-semibold text-text-secondary hover:bg-surface-subtle hover:text-text-primary"
        @click="backToList"
      >
        <ArrowLeft class="h-4 w-4" aria-hidden="true" />
        Kembali ke daftar katalog
      </button>

      <div class="space-y-1.5">
        <span class="block text-xs font-semibold text-text-primary">Jenis Item</span>
        <div class="grid grid-cols-2 gap-2">
          <button
            type="button"
            class="flex min-h-11 items-center justify-center gap-2 rounded-xl border px-3 text-sm font-semibold transition-colors"
            :class="
              itemType === 'service'
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-border-strong bg-surface text-text-secondary hover:text-text-primary'
            "
            @click="selectType('service')"
          >
            <Wrench class="h-4 w-4" aria-hidden="true" />
            Jasa / Layanan
          </button>
          <button
            type="button"
            class="flex min-h-11 items-center justify-center gap-2 rounded-xl border px-3 text-sm font-semibold transition-colors"
            :class="
              itemType === 'product'
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-border-strong bg-surface text-text-secondary hover:text-text-primary'
            "
            @click="selectType('product')"
          >
            <Package class="h-4 w-4" aria-hidden="true" />
            Produk Fisik
          </button>
        </div>
      </div>

      <div class="space-y-1.5">
        <label for="pos-manage-name" class="block text-xs font-semibold text-text-primary">
          Nama Produk / Jasa
        </label>
        <input
          id="pos-manage-name"
          v-model="nameRaw"
          type="text"
          maxlength="140"
          placeholder="Contoh: Jasa Service HP / Kabel Type-C"
          class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
        />
      </div>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div class="space-y-1.5">
          <label for="pos-manage-sell-price" class="block text-xs font-semibold text-text-primary">
            Harga Patokan Fixed (Rp)
          </label>
          <input
            id="pos-manage-sell-price"
            v-model="sellPriceRaw"
            type="text"
            inputmode="numeric"
            placeholder="75000"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm font-semibold text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>
        <div class="space-y-1.5">
          <label for="pos-manage-unit" class="block text-xs font-semibold text-text-primary">
            Satuan
          </label>
          <input
            id="pos-manage-unit"
            v-model="unitRaw"
            type="text"
            maxlength="32"
            placeholder="jasa / pcs"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>
      </div>

      <label
        for="pos-manage-custom-price"
        class="flex min-h-11 cursor-pointer items-start gap-3 rounded-xl border border-border bg-surface-subtle p-3"
      >
        <input
          id="pos-manage-custom-price"
          v-model="allowCustomPrice"
          type="checkbox"
          class="mt-0.5 h-5 w-5 rounded border-border-strong accent-accent"
        />
        <span class="text-xs leading-relaxed text-text-secondary">
          <strong class="block text-sm font-semibold text-text-primary">
            Izinkan biaya tambahan custom di kasir
          </strong>
          Kasir dapat menambahkan biaya sparepart/tambahan di atas harga patokan fixed (contoh: harga baterai + jasa service).
        </span>
      </label>

      <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div class="space-y-1.5">
          <label for="pos-manage-cost-price" class="block text-xs font-semibold text-text-primary">
            Harga Modal (Opsional)
          </label>
          <input
            id="pos-manage-cost-price"
            v-model="costPriceRaw"
            type="text"
            inputmode="numeric"
            placeholder="0"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>
        <div class="space-y-1.5">
          <label for="pos-manage-sku" class="block text-xs font-semibold text-text-primary">
            SKU (Otomatis jika kosong)
          </label>
          <input
            id="pos-manage-sku"
            v-model="skuRaw"
            type="text"
            maxlength="64"
            placeholder="Auto: SVC- / PRD-"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>
      </div>

      <template v-if="itemType === 'product'">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <div class="space-y-1.5">
            <label for="pos-manage-stock" class="block text-xs font-semibold text-text-primary">
              {{ editingItem ? `Stok (${warehouseName})` : `Stok Awal (${warehouseName})` }}
            </label>
            <input
              id="pos-manage-stock"
              v-model="stockRaw"
              type="number"
              min="0"
              class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm text-text-primary focus:border-accent"
            />
          </div>
          <div class="space-y-1.5">
            <label for="pos-manage-min-stock" class="block text-xs font-semibold text-text-primary">
              Stok Minimum
            </label>
            <input
              id="pos-manage-min-stock"
              v-model="minStockRaw"
              type="number"
              min="0"
              class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm text-text-primary focus:border-accent"
            />
          </div>
          <div class="space-y-1.5">
            <label for="pos-manage-barcode" class="block text-xs font-semibold text-text-primary">
              Barcode (Opsional)
            </label>
            <input
              id="pos-manage-barcode"
              v-model="barcodeRaw"
              type="text"
              maxlength="64"
              placeholder="Opsional"
              class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
            />
          </div>
        </div>
      </template>

      <p
        v-if="formError"
        role="alert"
        class="rounded-xl border border-danger/30 bg-danger-soft px-3.5 py-2.5 text-xs font-semibold text-danger"
      >
        {{ formError }}
      </p>

      <div class="flex items-center gap-2 pt-2">
        <button
          type="button"
          :disabled="saveMut.isPending.value"
          class="min-h-11 flex-1 rounded-xl border border-border-strong bg-surface px-4 text-sm font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
          @click="backToList"
        >
          Batal
        </button>
        <button
          type="submit"
          :disabled="saveMut.isPending.value"
          class="min-h-11 flex-[2] rounded-xl bg-accent px-4 text-sm font-bold text-on-accent hover:bg-accent-hover disabled:opacity-50"
        >
          {{
            saveMut.isPending.value
              ? 'Menyimpan...'
              : editingItem
                ? 'Simpan Perubahan'
                : 'Simpan Item'
          }}
        </button>
      </div>
    </form>
  </SlideOver>
</template>
