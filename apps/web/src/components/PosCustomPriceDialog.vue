<script setup lang="ts">
import {
  computeCatalogUnitPrice,
  formatCatalogLineName,
  parseMoney,
} from '@ekalliptus/contracts/pos';
import { Wrench, X } from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { formatRupiah } from '../lib/format.ts';

const props = withDefaults(
  defineProps<{
    name: string;
    basePrice: number;
    unit: string;
    initialAddon?: number;
    initialNote?: string;
    mode?: 'add' | 'edit';
  }>(),
  {
    initialAddon: 0,
    initialNote: '',
    mode: 'add',
  },
);

const emit = defineEmits<{
  (event: 'close'): void;
  (
    event: 'confirm',
    payload: {
      extraPrice: number;
      addonNote: string;
      unitPrice: number;
      itemName: string;
    },
  ): void;
}>();

const amountRef = ref<HTMLInputElement | null>(null);
const addonRaw = ref(props.initialAddon > 0 ? String(props.initialAddon) : '');
const noteRaw = ref(props.initialNote);

const parsedExtra = computed<number | null>(() => {
  const trimmed = addonRaw.value.trim();
  if (!trimmed) return 0;
  return parseMoney(trimmed);
});

const extraAmount = computed(() => parsedExtra.value ?? 0);
const invalidExtra = computed(() => parsedExtra.value === null);
const totalUnitPrice = computed(() =>
  computeCatalogUnitPrice(props.basePrice, extraAmount.value),
);
const previewLineName = computed(() =>
  formatCatalogLineName(props.name, noteRaw.value),
);

function submit() {
  if (invalidExtra.value) return;
  emit('confirm', {
    extraPrice: extraAmount.value,
    addonNote: noteRaw.value.trim(),
    unitPrice: totalUnitPrice.value,
    itemName: previewLineName.value,
  });
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault();
    emit('close');
  }
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  window.setTimeout(() => amountRef.value?.focus(), 20);
});

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/60 sm:items-center sm:p-6"
    role="dialog"
    aria-modal="true"
    aria-labelledby="pos-custom-price-title"
    data-pos-custom-price-dialog
    @click.self="emit('close')"
  >
    <div class="flex max-h-[92dvh] w-full max-w-md flex-col rounded-t-2xl border border-border bg-surface shadow-2xl sm:rounded-2xl">
      <header class="flex items-center justify-between gap-3 border-b border-border px-4 py-3 sm:px-5">
        <div class="min-w-0">
          <p class="text-xs font-medium text-text-secondary">
            {{ mode === 'edit' ? 'Ubah Biaya Tambahan' : 'Patokan + Biaya Tambahan' }}
          </p>
          <h2 id="pos-custom-price-title" class="flex items-center gap-2 truncate text-base font-bold text-text-primary sm:text-lg">
            <Wrench class="h-4 w-4 shrink-0 text-accent" aria-hidden="true" />
            <span class="truncate">{{ name }}</span>
          </h2>
        </div>
        <button
          type="button"
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary"
          aria-label="Tutup dialog harga"
          @click="emit('close')"
        >
          <X class="h-5 w-5" aria-hidden="true" />
        </button>
      </header>

      <form class="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-4 sm:px-5" @submit.prevent="submit">
        <div class="flex items-baseline justify-between gap-3 rounded-xl border border-border bg-surface-subtle px-3.5 py-2.5">
          <div>
            <p class="text-xs font-medium text-text-secondary">Harga patokan (fixed)</p>
            <p class="text-[11px] text-text-muted">per {{ unit }}</p>
          </div>
          <p class="font-mono text-lg font-bold tabular-nums text-text-primary">
            {{ formatRupiah(basePrice) }}
          </p>
        </div>

        <div class="space-y-1.5">
          <label for="pos-addon-amount" class="block text-xs font-semibold text-text-primary sm:text-sm">
            Biaya tambahan custom (Rp)
          </label>
          <input
            id="pos-addon-amount"
            ref="amountRef"
            v-model="addonRaw"
            type="text"
            inputmode="numeric"
            placeholder="0 (kosongkan jika hanya harga patokan)"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 font-mono text-base font-semibold text-text-primary placeholder:font-sans placeholder:text-xs placeholder:font-normal placeholder:text-text-muted focus:border-accent"
          />
          <p v-if="invalidExtra" class="text-xs font-medium text-danger" role="alert">
            Masukkan nominal angka non-negatif yang valid (contoh: 150000).
          </p>
        </div>

        <div class="space-y-1.5">
          <label for="pos-addon-note" class="block text-xs font-semibold text-text-primary sm:text-sm">
            Keterangan tambahan / sparepart (opsional)
          </label>
          <input
            id="pos-addon-note"
            v-model="noteRaw"
            type="text"
            maxlength="80"
            placeholder="Contoh: Baterai ori / SSD 256GB"
            class="h-11 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          />
        </div>

        <div class="rounded-xl border border-accent/30 bg-accent-soft px-3.5 py-3">
          <div class="flex items-baseline justify-between gap-2">
            <span class="text-xs font-semibold text-text-secondary sm:text-sm">
              Total per {{ unit }}
            </span>
            <span class="font-mono text-2xl font-bold tabular-nums text-text-primary">
              {{ formatRupiah(totalUnitPrice) }}
            </span>
          </div>
          <p class="mt-1 text-xs tabular-nums text-text-secondary">
            Patokan {{ formatRupiah(basePrice) }} + Tambahan {{ formatRupiah(extraAmount) }}
          </p>
          <p v-if="noteRaw.trim()" class="mt-1 truncate text-xs font-medium text-text-primary">
            Di struk: {{ previewLineName }}
          </p>
        </div>

        <div class="flex items-center gap-2 pt-1">
          <button
            type="button"
            class="flex min-h-11 flex-1 items-center justify-center rounded-xl border border-border-strong bg-surface px-4 text-sm font-semibold text-text-primary hover:bg-surface-subtle"
            @click="emit('close')"
          >
            Batal
          </button>
          <button
            type="submit"
            :disabled="invalidExtra"
            class="flex min-h-12 flex-[2] items-center justify-center rounded-xl bg-accent px-4 text-sm font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
          >
            {{ mode === 'edit' ? 'Simpan Perubahan' : 'Tambah ke Keranjang' }}
          </button>
        </div>
      </form>
    </div>
  </div>
</template>
