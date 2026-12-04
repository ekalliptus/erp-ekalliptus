<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useQuery } from '@tanstack/vue-query';
import {
  AlertTriangle,
  ArrowRight,
  Banknote,
  Boxes,
  CheckSquare,
  Wallet,
} from 'lucide-vue-next';
import { computed } from 'vue';
import { RouterLink, useRouter } from 'vue-router';
import {
  AccountCardsSkeleton,
  CardListSkeleton,
  LazySection,
  SkeletonBlock,
} from '../components/Skeleton.ts';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import { erpApi, type MeResponse } from '../lib/api.ts';
import { formatDateId, formatRupiah, parseBigIntSafe } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import { useErpRealtime } from '../lib/realtime.ts';

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const router = useRouter();

const canFinance = computed(() => hasPermission(me.value.permissions, 'finance', 'view'));
const canInventory = computed(() => hasPermission(me.value.permissions, 'inventory', 'view'));
const canAttendance = computed(() => hasPermission(me.value.permissions, 'attendance', 'view'));

const summaryQuery = useQuery({
  queryKey: ['finance', 'summary'],
  queryFn: erpApi.finance.summary,
  enabled: canFinance,
});

const accountsQuery = useQuery({
  queryKey: ['finance', 'accounts'],
  queryFn: erpApi.finance.accounts,
  enabled: canFinance,
});

const pendingTxQuery = useQuery({
  queryKey: ['finance', 'transactions', 'dashboard'],
  queryFn: erpApi.finance.transactions,
  enabled: canFinance,
});

const stocksQuery = useQuery({
  queryKey: ['inventory', 'stocks'],
  queryFn: erpApi.inventory.stocks,
  enabled: canInventory,
});

const attendanceQuery = useQuery({
  queryKey: ['attendance', 'records'],
  queryFn: erpApi.attendance.records,
  enabled: canAttendance,
});

useErpRealtime({
  feed: 'erp:finance',
  enabled: canFinance,
  queryKeysToInvalidate: [['finance'], ['me']],
});

useErpRealtime({
  feed: 'erp:inventory',
  enabled: canInventory,
  queryKeysToInvalidate: [['inventory'], ['me']],
});

useErpRealtime({
  feed: 'erp:attendance',
  enabled: canAttendance,
  queryKeysToInvalidate: [['attendance'], ['me']],
});

const lowStocks = computed(() =>
  (stocksQuery.data.value?.stocks ?? []).filter((s) => s.is_low_stock),
);

const pendingTransactions = computed(() =>
  (pendingTxQuery.data.value?.transactions ?? []).filter((t) => t.status === 'pending'),
);

const pendingAttendances = computed(() =>
  (attendanceQuery.data.value?.records ?? []).filter((r) => r.approval_status === 'pending'),
);

const totalApprovals = computed(
  () =>
    pendingTransactions.value.length +
    me.value.kpis.pending_attendance_approvals +
    me.value.kpis.draft_payroll_runs,
);

const canViewPayrollQueue = computed(
  () => me.value.role === 'owner' || me.value.role === 'hr' || me.value.role === 'finance',
);

const cashflowSeries = computed(() => summaryQuery.data.value?.daily_cashflow ?? []);

const chartBars = computed(() => {
  const series = cashflowSeries.value;
  if (series.length === 0) return [];
  const recent = series.slice(-14);
  const parsed = recent.map((row) => ({
    day: row.day,
    income: Number(parseBigIntSafe(row.income)),
    expense: Number(parseBigIntSafe(row.expense)),
  }));
  const maxVal = Math.max(1, ...parsed.flatMap((d) => [d.income, d.expense]));
  return parsed.map((item, idx) => {
    const incH = Math.round((item.income / maxVal) * 124);
    const expH = Math.round((item.expense / maxVal) * 124);
    return {
      ...item,
      groupX: idx * 44 + 12,
      incH,
      expH,
    };
  });
});

const chartSvgWidth = computed(() => Math.max(420, chartBars.value.length * 44));

const financeErrorMessage = computed(() => {
  const err = summaryQuery.error.value ?? accountsQuery.error.value;
  return err instanceof Error ? err.message : 'Gagal memuat ringkasan keuangan.';
});

