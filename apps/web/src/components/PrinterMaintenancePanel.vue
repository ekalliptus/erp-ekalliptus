<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { AlertTriangle, CheckCircle2, RefreshCw, Wrench } from 'lucide-vue-next';
import {
  erpApi,
  type PrintDeviceRow,
  type PrintMaintenanceAction,
} from '../lib/api';
import {
  MAINTENANCE_ACTION_LABELS,
  MAINTENANCE_ACTION_NOTES,
  MAINTENANCE_GROUPS,
  MAINTENANCE_STATUS_LABELS,
  createRequestOptions,
  disabledReason,
  formatMaintenanceTime,
  type MaintenanceStatus,
} from '../lib/printerMaintenance';

const props = defineProps<{
  devices: PrintDeviceRow[];
  canMaintain: boolean;
}>();

const emit = defineEmits<{
  (event: 'notice', kind: 'success' | 'error', text: string): void;
}>();

const qc = useQueryClient();

const deviceId = ref<string | null>(null);

// Follow the first bridge until the user picks another one.
watch(
  () => props.devices,
  (list) => {
    if (!list.some((device) => device.id === deviceId.value)) {
      deviceId.value = list[0]?.id ?? null;
    }
  },
  { immediate: true },
);

const overviewQuery = useQuery({
  queryKey: computed(() => ['printer', 'maintenance', deviceId.value] as const),
  queryFn: () => erpApi.printer.maintenance(deviceId.value ?? ''),
  enabled: computed(() => Boolean(deviceId.value)),
  // A running command changes on its own, so the page keeps up without the user refreshing.
  refetchInterval: (query) => (query.state.data?.busy ? 4_000 : 30_000),
  refetchIntervalInBackground: false,
});

const overview = computed(() => overviewQuery.data.value ?? null);

// What the user agreed to run, shown in the confirmation dialog.
const pendingAction = ref<PrintMaintenanceAction | null>(null);
// The body of the last request, kept so a retry is treated as the same run.
const lastAttempt = ref<{ action: PrintMaintenanceAction; request_id: string } | null>(null);

const requestMutation = useMutation({
  mutationFn: (input: { action: PrintMaintenanceAction; request_id: string }) =>
    erpApi.printer.requestMaintenance(deviceId.value ?? '', input),
  onSuccess: (_response, input) => {
    pendingAction.value = null;
    lastAttempt.value = null;
    emit('notice', 'success', `${MAINTENANCE_ACTION_LABELS[input.action]} dikirim ke printer.`);
    void overviewQuery.refetch();
    void qc.invalidateQueries({ queryKey: ['printer', 'devices'] });
  },
  onError: (error: unknown, input) => {
    // Keep the request id: sending it again is the same run, not a second cleaning.
    lastAttempt.value = input;
    const message =
      error instanceof Error ? error.message : 'Gagal mengirim perawatan ke printer. Coba lagi.';
    emit('notice', 'error', message);
  },
});

function confirmAction(action: PrintMaintenanceAction) {
  const reason = actionReason(action);
  if (reason) {
    emit('notice', 'error', reason);
    return;
  }
  lastAttempt.value = null;
  pendingAction.value = action;
}

function actionReason(action: PrintMaintenanceAction): string | null {
  const supported = overview.value?.actions.includes(action) ?? false;
  return disabledReason({
    available: overview.value?.available ?? false,
    busy: overview.value?.busy ?? false,
    supported,
    canMaintain: props.canMaintain,
  });
}

function runPendingAction() {
  if (!pendingAction.value) return;
  const previous =
    lastAttempt.value?.action === pendingAction.value ? lastAttempt.value : undefined;
  requestMutation.mutate(createRequestOptions(pendingAction.value, previous));
}

function statusTone(status: MaintenanceStatus): string {
  if (status === 'succeeded') return 'text-success';
  if (status === 'failed' || status === 'unknown') return 'text-danger';
  if (status === 'needs_scan') return 'text-warning';
  return 'text-text-secondary';
}

