<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import { Banknote, CheckCircle2, FileDown, Pencil, Plus } from 'lucide-vue-next';
import { computed, ref } from 'vue';
import { CardListSkeleton, TableSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge, type BadgeTone } from '../components/statusBadge.ts';
import { erpApi, type MeResponse, type PayrollItemRow, type PayrollRunRow } from '../lib/api.ts';
import { formatDateId, formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();

const canView = computed(() => hasPermission(me.value.permissions, 'payroll', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'payroll', 'create'));
const canUpdate = computed(() => hasPermission(me.value.permissions, 'payroll', 'update'));
const canApprove = computed(() => hasPermission(me.value.permissions, 'payroll', 'approve'));
const canFinanceView = computed(() => hasPermission(me.value.permissions, 'finance', 'view'));
const canViewAllPayroll = computed(
  () => me.value.role === 'owner' || me.value.role === 'hr' || me.value.role === 'finance',
);

const selectedRunId = ref<string | null>(null);
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const downloadingSlipId = ref<string | null>(null);

const runDrawerOpen = ref(false);
const payDrawerOpen = ref(false);
const editItem = ref<PayrollItemRow | null>(null);

const now = new Date();
const periodStart = ref(
  `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}-01`,
);
const periodEnd = ref(now.toISOString().slice(0, 10));
const payAccountId = ref('');
const editAllowances = ref('0');
const editOvertime = ref('0');
const editDeductions = ref('0');

const runsQuery = useQuery({
  queryKey: ['payroll', 'runs'],
  queryFn: erpApi.payroll.runs,
  enabled: canView,
});

const runs = computed(() => runsQuery.data.value?.runs ?? []);
const activeRunId = computed(() => selectedRunId.value ?? runs.value[0]?.id ?? null);

const detailQuery = useQuery({
  queryKey: computed(() => ['payroll', 'run', activeRunId.value] as const),
  queryFn: () => erpApi.payroll.runDetail(activeRunId.value!),
  enabled: computed(() => canView.value && Boolean(activeRunId.value)),
});

const accountsQuery = useQuery({
  queryKey: ['finance', 'accounts'],
  queryFn: erpApi.finance.accounts,
  enabled: computed(() => canApprove.value && canFinanceView.value),
});

async function invalidatePayroll(): Promise<void> {
  await queryClient.invalidateQueries({ queryKey: ['payroll'] });
  await queryClient.invalidateQueries({ queryKey: ['finance'] });
  await queryClient.invalidateQueries({ queryKey: ['me'] });
}

const createRunMut = useMutation({
  mutationFn: erpApi.payroll.createRun,
  onSuccess: async (res) => {
    await invalidatePayroll();
    selectedRunId.value = res.run.id;
    runDrawerOpen.value = false;
    feedback.value = {
      kind: 'success',
      text: `Periode payroll ${res.run.period_start} s/d ${res.run.period_end} berhasil dibuat (${res.items.length} karyawan).`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const updateItemMut = useMutation({
  mutationFn: (vars: {
    runId: string;
    itemId: string;
    allowances: number;
    overtime_pay: number;
    deductions: number;
  }) =>
    erpApi.payroll.updateItem(vars.runId, vars.itemId, {
      allowances: vars.allowances,
      overtime_pay: vars.overtime_pay,
      deductions: vars.deductions,
    }),
  onSuccess: async () => {
    await invalidatePayroll();
    editItem.value = null;
    feedback.value = { kind: 'success', text: 'Komponen gaji berhasil diperbarui.' };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const approveRunMut = useMutation({
  mutationFn: erpApi.payroll.approveRun,
  onSuccess: async () => {
    await invalidatePayroll();
    feedback.value = { kind: 'success', text: 'Payroll disetujui dan siap dibayarkan.' };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const payRunMut = useMutation({
  mutationFn: (vars: { runId: string; accountId: string }) =>
    erpApi.payroll.payRun(vars.runId, vars.accountId),
  onSuccess: async () => {
    await invalidatePayroll();
    payDrawerOpen.value = false;
    feedback.value = {
      kind: 'success',
      text: 'Payroll dibayarkan, slip PDF dibuat, dan pengeluaran tercatat di Keuangan secara atomik.',
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const runDetail = computed(() => detailQuery.data.value?.run);
const items = computed(() => detailQuery.data.value?.items ?? []);
const accounts = computed(() => accountsQuery.data.value?.accounts ?? []);

function runStatusTone(status: PayrollRunRow['status']): BadgeTone {
  if (status === 'paid') return 'success';
  if (status === 'approved') return 'info';
  return 'warning';
}

function openEditItemDrawer(item: PayrollItemRow): void {
  editItem.value = item;
  editAllowances.value = item.allowances;
  editOvertime.value = item.overtime_pay;
  editDeductions.value = item.deductions;
}

function openPayDrawer(): void {
  payAccountId.value = accounts.value[0]?.id ?? '';
  payDrawerOpen.value = true;
}

function submitCreateRun(): void {
  createRunMut.mutate({
    period_start: periodStart.value,
    period_end: periodEnd.value,
  });
}

function submitUpdateItem(): void {
  if (!editItem.value || !activeRunId.value) return;
  updateItemMut.mutate({
    runId: activeRunId.value,
    itemId: editItem.value.id,
    allowances: Math.max(0, Math.trunc(Number(editAllowances.value) || 0)),
    overtime_pay: Math.max(0, Math.trunc(Number(editOvertime.value) || 0)),
    deductions: Math.max(0, Math.trunc(Number(editDeductions.value) || 0)),
  });
}

function submitPayRun(): void {
  if (!runDetail.value || !payAccountId.value) return;
  payRunMut.mutate({ runId: runDetail.value.id, accountId: payAccountId.value });
}

async function downloadSlip(itemId: string): Promise<void> {
  downloadingSlipId.value = itemId;
  try {
    const res = await erpApi.payroll.slipUrl(itemId);
    window.open(res.download_url, '_blank', 'noopener,noreferrer');
  } catch (err) {
    feedback.value = { kind: 'error', text: (err as Error).message };
  } finally {
    downloadingSlipId.value = null;
  }
}
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Payroll Ditolak"
    description="Role Anda tidak memiliki izin payroll:view."
  />

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="font-display text-lg font-bold text-text-primary">
          Payroll &amp; Penggajian
        </h2>
        <p class="text-xs text-text-secondary">
          Kalkulasi otomatis terintegrasi absensi, approval bertahap, posting kas ACID, dan Slip
          Gaji PDF
        </p>
      </div>

      <button
        v-if="canCreate"
        type="button"
        class="inline-flex h-11 items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
        @click="runDrawerOpen = true"
      >
        <Plus class="h-4 w-4" aria-hidden="true" />
        Buat Periode Payroll
      </button>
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
      <span>{{ feedback.text }}</span>
      <button type="button" class="shrink-0 underline" @click="feedback = null">
        Tutup
      </button>
    </div>

    <CardListSkeleton
      v-if="runsQuery.isLoading.value"
      :count="4"
      label="Memuat periode penggajian..."
    />

    <ErrorState
      v-else-if="runsQuery.isError.value"
      :message="(runsQuery.error.value as Error).message"
      @retry="() => void runsQuery.refetch()"
    />

    <EmptyState
      v-else-if="runs.length === 0"
      title="Belum ada periode payroll"
      description="Buat periode payroll pertama untuk menghitung gaji pokok, lembur, dan potongan absensi secara otomatis."
      :action-label="canCreate ? 'Buat Periode Payroll' : undefined"
      @action="() => { if (canCreate) runDrawerOpen = true; }"
    />

    <div v-else class="grid grid-cols-1 gap-6 lg:grid-cols-12">
      <div class="min-w-0 space-y-2 lg:col-span-4">
        <h3 class="text-xs font-semibold uppercase tracking-wide text-text-secondary">
          Periode Payroll
        </h3>
        <button
          v-for="run in runs"
          :key="run.id"
          type="button"
          :aria-pressed="run.id === activeRunId"
          :class="[
            'flex w-full items-center justify-between gap-2 rounded-lg border p-3.5 text-left',
            run.id === activeRunId
              ? 'border-accent bg-accent-soft/50'
              : 'border-border bg-surface hover:bg-surface-subtle',
          ]"
          @click="selectedRunId = run.id"
        >
          <div class="min-w-0">
            <p class="text-sm font-semibold text-text-primary">
              {{ formatDateId(run.period_start) }} - {{ formatDateId(run.period_end) }}
            </p>
            <p class="mt-1 text-xs font-bold tabular-nums text-text-secondary">
              {{ canViewAllPayroll ? formatRupiah(run.total_disbursed) : 'Slip Gaji Pribadi' }}
            </p>
          </div>
          <StatusBadge
            :tone="runStatusTone(run.status)"
            :label="run.status.toUpperCase()"
          />
        </button>
      </div>

      <div class="min-w-0 space-y-4 lg:col-span-8">
        <TableSkeleton
          v-if="detailQuery.isLoading.value"
          :columns="6"
          :rows="5"
          label="Memuat rincian slip gaji..."
        />

        <ErrorState
          v-else-if="detailQuery.isError.value"
          :message="(detailQuery.error.value as Error).message"
          @retry="() => void detailQuery.refetch()"
        />

        <div
          v-else-if="runDetail"
          class="space-y-4 rounded-lg border border-border bg-surface p-5"
        >
          <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border pb-4">
            <div>
              <p class="text-xs text-text-secondary">
                {{ canViewAllPayroll ? 'Total Pencairan Bersih' : 'Slip Gaji Pribadi' }}
              </p>
              <p class="text-xl font-bold tabular-nums text-text-primary">
                {{
                  canViewAllPayroll
                    ? formatRupiah(runDetail.total_disbursed)
                    : items[0]
                      ? formatRupiah(items[0].net_salary)
                      : 'Terbatas RBAC'
                }}
              </p>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <button
                v-if="canApprove && runDetail.status === 'draft'"
                type="button"
                :disabled="approveRunMut.isPending.value"
                class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-60 sm:h-9"
                @click="approveRunMut.mutate(runDetail.id)"
              >
                <CheckCircle2 class="h-3.5 w-3.5" aria-hidden="true" />
                {{ approveRunMut.isPending.value ? 'Menyetujui...' : 'Setujui Draft' }}
              </button>

              <button
                v-if="canApprove && runDetail.status === 'approved'"
                type="button"
                class="inline-flex h-11 items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
                @click="openPayDrawer"
              >
                <Banknote class="h-4 w-4" aria-hidden="true" />
                Bayar &amp; Posting Keuangan
              </button>
            </div>
          </div>

          <EmptyState
            v-if="items.length === 0"
            title="Belum ada item karyawan"
            description="Tidak ada rincian slip gaji yang tercatat untuk periode payroll ini."
          />

          <div v-else class="overflow-x-auto">
            <table class="w-full border-collapse text-left text-xs">
              <thead class="border-b border-border bg-surface-subtle text-text-secondary">
                <tr>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Karyawan</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Gaji Pokok</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Tunjangan</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Lembur</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Potongan</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Take-Home</th>
                  <th scope="col" class="whitespace-nowrap px-3 py-2 font-semibold">Aksi</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-border">
                <tr v-for="it in items" :key="it.id">
                  <td class="whitespace-nowrap px-3 py-2.5">
                    <p class="font-semibold text-text-primary">{{ it.full_name }}</p>
                    <p class="text-[11px] text-text-secondary">{{ it.employee_code }}</p>
                  </td>
                  <td class="whitespace-nowrap px-3 py-2.5 tabular-nums">{{ formatRupiah(it.base_salary) }}</td>
                  <td class="whitespace-nowrap px-3 py-2.5 tabular-nums">{{ formatRupiah(it.allowances) }}</td>
                  <td class="whitespace-nowrap px-3 py-2.5 tabular-nums">{{ formatRupiah(it.overtime_pay) }}</td>
                  <td class="whitespace-nowrap px-3 py-2.5 tabular-nums">{{ formatRupiah(it.deductions) }}</td>
                  <td class="whitespace-nowrap px-3 py-2.5 font-bold tabular-nums text-text-primary">
                    {{ formatRupiah(it.net_salary) }}
                  </td>
                  <td class="whitespace-nowrap px-3 py-2.5">
                    <div class="flex items-center gap-1.5">
                      <button
                        v-if="canUpdate && runDetail.status === 'draft'"
                        type="button"
                        class="inline-flex min-h-11 items-center gap-1 rounded border border-border-strong px-2.5 py-1 text-[11px] font-semibold hover:bg-surface-subtle sm:min-h-0 sm:px-2"
                        @click="openEditItemDrawer(it)"
                      >
                        <Pencil class="h-3 w-3" aria-hidden="true" />
                        Edit
                      </button>
                      <button
                        type="button"
                        :disabled="downloadingSlipId === it.id"
                        class="inline-flex min-h-11 items-center gap-1 rounded border border-border-strong px-2.5 py-1 text-[11px] font-semibold hover:bg-surface-subtle disabled:opacity-60 sm:min-h-0 sm:px-2"
                        @click="void downloadSlip(it.id)"
                      >
                        <FileDown class="h-3 w-3" aria-hidden="true" />
                        {{ downloadingSlipId === it.id ? 'Membuka...' : 'Slip PDF' }}
                      </button>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>

    <SlideOver
      :open="runDrawerOpen"
      title="Buat Periode Payroll"
      @close="runDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateRun">
        <div class="space-y-1">
          <label for="pr-start" class="block text-xs font-semibold text-text-primary">
            Tanggal Mulai
          </label>
          <input
            id="pr-start"
            v-model="periodStart"
            type="date"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm text-text-primary focus:border-accent sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="pr-end" class="block text-xs font-semibold text-text-primary">
            Tanggal Selesai
          </label>
          <input
            id="pr-end"
            v-model="periodEnd"
            type="date"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm text-text-primary focus:border-accent sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="createRunMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-60 sm:h-10"
        >
          {{ createRunMut.isPending.value ? 'Menghitung...' : 'Generate Draft Payroll' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="Boolean(editItem)"
      :title="editItem ? `Sesuaikan Gaji ${editItem.full_name}` : 'Edit Payroll Item'"
      @close="editItem = null"
    >
      <form
        v-if="editItem && activeRunId"
        class="space-y-4"
        @submit.prevent="submitUpdateItem"
      >
        <div class="space-y-1">
          <label for="ed-alw" class="block text-xs font-semibold text-text-primary">
            Tunjangan (IDR)
          </label>
          <input
            id="ed-alw"
            v-model="editAllowances"
            type="number"
            min="0"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums text-text-primary focus:border-accent sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-ovt" class="block text-xs font-semibold text-text-primary">
            Upah Lembur (IDR)
          </label>
          <input
            id="ed-ovt"
            v-model="editOvertime"
            type="number"
            min="0"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums text-text-primary focus:border-accent sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-ded" class="block text-xs font-semibold text-text-primary">
            Potongan (IDR)
          </label>
          <input
            id="ed-ded"
            v-model="editDeductions"
            type="number"
            min="0"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums text-text-primary focus:border-accent sm:h-9"
          />
        </div>
        <button
          type="submit"
          :disabled="updateItemMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-60 sm:h-10"
        >
          {{ updateItemMut.isPending.value ? 'Menyimpan...' : 'Simpan Perubahan' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="payDrawerOpen"
      title="Bayar & Posting Penggajian"
      subtitle="Mengurangi saldo kas sumber dan mencatat transaksi pengeluaran payroll secara atomik"
      @close="payDrawerOpen = false"
    >
      <form
        v-if="runDetail"
        class="space-y-4"
        @submit.prevent="submitPayRun"
      >
        <div class="rounded-md border border-border bg-surface-subtle p-3 text-xs">
          <p class="text-text-secondary">Nominal dibayarkan</p>
          <p class="mt-1 text-base font-bold tabular-nums text-text-primary">
            {{ formatRupiah(runDetail.total_disbursed) }}
          </p>
        </div>
        <div class="space-y-1">
          <label for="pay-fin-acc" class="block text-xs font-semibold text-text-primary">
            Sumber Rekening Kas
          </label>
          <select
            id="pay-fin-acc"
            v-model="payAccountId"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm text-text-primary focus:border-accent sm:h-9"
          >
            <option v-if="accounts.length === 0" value="" disabled>
              {{ accountsQuery.isLoading.value ? 'Memuat rekening...' : 'Belum ada rekening kas tersedia' }}
            </option>
            <option v-for="a in accounts" :key="a.id" :value="a.id">
              {{ a.name }} ({{ formatRupiah(a.balance) }})
            </option>
          </select>
        </div>
        <button
          type="submit"
          :disabled="payRunMut.isPending.value || !payAccountId"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ payRunMut.isPending.value ? 'Memproses pencairan...' : 'Cairkan & Terbitkan Slip' }}
        </button>
      </form>
    </SlideOver>
  </div>
</template>