function refetchFinance(): void {
  void summaryQuery.refetch();
  void accountsQuery.refetch();
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <p class="text-xs font-semibold uppercase tracking-wider text-text-secondary">
          Command Center
        </p>
        <h2 class="mt-0.5 font-display text-xl font-bold text-text-primary">
          Halo, {{ me.employee.full_name }}
        </h2>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <StatusBadge tone="accent" :label="`${me.role_name} (${me.permissions.length} izin)`" />
        <StatusBadge tone="neutral" :label="`Kode ${me.employee.employee_code}`" />
      </div>
    </div>

    <section aria-label="Indikator utama" class="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-4">
      <div class="rounded-lg border border-border bg-surface p-4">
        <div class="flex items-center justify-between text-xs font-medium text-text-secondary">
          <span>Total Saldo Kas</span>
          <Wallet class="h-4 w-4 text-accent" aria-hidden="true" />
        </div>
        <p class="mt-2 text-xl font-bold tabular-nums text-text-primary">
          {{
            canFinance
              ? formatRupiah(summaryQuery.data.value?.total_balance ?? me.kpis.total_cash_balance)
              : 'Terbatas RBAC'
          }}
        </p>
        <p class="mt-1 text-xs text-text-secondary">Akumulasi rekening aktif</p>
      </div>

      <div class="rounded-lg border border-border bg-surface p-4">
        <div class="flex items-center justify-between text-xs font-medium text-text-secondary">
          <span>Laba / Rugi Posted</span>
          <Banknote class="h-4 w-4 text-accent" aria-hidden="true" />
        </div>
        <p class="mt-2 text-xl font-bold tabular-nums text-text-primary">
          {{ canFinance ? formatRupiah(summaryQuery.data.value?.net_profit ?? '0') : 'Terbatas RBAC' }}
        </p>
        <p class="mt-1 text-xs text-text-secondary">Selisih pemasukan dan pengeluaran</p>
      </div>

      <div class="rounded-lg border border-border bg-surface p-4">
        <div class="flex items-center justify-between text-xs font-medium text-text-secondary">
          <span>Stok Kritis</span>
          <Boxes class="h-4 w-4 text-warning" aria-hidden="true" />
        </div>
        <p class="mt-2 text-xl font-bold tabular-nums text-text-primary">
          {{ canInventory ? `${me.kpis.low_stock_alerts} item` : 'Terbatas RBAC' }}
        </p>
        <p class="mt-1 text-xs text-text-secondary">Jumlah stok di bawah batas minimum</p>
      </div>

      <div class="rounded-lg border border-border bg-surface p-4">
        <div class="flex items-center justify-between text-xs font-medium text-text-secondary">
          <span>Antrean Persetujuan</span>
          <CheckSquare class="h-4 w-4 text-info" aria-hidden="true" />
        </div>
        <p class="mt-2 text-xl font-bold tabular-nums text-text-primary">
          {{ totalApprovals }} item
        </p>
        <p class="mt-1 text-xs text-text-secondary">Transaksi, izin absensi, dan payroll draft</p>
      </div>
    </section>

    <div class="grid grid-cols-1 gap-6 xl:grid-cols-12">
      <div class="min-w-0 space-y-6 xl:col-span-8">
        <section class="rounded-lg border border-border bg-surface p-5">
          <div class="mb-4 flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
            <div>
              <h3 class="font-display text-base font-bold text-text-primary">
                Posisi Kas &amp; Arus Kas Real-Time
              </h3>
              <p class="text-xs text-text-secondary">
                Data live langsung dari tabel transaksi keuangan PostgreSQL
              </p>
            </div>
            <RouterLink
              v-if="canFinance"
              to="/finance"
              class="inline-flex min-h-11 items-center gap-1 text-xs font-semibold text-[#115E59] hover:underline dark:text-[#34D399] sm:min-h-0"
            >
              <span>Buka Kasir / POS</span>
              <ArrowRight class="h-3.5 w-3.5" aria-hidden="true" />
            </RouterLink>
          </div>

          <EmptyState
            v-if="!canFinance"
            title="Modul Kasir / Keuangan Dibatasi"
            description="Role akun Anda tidak memiliki izin finance:view. Hubungi pemilik sistem untuk melihat rincian arus kas."
          />

          <div
            v-else-if="summaryQuery.isLoading.value || accountsQuery.isLoading.value"
            role="status"
            aria-live="polite"
            aria-label="Menghitung arus kas dari database..."
            class="space-y-6"
          >
            <SkeletonBlock class="h-44 w-full" />
            <AccountCardsSkeleton :count="2" label="Menghitung arus kas dari database..." />
          </div>

          <ErrorState
            v-else-if="summaryQuery.isError.value || accountsQuery.isError.value"
            :message="financeErrorMessage"
            @retry="refetchFinance"
          />

          <div v-else class="space-y-6">
            <LazySection v-if="chartBars.length > 0">
              <template #fallback>
                <SkeletonBlock class="h-44 w-full" />
              </template>
              <div class="space-y-3">
                <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-text-secondary">
                  <span>14 hari terakhir aktivitas kas posted (IDR)</span>
                  <div class="flex items-center gap-4">
                    <span class="inline-flex items-center gap-1.5 font-medium text-text-primary">
                      <span class="h-2.5 w-2.5 rounded-sm bg-accent" aria-hidden="true" />
                      Pemasukan
                    </span>
                    <span class="inline-flex items-center gap-1.5 font-medium text-text-primary">
                      <span class="h-2.5 w-2.5 rounded-sm bg-danger" aria-hidden="true" />
                      Pengeluaran
                    </span>
                  </div>
                </div>

                <div class="overflow-x-auto">
                  <svg
                    :viewBox="`0 0 ${chartSvgWidth} 180`"
                    role="img"
                    aria-label="Grafik batang arus kas harian pemasukan dan pengeluaran"
                    class="h-44 w-full min-w-[420px]"
                  >
                    <g v-for="item in chartBars" :key="item.day">
                      <rect
                        :x="item.groupX"
                        :y="142 - item.incH"
                        width="12"
                        :height="Math.max(2, item.incH)"
                        rx="2"
                        fill="var(--ep-accent)"
                      >
                        <title>{{ `${formatDateId(item.day)} Pemasukan: ${formatRupiah(item.income)}` }}</title>
                      </rect>
                      <rect
                        :x="item.groupX + 15"
                        :y="142 - item.expH"
                        width="12"
                        :height="Math.max(2, item.expH)"
                        rx="2"
                        fill="var(--ep-danger)"
                      >
                        <title>{{ `${formatDateId(item.day)} Pengeluaran: ${formatRupiah(item.expense)}` }}</title>
                      </rect>
                      <text
                        :x="item.groupX + 13"
                        y="162"
                        text-anchor="middle"
                        font-size="9"
                        fill="var(--ep-text-secondary)"
                      >
                        {{ item.day.slice(5) }}
                      </text>
                    </g>
                    <line
                      x1="0"
                      y1="144"
                      :x2="chartSvgWidth"
                      y2="144"
                      stroke="var(--ep-border)"
                      stroke-width="1"
                    />
                  </svg>
                </div>
              </div>
            </LazySection>

            <EmptyState
              v-else
              title="Belum ada transaksi posted 30 hari terakhir"
              description="Catat penjualan kasir pertama di modul Kasir / POS untuk memantau arus kas harian."
              action-label="Buka Kasir / POS"
              @action="() => void router.push('/finance')"
            />

            <div class="space-y-2.5">
              <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-text-secondary">
                <span class="font-semibold uppercase tracking-wide">
                  Saldo per Rekening Aktif
                </span>
                <span class="tabular-nums">
                  Piutang: {{ formatRupiah(summaryQuery.data.value?.open_receivable ?? '0') }} | Hutang:
                  {{ formatRupiah(summaryQuery.data.value?.open_payable ?? '0') }}
                </span>
              </div>

              <p
                v-if="(accountsQuery.data.value?.accounts ?? []).length === 0"
                class="rounded-md border border-border bg-surface-subtle/70 px-3.5 py-2.5 text-xs text-text-secondary"
              >
                Belum ada rekening kas aktif yang terdaftar.
              </p>

              <div v-else class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                <div
                  v-for="acc in accountsQuery.data.value?.accounts ?? []"
                  :key="acc.id"
                  class="flex items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle/70 px-3.5 py-2.5"
                >
                  <div class="min-w-0">
                    <p class="truncate text-sm font-semibold text-text-primary">
                      {{ acc.name }}
                    </p>
                    <p class="text-xs uppercase text-text-secondary">
                      {{ acc.type }}{{ acc.account_number ? ` / ${acc.account_number}` : '' }}
                    </p>
                  </div>
                  <p class="shrink-0 text-sm font-bold tabular-nums text-text-primary">
                    {{ formatRupiah(acc.balance) }}
                  </p>
                </div>
              </div>
            </div>
          </div>
        </section>
      </div>

      <aside class="min-w-0 space-y-6 xl:col-span-4" aria-label="Peringatan dan antrean">
        <section class="rounded-lg border border-border bg-surface p-5">
          <div class="mb-3 flex items-center justify-between border-b border-border pb-3">
            <div class="flex items-center gap-2">
              <AlertTriangle class="h-4 w-4 text-warning" aria-hidden="true" />
              <h3 class="font-display text-sm font-bold text-text-primary">
                Peringatan Stok Kritis
              </h3>
            </div>
            <RouterLink
              v-if="canInventory"
              to="/inventory"
              class="inline-flex min-h-11 items-center text-xs font-semibold text-[#115E59] hover:underline dark:text-[#34D399] sm:min-h-0"
            >
              Kelola
            </RouterLink>
          </div>

          <p v-if="!canInventory" class="text-xs text-text-secondary">
            Akses inventaris tidak aktif pada role ini.
          </p>
          <CardListSkeleton
            v-else-if="stocksQuery.isLoading.value"
            :count="4"
            label="Memeriksa level stok gudang..."
          />
          <ErrorState
            v-else-if="stocksQuery.isError.value"
            :message="(stocksQuery.error.value as Error).message"
            @retry="() => void stocksQuery.refetch()"
          />
          <p v-else-if="lowStocks.length === 0" class="text-xs text-text-secondary">
            Semua item gudang berada di atas batas minimum stok.
          </p>
          <ul v-else class="divide-y divide-border">
            <li
              v-for="item in lowStocks.slice(0, 6)"
              :key="`${item.item_id}-${item.warehouse_id}`"
              class="flex items-center justify-between gap-2 py-2.5 text-xs"
            >
              <div class="min-w-0">
                <p class="truncate font-semibold text-text-primary">{{ item.name }}</p>
                <p class="truncate text-text-secondary">
                  {{ item.sku }} di {{ item.warehouse_name }}
                </p>
              </div>
              <StatusBadge
                :tone="item.qty === 0 ? 'danger' : 'warning'"
                :label="`${item.qty} / min ${item.min_stock}`"
              />
            </li>
          </ul>
        </section>

        <LazySection>
          <template #fallback>
            <section class="rounded-lg border border-border bg-surface p-5">
              <CardListSkeleton :count="3" label="Memuat antrean persetujuan..." />
            </section>
          </template>

          <section class="rounded-lg border border-border bg-surface p-5">
            <div class="mb-3 flex items-center justify-between border-b border-border pb-3">
              <h3 class="font-display text-sm font-bold text-text-primary">
                Antrean Persetujuan
              </h3>
              <StatusBadge
                :tone="totalApprovals > 0 ? 'warning' : 'success'"
                :label="`${totalApprovals} item`"
              />
            </div>

            <div class="space-y-3 text-xs">
              <div
                v-if="canFinance"
                class="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-2"
              >
                <div>
                  <p class="font-semibold text-text-primary">Transaksi Pending</p>
                  <p class="text-text-secondary">
                    {{ pendingTransactions.length }} menunggu approval
                  </p>
                </div>
                <RouterLink
                  to="/finance"
                  class="inline-flex min-h-11 items-center font-semibold text-[#115E59] hover:underline dark:text-[#34D399] sm:min-h-0"
                >
                  Tinjau
                </RouterLink>
              </div>

              <div
                v-if="canAttendance"
                class="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-2"
              >
                <div>
                  <p class="font-semibold text-text-primary">Pengajuan Cuti/Sakit</p>
                  <p class="text-text-secondary">
                    {{ pendingAttendances.length }} menunggu HR/Owner
                  </p>
                </div>
                <RouterLink
                  to="/attendance"
                  class="inline-flex min-h-11 items-center font-semibold text-[#115E59] hover:underline dark:text-[#34D399] sm:min-h-0"
                >
                  Tinjau
                </RouterLink>
              </div>

              <div
                v-if="canViewPayrollQueue"
                class="flex items-center justify-between gap-2 rounded-md border border-border px-3 py-2"
              >
                <div>
                  <p class="font-semibold text-text-primary">Payroll Run Draft</p>
                  <p class="text-text-secondary">
                    {{ me.kpis.draft_payroll_runs }} siap diverifikasi
                  </p>
                </div>
                <RouterLink
                  to="/payroll"
                  class="inline-flex min-h-11 items-center font-semibold text-[#115E59] hover:underline dark:text-[#34D399] sm:min-h-0"
                >
                  Tinjau
                </RouterLink>
              </div>

              <p
                v-if="!canFinance && !canAttendance && !canViewPayrollQueue"
                class="text-text-secondary"
              >
                Tidak ada antrean persetujuan yang tersedia untuk role ini.
              </p>
            </div>
          </section>
        </LazySection>
      </aside>
    </div>
  </div>
</template>
