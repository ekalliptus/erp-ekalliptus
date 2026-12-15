<script setup lang="ts">
import { defaultOptionIds } from '@ekalliptus/contracts/service-pricing';
import { computed, onMounted, onUnmounted, ref } from 'vue';
import type { PosCatalogProduct } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import {
  chooseOption,
  formatDuration,
  optionBadge,
  optionUnavailable,
  parseRupiah,
  priceLine,
  toServiceDefinition,
  type ServiceLine,
} from '../lib/serviceOrders.ts';

const props = withDefaults(
  defineProps<{
    product: PosCatalogProduct;
    basis: 'base' | 'base_and_fixed';
    /** Products that can be fitted on the job. */
    parts: PosCatalogProduct[];
    initial?: ServiceLine | null;
    mode?: 'add' | 'edit';
  }>(),
  {
    initial: null,
    mode: 'add',
  },
);

const emit = defineEmits<{
  (event: 'close'): void;
  (event: 'confirm', line: ServiceLine): void;
  (event: 'diagnosis', line: ServiceLine): void;
}>();

const def = computed(() => toServiceDefinition(props.product));
const optionIds = ref<string[]>([...(props.initial?.option_ids ?? defaultOptionIds(def.value))]);
const ownPart = ref(props.initial?.customer_supplied_part ?? false);
const noteRaw = ref(props.initial?.technician_note ?? '');
const fitted = ref<ServiceLine['parts']>([...(props.initial?.parts ?? [])]);
const partPick = ref('');
const dialogRef = ref<HTMLElement | null>(null);

const line = computed<ServiceLine>(() => ({
  service_id: props.product.id,
  option_ids: optionIds.value,
  customer_supplied_part: ownPart.value,
  technician_note: noteRaw.value,
  parts: ownPart.value ? [] : fitted.value,
}));
const priced = computed(() => priceLine(def.value, line.value, props.basis));
/** What the receipt will spell out: each option that moves the price. */
const changes = computed(() => (priced.value.ok ? priced.value.price.modifiers.filter((m) => m.price_delta !== 0) : []));
const partOptions = computed(() => props.parts.filter((p) => p.item_type !== 'service' && Number(p.sell_price) > 0));

function tap(group: { id: string; code?: string; selection: string; max_select: number | null; options: Array<{ id: string }> }, optionId: string) {
  optionIds.value = chooseOption(def.value, optionIds.value, group.code ?? group.id, optionId);
}

function addPart() {
  const product = partOptions.value.find((p) => p.id === partPick.value);
  if (!product) return;
  const existing = fitted.value.find((part) => part.inventory_item_id === product.id);
  fitted.value = existing
    ? fitted.value.map((part) => (part.inventory_item_id === product.id ? { ...part, qty: part.qty + 1 } : part))
    : [
        ...fitted.value,
        { inventory_item_id: product.id, name: product.name, qty: 1, unit_price: parseRupiah(product.sell_price) },
      ];
  partPick.value = '';
}

function setPartQty(id: string, qty: number) {
  fitted.value = fitted.value
    .map((part) => (part.inventory_item_id === id ? { ...part, qty } : part))
    .filter((part) => part.qty > 0);
}

