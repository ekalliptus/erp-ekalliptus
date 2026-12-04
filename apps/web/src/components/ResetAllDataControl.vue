<script setup lang="ts">
import { SYSTEM_RESET_CONFIRM_PHRASE } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { AlertTriangle, CheckCircle2, Loader2, RotateCcw, ShieldAlert, X } from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import {
  erpApi,
  type MeResponse,
  type SystemResetResultResponse,
} from '../lib/api.ts';

function sumCounts(counts: Record<string, number> | undefined, keys: string[]): number {
  if (!counts) return 0;
  return keys.reduce((total, key) => total + (Number(counts[key]) || 0), 0);
}

const props = withDefaults(
  defineProps<{
    me: MeResponse;
    variant?: 'card' | 'button';
  }>(),
  {
    variant: 'button',
  },
);

const emit = defineEmits<{
  completed: [result: SystemResetResultResponse];
}>();

const isOwner = computed(() => props.me.role === 'owner');
const queryClient = useQueryClient();
const open = ref(false);
const confirmInput = ref('');
const errorText = ref<string | null>(null);
const titleId = useId();
const inputId = useId();
const inputRef = ref<HTMLInputElement | null>(null);

const previewQuery = useQuery({
  queryKey: ['rbac', 'system-reset-preview'],
  queryFn: erpApi.rbac.resetDataPreview,
  enabled: computed(() => isOwner.value && open.value),
  staleTime: 0,
});

const resetMut = useMutation({
  mutationFn: (phrase: string) => erpApi.rbac.resetAllData(phrase),
  onSuccess: async (res) => {
    await queryClient.invalidateQueries();
    open.value = false;
    confirmInput.value = '';
    errorText.value = null;
    emit('completed', res);
  },
  onError: (err) => {
    errorText.value = err instanceof Error ? err.message : 'Gagal mereset data operasional.';
  },
});

watch(
  open,
  (isOpen, _prev, onCleanup) => {
    if (!isOpen) return;
    const previousFocus = document.activeElement as HTMLElement | null;
    confirmInput.value = '';
    errorText.value = null;
    const timer = window.setTimeout(() => inputRef.value?.focus(), 20);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !resetMut.isPending.value) {
        e.preventDefault();
        open.value = false;
      }
    };
    window.addEventListener('keydown', onKeyDown);
    onCleanup(() => {
      window.clearTimeout(timer);
      window.removeEventListener('keydown', onKeyDown);
      previousFocus?.focus();
    });
  },
  { flush: 'post' },
);

const normalizedInput = computed(() => confirmInput.value.trim().toUpperCase());
const canConfirm = computed(
  () => normalizedInput.value === SYSTEM_RESET_CONFIRM_PHRASE && !resetMut.isPending.value,
);

function handleSubmit(): void {
  if (!canConfirm.value) return;
  errorText.value = null;
  resetMut.mutate(normalizedInput.value);
}

const preview = computed(() => previewQuery.data.value);
const financePosRows = computed(() =>
  sumCounts(preview.value?.counts, [
    'finance_transactions',
    'finance_obligations',
    'pos_sales',
    'pos_sale_items',
  ]),
);
const inventoryRows = computed(() =>
  sumCounts(preview.value?.counts, [
    'inventory_items',
    'inventory_stocks',
    'stock_movements',
    'suppliers',
    'purchase_orders',
  ]),
);
const hrRows = computed(() =>
  sumCounts(preview.value?.counts, ['attendances', 'payroll_runs', 'payroll_items']),
);
const printerRows = computed(() =>
  sumCounts(preview.value?.counts, ['print_jobs', 'print_wa_outbox']),
);
const logRows = computed(() =>
  sumCounts(preview.value?.counts, [
    'ai_usage_logs',
    'notifications',
    'erp_events',
    'audit_logs',
  ]),
);
const previewErrorMessage = computed(() =>
  previewQuery.error.value instanceof Error
    ? previewQuery.error.value.message
    : 'Kesalahan jaringan',
);
</script>

