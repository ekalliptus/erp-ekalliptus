<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { computed, ref, watch } from 'vue';
import { ErrorState } from './StateViews.ts';
import { erpApi, type PosModifierOption } from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import { bpToPercentInput, parseSignedRupiah, percentInputToBp } from '../lib/serviceOrders.ts';

const emit = defineEmits<{
  (event: 'notice', kind: 'success' | 'error', message: string): void;
}>();

const qc = useQueryClient();
const groupsQuery = useQuery({ queryKey: ['finance', 'pos', 'modifier-groups'], queryFn: erpApi.finance.modifierGroups });

/** What the Owner has typed for one option, as text until it is saved. */
interface Draft {
  name: string;
  value: string;
  extra_minutes: number;
  difficulty_points: number;
  is_active: boolean;
}

const drafts = ref<Record<string, Draft>>({});
/** Options saved since the list was last read: their drafts give way to what the API answered. */
const savedIds = new Set<string>();

function draftOf(option: PosModifierOption): Draft {
  return {
    name: option.name,
    value: option.adjustment_type === 'percent' ? bpToPercentInput(option.percent_bp) : String(option.amount),
    extra_minutes: option.extra_minutes,
    difficulty_points: option.difficulty_points,
    is_active: option.is_active ?? true,
  };
}

const same = (a: Draft, b: Draft) =>
  (Object.keys(b) as Array<keyof Draft>).every((key) => a[key] === b[key]);

watch(
  () => groupsQuery.data.value,
  (data) => {
    if (!data) return;
    const next: Record<string, Draft> = {};
    for (const group of data.groups) {
      for (const option of group.options) {
        const fresh = draftOf(option);
        const typed = drafts.value[option.id];
        // An option the Owner is still typing keeps its text; a saved one shows what was stored.
        next[option.id] = typed && !savedIds.has(option.id) && !same(typed, fresh) ? typed : fresh;
      }
    }
    drafts.value = next;
    savedIds.clear();
  },
  { immediate: true },
);

const groups = computed(() => groupsQuery.data.value?.groups ?? []);

/** Why a draft cannot be saved, or null. */
function problem(option: PosModifierOption, draft: Draft | undefined): string | null {
  if (!draft) return null;
  if (draft.name.trim().length === 0 || draft.name.trim().length > 80) return 'Nama 1 sampai 80 karakter.';
  if (option.adjustment_type === 'percent' && percentInputToBp(draft.value) === null) return 'Persentase 0,01 sampai 1000.';
  if (option.adjustment_type === 'fixed' && parseSignedRupiah(draft.value) === null) return 'Nominal dalam rupiah bulat, boleh minus.';
  if (!Number.isInteger(draft.extra_minutes) || draft.extra_minutes < 0) return 'Menit bulat, nol atau lebih.';
  if (!Number.isInteger(draft.difficulty_points) || draft.difficulty_points < 0) return 'Poin bulat, nol atau lebih.';
  return null;
}

const save = useMutation({
  mutationFn: ({ option, draft }: { option: PosModifierOption; draft: Draft }) => {
    const body: Parameters<typeof erpApi.finance.updateModifierOption>[1] = {};
    if (draft.name.trim() !== option.name) body.name = draft.name.trim();
    if (option.adjustment_type === 'percent') {
      const bp = percentInputToBp(draft.value);
      if (bp !== option.percent_bp && bp !== null) body.percent_bp = bp;
    } else {
      const amount = parseSignedRupiah(draft.value);
      if (amount !== null && amount !== Number(option.amount)) body.amount = amount;
    }
    if (draft.extra_minutes !== option.extra_minutes) body.extra_minutes = draft.extra_minutes;
    if (draft.difficulty_points !== option.difficulty_points) body.difficulty_points = draft.difficulty_points;
    if (draft.is_active !== (option.is_active ?? true)) body.is_active = draft.is_active;
    return erpApi.finance.updateModifierOption(option.id, body);
  },
  onMutate: ({ option }) => {
    savedIds.add(option.id);
  },
  onSuccess: async () => {
    await qc.invalidateQueries({ queryKey: ['finance', 'pos', 'modifier-groups'] });
    await qc.invalidateQueries({ queryKey: ['finance', 'pos', 'catalog'] });
    emit('notice', 'success', 'Opsi tersimpan. Order yang sudah ada tidak berubah.');
  },
  onError: (err: unknown) => {
    emit('notice', 'error', err instanceof Error ? err.message : 'Gagal menyimpan opsi.');
  },
});
</script>