function finish(event: 'confirm' | 'diagnosis') {
  if (!priced.value.ok || noteRaw.value.length > 500) return;
  if (event === 'diagnosis') emit('diagnosis', line.value);
  else emit('confirm', line.value);
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault();
    emit('close');
  }
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  // The first option that can be picked: the cashier confirms the defaults with Enter.
  window.setTimeout(() => dialogRef.value?.querySelector<HTMLElement>('input:not(:disabled)')?.focus(), 20);
});

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <div
    ref="dialogRef"
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/60 sm:items-center sm:p-6"
    role="dialog"
    aria-modal="true"
    aria-labelledby="pos-service-title"
    data-pos-service-dialog
    @click.self="emit('close')"
  >
    <div class="flex max-h-[94dvh] w-full max-w-2xl flex-col rounded-t-2xl border border-border bg-surface shadow-2xl sm:rounded-2xl">
      <header class="flex items-center justify-between gap-3 border-b border-border px-4 py-3 sm:px-5">
        <div class="min-w-0">
          <p class="text-xs font-medium text-text-secondary">Jasa dasar {{ formatRupiah(def.base_price) }}</p>
          <h2 id="pos-service-title" class="truncate text-base font-bold text-text-primary sm:text-lg">{{ product.name }}</h2>
        </div>
        <button
          type="button"
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary"
          aria-label="Tutup dialog opsi jasa"
          @click="emit('close')"
        >
          <svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
        </button>
      </header>

      <form class="min-h-0 flex-1 space-y-4 overflow-y-auto px-4 py-4 sm:px-5" @submit.prevent="finish('confirm')">
        <fieldset
          v-for="group in def.modifier_groups"
          :key="group.id"
          class="space-y-2"
          :aria-describedby="`${group.id}-hint`"
        >
          <legend class="flex w-full items-baseline justify-between gap-2 text-sm font-semibold text-text-primary">
            <span>{{ group.name }}</span>
            <span :id="`${group.id}-hint`" class="text-xs font-normal text-text-muted">
              {{ group.required ? 'Wajib' : 'Opsional' }}
            </span>
          </legend>
          <div
            class="grid grid-cols-1 gap-2 sm:grid-cols-2"
            :role="group.selection === 'single' ? 'radiogroup' : 'group'"
            :aria-label="group.name"
          >
            <label
              v-for="option in group.options"
              :key="option.id"
              class="flex min-h-12 items-center justify-between gap-3 rounded-xl border px-3.5 py-2.5 text-sm transition-colors"
              :class="[
                optionIds.includes(option.id) ? 'border-accent bg-accent-soft text-text-primary' : 'border-border-strong bg-surface text-text-primary hover:border-accent',
                optionUnavailable(group, optionIds, option.id) ? 'cursor-not-allowed opacity-45' : 'cursor-pointer',
              ]"
              :data-option="option.id"
            >
              <input
                class="sr-only"
                :type="group.selection === 'single' ? 'radio' : 'checkbox'"
                :name="group.id"
                :value="option.id"
                :checked="optionIds.includes(option.id)"
                :disabled="optionUnavailable(group, optionIds, option.id)"
                @change="tap(group, option.id)"
              />
              <span class="min-w-0 flex-1">{{ option.name }}</span>
              <span
                class="shrink-0 rounded-md px-2 py-0.5 font-mono text-xs font-semibold tabular-nums"
                :class="option.is_default ? 'bg-surface-subtle text-text-secondary' : 'bg-accent text-on-accent'"
              >
                {{ optionBadge(def, option) }}
              </span>
            </label>
          </div>
        </fieldset>

        <section class="space-y-2" aria-label="Sparepart">
          <button
            type="button"
            role="switch"
            :aria-checked="ownPart"
            data-action="own-part"
            class="flex min-h-12 w-full items-center justify-between gap-3 rounded-xl border border-border-strong bg-surface px-3.5 text-left text-sm font-semibold text-text-primary"
            @click="ownPart = !ownPart"
          >
            <span>Sparepart dari customer</span>
            <span class="rounded-md px-2 py-0.5 text-xs font-semibold" :class="ownPart ? 'bg-accent text-on-accent' : 'bg-surface-subtle text-text-secondary'">
              {{ ownPart ? 'Ya, tanpa sparepart toko' : 'Tidak' }}
            </span>
          </button>
          <p v-if="ownPart" class="text-xs text-text-secondary">Jasa ini dicatat tanpa sparepart dari toko.</p>
          <ul v-else class="space-y-1.5" aria-label="Sparepart yang dipasang">
            <li
              v-for="part in fitted"
              :key="part.inventory_item_id"
              class="flex items-center justify-between gap-2 rounded-lg bg-surface-subtle px-3 py-2 text-sm text-text-primary"
            >
              <span class="min-w-0 flex-1 truncate">{{ part.name }}</span>
              <span class="flex items-center gap-1" role="group" :aria-label="`Jumlah ${part.name}`">
                <button type="button" class="flex h-11 w-11 items-center justify-center rounded-lg border border-border-strong" :aria-label="`Kurangi ${part.name}`" @click="setPartQty(part.inventory_item_id, part.qty - 1)">−</button>
                <span class="w-8 text-center font-semibold tabular-nums">{{ part.qty }}</span>
                <button type="button" class="flex h-11 w-11 items-center justify-center rounded-lg border border-border-strong" :aria-label="`Tambah ${part.name}`" @click="setPartQty(part.inventory_item_id, part.qty + 1)">+</button>
              </span>
              <span class="w-24 text-right font-mono text-xs tabular-nums">{{ formatRupiah(part.qty * part.unit_price) }}</span>
            </li>
          </ul>
          <div v-if="!ownPart" class="flex gap-2">
            <select v-model="partPick" class="h-12 min-w-0 flex-1 rounded-xl border border-border-strong bg-surface px-3 text-sm text-text-primary" aria-label="Pilih sparepart">
              <option value="">Tambah sparepart…</option>
              <option v-for="p in partOptions" :key="p.id" :value="p.id">{{ p.name }} ({{ formatRupiah(p.sell_price) }})</option>
            </select>
            <button type="button" class="h-12 rounded-xl border border-border-strong px-4 text-sm font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50" :disabled="!partPick" @click="addPart">Tambah</button>
          </div>
        </section>

        <div class="space-y-1.5">
          <label for="pos-service-note" class="block text-xs font-semibold text-text-primary sm:text-sm">Catatan teknisi (opsional)</label>
          <textarea
            id="pos-service-note"
            v-model="noteRaw"
            rows="2"
            maxlength="500"
            placeholder="Contoh: tombol A, S, D mati; konektor longgar"
            class="w-full rounded-xl border border-border-strong bg-surface px-3.5 py-2.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"
          ></textarea>
        </div>

        <footer class="sticky bottom-0 -mx-4 space-y-2 border-t border-border bg-surface px-4 py-3 sm:-mx-5 sm:px-5">
          <ul v-if="changes.length" class="space-y-0.5 text-xs text-text-secondary">
            <li v-for="modifier in changes" :key="modifier.option_id" class="flex justify-between gap-3">
              <span class="min-w-0 truncate">{{ modifier.option_name }}</span>
              <span class="font-mono tabular-nums">{{ modifier.price_delta < 0 ? '-' : '+' }}{{ formatRupiah(Math.abs(modifier.price_delta)) }}</span>
            </li>
          </ul>
          <div class="flex items-baseline justify-between gap-2">
            <span class="text-sm font-semibold text-text-secondary">
              Jasa {{ formatRupiah(priced.ok ? priced.laborPrice : 0) }}
              <span v-if="priced.ok && priced.partsTotal > 0" class="text-xs font-normal">+ sparepart {{ formatRupiah(priced.partsTotal) }}</span>
            </span>
            <span class="font-mono text-2xl font-bold tabular-nums text-text-primary">{{ formatRupiah(priced.ok ? priced.total : 0) }}</span>
          </div>
          <p v-if="priced.ok" class="text-xs text-text-secondary">Estimasi pengerjaan {{ formatDuration(priced.price.minutes, 'long') }}</p>
          <p v-else class="text-xs font-medium text-danger" role="alert">{{ priced.error }}</p>
          <div class="flex items-center gap-2 pt-1">
            <button
              v-if="mode === 'add' && product.diagnosis_required"
              type="button"
              data-action="diagnosis"
              class="flex min-h-12 flex-1 items-center justify-center rounded-xl border border-border-strong bg-surface px-3 text-sm font-semibold text-text-primary hover:bg-surface-subtle"
              @click="finish('diagnosis')"
            >
              Tunggu Diagnosa
            </button>
            <button
              type="submit"
              data-action="add"
              :disabled="!priced.ok"
              class="flex min-h-12 flex-[2] items-center justify-center rounded-xl bg-accent px-4 text-sm font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
            >
              {{ mode === 'edit' ? 'Simpan' : 'Tambah' }} {{ formatRupiah(priced.ok ? priced.total : 0) }}
            </button>
          </div>
        </footer>
      </form>
    </div>
  </div>
</template>