<template>
  <template v-if="isOwner">
    <div
      v-if="variant === 'card'"
      data-testid="owner-reset-card"
      class="rounded-lg border border-[#FECACA] bg-danger-soft/45 p-4 dark:border-[#7F1D1D] dark:bg-danger-soft/20"
    >
      <div class="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div class="space-y-1">
          <div class="flex items-center gap-2">
            <ShieldAlert
              class="h-4 w-4 shrink-0 text-[#991B1B] dark:text-[#FCA5A5]"
              aria-hidden="true"
            />
            <h4 class="font-display text-sm font-bold text-[#991B1B] dark:text-[#FCA5A5]">
              Zona Bahaya Owner: Reset Data Operasional
            </h4>
          </div>
          <p class="text-xs leading-relaxed text-text-secondary">
            Mengosongkan transaksi keuangan/POS, saldo kas menjadi Rp 0, inventaris, absensi,
            payroll, antrean cetak, serta log aktivitas. Akun karyawan, RBAC, portofolio web,
            rilis APK, konfigurasi AI, dan perangkat printer tetap dipertahankan.
          </p>
        </div>
        <button
          type="button"
          data-testid="open-reset-modal-btn"
          class="inline-flex h-11 shrink-0 cursor-pointer items-center justify-center gap-1.5 rounded-md border border-[#FECACA] bg-surface px-3.5 text-xs font-semibold text-[#991B1B] hover:bg-danger-soft dark:border-[#7F1D1D] dark:text-[#FCA5A5] sm:h-9"
          @click="open = true"
        >
          <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
          Reset Semua Data
        </button>
      </div>
    </div>

    <button
      v-else
      type="button"
      data-testid="open-reset-modal-btn"
      class="inline-flex h-11 cursor-pointer items-center gap-1.5 rounded-md border border-[#FECACA] bg-danger-soft px-3 text-xs font-semibold text-[#991B1B] hover:opacity-90 dark:border-[#7F1D1D] dark:text-[#FCA5A5] sm:h-9"
      @click="open = true"
    >
      <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
      Reset Semua Data
    </button>

    <div v-if="open" class="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        class="fixed inset-0 bg-black/55"
        aria-hidden="true"
        @click="!resetMut.isPending.value && (open = false)"
      />
      <div
        role="dialog"
        aria-modal="true"
        :aria-labelledby="titleId"
        class="relative z-10 w-full max-w-lg rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl"
      >
        <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
          <div class="flex items-start gap-2.5">
            <div class="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-full bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]">
              <AlertTriangle class="h-4 w-4" aria-hidden="true" />
            </div>
            <div>
              <h3 :id="titleId" class="font-display text-base font-bold text-text-primary">
                Reset Semua Data Operasional
              </h3>
              <p class="mt-0.5 text-xs text-text-secondary">
                Khusus role Owner. Tindakan ini menghapus permanen seluruh data transaksi aktif.
              </p>
            </div>
          </div>
          <button
            type="button"
            :disabled="resetMut.isPending.value"
            aria-label="Tutup dialog reset"
            class="inline-flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong disabled:opacity-50 sm:h-8 sm:w-8"
            @click="open = false"
          >
            <X class="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        <form class="mt-4 space-y-4" @submit.prevent="handleSubmit">
          <div
            v-if="previewQuery.isLoading.value"
            class="flex items-center gap-2 rounded-lg border border-border bg-surface-subtle px-3.5 py-3 text-xs text-text-secondary"
          >
            <Loader2 class="h-4 w-4 animate-spin text-accent" aria-hidden="true" />
            <span>Menghitung ringkasan data operasional di database...</span>
          </div>

          <div
            v-else-if="previewQuery.isError.value"
            class="rounded-lg border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
          >
            Gagal memuat pratinjau data: {{ previewErrorMessage }}
          </div>

          <div v-else-if="preview" class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="rounded-lg border border-[#FECACA] bg-danger-soft/50 p-3 text-xs dark:border-[#7F1D1D] dark:bg-danger-soft/20">
              <p class="font-bold text-[#991B1B] dark:text-[#FCA5A5]">
                Akan Dihapus / Di-nol-kan ({{ preview.total_rows }} baris)
              </p>
              <ul class="mt-2 space-y-1 text-text-secondary">
                <li class="flex justify-between gap-2">
                  <span>Keuangan &amp; POS</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ financePosRows }}
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Saldo Kas -&gt; Rp 0</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.accounts_to_zero }} akun
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Inventaris &amp; PO</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ inventoryRows }}
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Absensi &amp; Payroll</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ hrRows }}
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Print Jobs &amp; Outbox</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ printerRows }}
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Log AI, Notif &amp; Audit</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ logRows }}
                  </span>
                </li>
              </ul>
            </div>

            <div class="rounded-lg border border-[#86EFAC] bg-success-soft/50 p-3 text-xs dark:border-[#065F46] dark:bg-success-soft/20">
              <p class="flex items-center gap-1 font-bold text-[#115E59] dark:text-[#34D399]">
                <CheckCircle2 class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                Tetap Dipertahankan
              </p>
              <ul class="mt-2 space-y-1 text-text-secondary">
                <li class="flex justify-between gap-2">
                  <span>Karyawan &amp; RBAC</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.preserved_summary.employees }} akun
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Portofolio Web</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.preserved_summary.portfolio_projects }} project
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Rilis APK Android</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.preserved_summary.app_releases }} rilis
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Konfigurasi AI</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.preserved_summary.ai_feature_configs }} fitur
                  </span>
                </li>
                <li class="flex justify-between gap-2">
                  <span>Perangkat Printer</span>
                  <span class="font-mono font-semibold text-text-primary tabular-nums">
                    {{ preview.preserved_summary.print_devices }} device
                  </span>
                </li>
              </ul>
            </div>
          </div>

          <div class="space-y-1.5">
            <label :for="inputId" class="block text-xs font-semibold text-text-primary">
              Ketik
              <span class="font-mono text-[#991B1B] dark:text-[#FCA5A5]">
                {{ SYSTEM_RESET_CONFIRM_PHRASE }}
              </span>
              untuk melanjutkan:
            </label>
            <input
              :id="inputId"
              ref="inputRef"
              v-model="confirmInput"
              data-testid="reset-confirm-input"
              type="text"
              autocomplete="off"
              spellcheck="false"
              :placeholder="SYSTEM_RESET_CONFIRM_PHRASE"
              class="h-11 w-full rounded-md border border-border-strong bg-canvas px-3 font-mono text-sm uppercase text-text-primary focus:border-danger sm:h-10"
            />
          </div>

          <div
            v-if="errorText"
            role="alert"
            class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
          >
            {{ errorText }}
          </div>

          <div class="flex flex-wrap justify-end gap-2 pt-1">
            <button
              type="button"
              :disabled="resetMut.isPending.value"
              class="h-11 cursor-pointer rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:h-9"
              @click="open = false"
            >
              Batal
            </button>
            <button
              type="submit"
              data-testid="reset-confirm-submit"
              :disabled="!canConfirm"
              class="inline-flex h-11 cursor-pointer items-center justify-center gap-1.5 rounded-md bg-danger px-4 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50 sm:h-9"
            >
              <template v-if="resetMut.isPending.value">
                <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                Mereset Data...
              </template>
              <template v-else>
                Ya, Reset Semua Data
              </template>
            </button>
          </div>
        </form>
      </div>
    </div>
  </template>
</template>