<template>
  <div class="space-y-4">
    <ErrorState
      v-if="groupsQuery.isError.value"
      :message="(groupsQuery.error.value as Error).message"
      @retry="() => void groupsQuery.refetch()"
    />
    <template v-else>
      <p class="text-xs text-text-secondary">
        Perubahan di sini berlaku untuk jasa yang akan datang. Order yang sudah diterima menyimpan harga saat itu.
      </p>
      <article v-for="group in groups" :key="group.id" class="space-y-3 rounded-lg border border-border bg-surface p-4">
        <div class="flex flex-wrap items-baseline justify-between gap-2">
          <h3 class="text-sm font-bold text-text-primary">{{ group.name }}</h3>
          <p class="text-xs text-text-secondary">
            {{ group.selection === 'single' ? 'Pilih satu' : 'Boleh lebih dari satu' }}
            <template v-if="group.required">, wajib diisi</template>
          </p>
        </div>
        <ul class="space-y-2">
          <li v-for="option in group.options" :key="option.id" class="rounded-md border border-border bg-surface-subtle p-3">
            <form
              class="grid grid-cols-1 items-end gap-2 sm:grid-cols-[1fr_8rem_6rem_6rem_auto_auto]"
              @submit.prevent="save.mutate({ option, draft: drafts[option.id] })"
            >
              <div>
                <label class="text-[11px] text-text-secondary" :for="`option-name-${option.id}`">Nama opsi</label>
                <input :id="`option-name-${option.id}`" v-model="drafts[option.id]!.name" type="text" maxlength="80" class="mt-1 h-11 w-full rounded-md border border-border-strong bg-surface px-2 text-sm text-text-primary sm:h-9" />
              </div>
              <div>
                <label class="text-[11px] text-text-secondary" :for="`option-value-${option.id}`">
                  {{ option.adjustment_type === 'percent' ? 'Persen (%)' : 'Rupiah (boleh -)' }}
                </label>
                <input :id="`option-value-${option.id}`" v-model="drafts[option.id]!.value" type="text" inputmode="decimal" class="mt-1 h-11 w-full rounded-md border border-border-strong bg-surface px-2 font-mono text-sm text-text-primary sm:h-9" />
              </div>
              <div>
                <label class="text-[11px] text-text-secondary" :for="`option-minutes-${option.id}`">Menit tambahan</label>
                <input :id="`option-minutes-${option.id}`" v-model.number="drafts[option.id]!.extra_minutes" type="number" min="0" max="100000" step="1" class="mt-1 h-11 w-full rounded-md border border-border-strong bg-surface px-2 font-mono text-sm text-text-primary sm:h-9" />
              </div>
              <div>
                <label class="text-[11px] text-text-secondary" :for="`option-points-${option.id}`">Poin kesulitan</label>
                <input :id="`option-points-${option.id}`" v-model.number="drafts[option.id]!.difficulty_points" type="number" min="0" max="10000" step="1" class="mt-1 h-11 w-full rounded-md border border-border-strong bg-surface px-2 font-mono text-sm text-text-primary sm:h-9" />
              </div>
              <label class="flex min-h-11 items-center gap-2 text-xs text-text-primary sm:min-h-9">
                <input v-model="drafts[option.id]!.is_active" type="checkbox" class="h-4 w-4" />
                Aktif
              </label>
              <button
                type="submit"
                :disabled="problem(option, drafts[option.id]) !== null || save.isPending.value"
                class="min-h-11 rounded-md bg-accent px-3 text-xs font-bold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-9"
              >
                Simpan
              </button>
            </form>
            <p class="mt-1 text-[11px] text-text-secondary">
              Bawaan: {{ option.is_default ? 'ya' : 'tidak' }}
              <template v-if="option.adjustment_type === 'fixed'">, sekarang {{ formatRupiah(option.amount) }}</template>
            </p>
            <p v-if="problem(option, drafts[option.id])" class="text-[11px] font-medium text-danger" role="alert">
              {{ problem(option, drafts[option.id]) }}
            </p>
          </li>
        </ul>
      </article>
    </template>
  </div>
</template>