function statusHelp(status: MaintenanceStatus, message: string | null): string {
  if (message) return message;
  if (status === 'queued') return 'Menunggu bridge di toko mengambil perintah ini.';
  if (status === 'running') return 'Printer sedang menjalankan perintah ini.';
  if (status === 'needs_scan') {
    return 'Halaman penyelarasan sudah dicetak. Pindai halaman itu di printer untuk menyelesaikannya.';
  }
  if (status === 'unknown') {
    return 'Bridge berhenti menjawab. Periksa printer sebelum mengulang perawatan ini.';
  }
  return '';
}

const overviewLoading = computed(() => overviewQuery.isLoading.value && !overviewQuery.data.value);
const overviewError = computed(() => overviewQuery.error.value);
</script>

<template>
  <div class="space-y-4">
    <section class="rounded-lg border border-border bg-canvas p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="min-w-0">
          <h3 class="text-sm font-semibold text-text-primary">Perawatan printer</h3>
          <p class="mt-0.5 text-xs text-text-secondary">
            Bersihkan nozzle, periksa kualitas cetak, dan selaraskan kepala cetak dari sini.
          </p>
        </div>
        <button
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-canvas px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[34px]"
          :disabled="overviewQuery.isFetching.value"
          @click="void overviewQuery.refetch()"
        >
          <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
          <span>Muat ulang</span>
        </button>
      </div>

      <label v-if="devices.length > 1" class="mt-3 block max-w-sm">
        <span class="mb-1 block text-xs font-medium text-text-secondary">Printer</span>
        <select
          v-model="deviceId"
          class="min-h-[44px] w-full rounded-md border border-border-strong bg-canvas px-2.5 text-sm text-text-primary"
        >
          <option v-for="item in devices" :key="item.id" :value="item.id">
            {{ item.device_name }}
          </option>
        </select>
      </label>
    </section>

    <p
      v-if="!devices.length"
      class="rounded-lg border border-border bg-canvas p-4 text-sm text-text-secondary"
    >
      Belum ada perangkat bridge. Tambahkan perangkat di tab Perangkat &amp; Bridge untuk mulai
      merawat printer.
    </p>

    <p
      v-else-if="!canMaintain"
      class="rounded-lg border border-border bg-canvas p-4 text-sm text-text-secondary"
      role="status"
    >
      Anda bisa melihat riwayat perawatan, tetapi tidak memiliki izin untuk menjalankannya. Minta
      Owner memberikan izin printer:maintain.
    </p>

    <p
      v-else-if="overviewLoading"
      class="rounded-lg border border-border bg-canvas p-4 text-sm text-text-secondary"
      role="status"
    >
      Memuat status perawatan printer...
    </p>

    <div
      v-else-if="overviewError"
      class="rounded-lg border border-danger/40 bg-danger-soft p-4 text-sm text-text-primary"
      role="alert"
    >
      <p>
        {{
          overviewError instanceof Error
            ? overviewError.message
            : 'Gagal memuat status perawatan printer.'
        }}
      </p>
      <button
        type="button"
        class="mt-2 inline-flex min-h-[44px] cursor-pointer items-center rounded-md border border-border-strong bg-canvas px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[34px]"
        @click="void overviewQuery.refetch()"
      >
        Coba lagi
      </button>
    </div>

    <template v-else-if="overview">
      <section
        v-if="overview.busy"
        class="flex items-start gap-2 rounded-lg border border-warning/40 bg-warning-soft p-4 text-sm text-text-primary"
        role="status"
        aria-live="polite"
      >
        <Wrench class="mt-0.5 h-4 w-4 shrink-0 text-warning" aria-hidden="true" />
        <p>Printer sedang menjalankan perawatan. Tindakan lain menunggu sampai selesai.</p>
      </section>

      <section
        v-for="group in MAINTENANCE_GROUPS"
        :key="group.title"
        class="rounded-lg border border-border bg-canvas p-4"
        :aria-label="group.title"
      >
        <h4 class="text-sm font-semibold text-text-primary">{{ group.title }}</h4>
        <ul class="mt-3 grid gap-3 sm:grid-cols-2">
          <li
            v-for="action in group.actions"
            :key="action"
            class="flex flex-col gap-2 rounded-md border border-border p-3"
          >
            <div class="min-w-0">
              <p class="text-sm font-medium text-text-primary">{{ MAINTENANCE_ACTION_LABELS[action] }}</p>
              <p class="mt-0.5 text-xs text-text-secondary">{{ MAINTENANCE_ACTION_NOTES[action] }}</p>
              <p v-if="actionReason(action)" class="mt-1 text-xs text-warning">
                {{ actionReason(action) }}
              </p>
            </div>
            <button
              type="button"
              class="mt-auto inline-flex min-h-[44px] cursor-pointer items-center justify-center gap-1.5 self-start rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:border disabled:border-border-strong disabled:bg-canvas disabled:text-text-muted sm:min-h-[36px]"
              :disabled="Boolean(actionReason(action)) || requestMutation.isPending.value"
              @click="confirmAction(action)"
            >
              Jalankan
            </button>
          </li>
        </ul>
      </section>
    </template>

    <section
      v-if="overview && !overviewLoading"
      class="rounded-lg border border-border bg-canvas p-4"
      aria-label="Riwayat perawatan"
    >
      <h4 class="text-sm font-semibold text-text-primary">Riwayat perawatan</h4>
      <p v-if="!overview.history.length" class="mt-2 text-sm text-text-secondary">
        Belum ada perawatan yang dijalankan pada printer ini.
      </p>
      <ul v-else class="mt-3 divide-y divide-border">
        <li
          v-for="run in overview.history"
          :key="run.id"
          class="flex flex-wrap items-start justify-between gap-x-4 gap-y-1 py-3"
        >
          <div class="min-w-0">
            <p class="text-sm font-medium text-text-primary">
              {{ MAINTENANCE_ACTION_LABELS[run.action] ?? run.action }}
            </p>
            <p class="text-xs text-text-secondary">
              {{ run.requested_by_name ?? 'Seseorang' }} &middot;
              {{ formatMaintenanceTime(run.requested_at, 'id-ID') }}
            </p>
            <p
              v-if="statusHelp(run.status, run.message)"
              class="mt-1 max-w-prose text-xs text-text-secondary"
            >
              {{ statusHelp(run.status, run.message) }}
            </p>
          </div>
          <p class="inline-flex items-center gap-1 text-xs font-semibold" :class="statusTone(run.status)">
            <CheckCircle2
              v-if="run.status === 'succeeded'"
              class="h-3.5 w-3.5"
              aria-hidden="true"
            />
            <AlertTriangle
              v-else-if="run.status === 'failed' || run.status === 'unknown' || run.status === 'needs_scan'"
              class="h-3.5 w-3.5"
              aria-hidden="true"
            />
            {{ MAINTENANCE_STATUS_LABELS[run.status] ?? run.status }}
          </p>
        </li>
      </ul>
    </section>

    <div
      v-if="pendingAction"
      class="fixed inset-0 z-50 flex items-end justify-center bg-black/50 p-4 sm:items-center"
      role="dialog"
      aria-modal="true"
      aria-labelledby="maintenance-confirm-title"
      @click.self="pendingAction = null"
    >
      <div class="w-full max-w-md rounded-lg border border-border bg-canvas p-5 shadow-lg">
        <h3 id="maintenance-confirm-title" class="text-base font-semibold text-text-primary">
          {{ MAINTENANCE_ACTION_LABELS[pendingAction] }}?
        </h3>
        <p class="mt-2 text-sm text-text-secondary">{{ MAINTENANCE_ACTION_NOTES[pendingAction] }}</p>
        <p class="mt-2 text-sm text-text-secondary">
          Pastikan printer menyala dan kertas tersedia. Perawatan tidak bisa dibatalkan setelah
          dimulai.
        </p>
        <div class="mt-4 flex flex-wrap justify-end gap-2">
          <button
            type="button"
            class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-canvas px-3.5 text-sm font-semibold text-text-primary hover:border-accent"
            @click="pendingAction = null"
          >
            Batal
          </button>
          <button
            type="button"
            class="min-h-[44px] cursor-pointer rounded-md bg-accent px-3.5 text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-60"
            :disabled="requestMutation.isPending.value"
            @click="runPendingAction"
          >
            {{ requestMutation.isPending.value ? 'Mengirim...' : 'Ya, jalankan' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
