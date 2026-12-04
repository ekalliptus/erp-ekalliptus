<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useQuery } from '@tanstack/vue-query';
import type { ColumnDef } from '@tanstack/vue-table';
import { Eye } from 'lucide-vue-next';
import { computed, h, ref } from 'vue';
import DataTable from '../components/DataTable.vue';
import type { DataTableExportConfig, DataTableFilterOption } from '../components/dataTableTypes.ts';
import { TableSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import { erpApi, type AuditLogRow, type MeResponse } from '../lib/api.ts';
import { formatDateTimeId, formatPlatformLabel } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const canView = computed(() => hasPermission(me.value.permissions, 'audit', 'view'));
const moduleFilter = ref('all');
const selectedLog = ref<AuditLogRow | null>(null);

const auditQuery = useQuery({
  queryKey: computed(() => ['audit', 'logs', moduleFilter.value] as const),
  queryFn: () =>
    erpApi.rbac.auditLogs(moduleFilter.value === 'all' ? undefined : moduleFilter.value),
  enabled: canView,
});

const filterOptions: DataTableFilterOption[] = [
  { value: 'all', label: 'Semua Modul' },
  { value: 'finance', label: 'Finance' },
  { value: 'inventory', label: 'Inventory' },
  { value: 'attendance', label: 'Attendance' },
  { value: 'payroll', label: 'Payroll' },
  { value: 'rbac', label: 'RBAC' },
  { value: 'storage', label: 'Storage' },
];

const exportConfig: DataTableExportConfig<AuditLogRow> = {
  filename: 'audit-trail-myekalliptus.csv',
  headers: ['Waktu', 'Aktor', 'Platform', 'Modul', 'Aksi', 'Entitas'],
  mapRow: (l) => [
    l.created_at,
    l.actor_email || 'system',
    formatPlatformLabel(l.platform),
    l.module,
    l.action,
    l.entity_id ?? '',
  ],
};

const columns: Array<ColumnDef<AuditLogRow, unknown>> = [
  {
    accessorKey: 'created_at',
    header: 'Waktu',
    cell: ({ row }) =>
      h('span', { class: 'text-xs text-text-secondary' }, formatDateTimeId(row.original.created_at)),
  },
  {
    accessorKey: 'actor_name',
    header: 'Aktor',
    cell: ({ row }) =>
      h('div', [
        h('p', { class: 'font-semibold text-text-primary' }, row.original.actor_name || 'Sistem'),
        h('p', { class: 'text-xs text-text-secondary' }, row.original.actor_email || '-'),
      ]),
  },
  {
    id: 'platform',
    accessorFn: (row) => formatPlatformLabel(row.platform),
    header: 'Platform',
    cell: ({ row }) =>
      h(StatusBadge, {
        tone: row.original.platform === 'flutter' ? 'info' : 'accent',
        label: formatPlatformLabel(row.original.platform),
      }),
  },
  {
    accessorKey: 'module',
    header: 'Modul / Aksi',
    cell: ({ row }) =>
      h('div', [
        h('p', { class: 'font-semibold uppercase text-text-primary' }, row.original.module),
        h('p', { class: 'text-xs text-text-secondary' }, row.original.action),
      ]),
  },
  {
    accessorKey: 'entity_id',
    header: 'ID Entitas',
    cell: ({ row }) =>
      h(
        'span',
        { class: 'font-mono text-xs text-text-secondary' },
        (row.original.entity_id ?? '-').slice(0, 18),
      ),
  },
  {
    id: 'inspect',
    header: 'Diff',
    enableSorting: false,
    cell: ({ row }) =>
      h(
        'button',
        {
          type: 'button',
          onClick: () => {
            selectedLog.value = row.original;
          },
          class:
            'inline-flex min-h-11 items-center gap-1 rounded border border-border-strong px-2.5 py-1 text-xs font-semibold hover:bg-surface-subtle sm:min-h-0 sm:px-2',
        },
        [h(Eye, { class: 'h-3 w-3', 'aria-hidden': 'true' }), 'Lihat Data'],
      ),
  },
];
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Log Audit Ditolak"
    description="Role Anda tidak memiliki izin audit:view."
  />

  <div v-else class="space-y-6">
    <div>
      <h2 class="font-display text-lg font-bold text-text-primary">
        Immutable Audit Trail
      </h2>
      <p class="text-xs text-text-secondary">
        Rekam jejak seluruh perubahan data sensitif dari Web Command Center maupun Aplikasi Android
      </p>
    </div>

    <TableSkeleton
      v-if="auditQuery.isLoading.value"
      :columns="6"
      :rows="8"
      label="Memuat catatan audit trail..."
    />

    <ErrorState
      v-else-if="auditQuery.isError.value"
      :message="(auditQuery.error.value as Error).message"
      @retry="() => void auditQuery.refetch()"
    />

    <DataTable
      v-else
      :data="auditQuery.data.value?.audit_logs ?? []"
      :columns="columns"
      search-placeholder="Cari aktor, aksi, atau ID entitas..."
      filter-label="Modul"
      :filter-value="moduleFilter"
      :filter-options="filterOptions"
      :export-config="exportConfig"
      @filter-change="(val) => (moduleFilter = val)"
    >
      <template #empty>
        <EmptyState
          title="Belum ada catatan audit"
          description="Belum ada aktivitas yang cocok dengan filter modul atau kata kunci pencarian saat ini."
        />
      </template>
    </DataTable>

    <SlideOver
      :open="Boolean(selectedLog)"
      :title="selectedLog ? `Detail Audit: ${selectedLog.action}` : 'Detail Audit'"
      :subtitle="
        selectedLog
          ? `${selectedLog.module.toUpperCase()} (${formatPlatformLabel(selectedLog.platform)})`
          : undefined
      "
      @close="selectedLog = null"
    >
      <div v-if="selectedLog" class="space-y-4 text-xs">
        <div class="space-y-1">
          <p class="font-semibold text-text-primary">Before Data</p>
          <pre class="overflow-x-auto rounded-md border border-border bg-surface-subtle p-3 font-mono text-[11px] text-text-primary">{{ JSON.stringify(selectedLog.before_data, null, 2) }}</pre>
        </div>
        <div class="space-y-1">
          <p class="font-semibold text-text-primary">After Data</p>
          <pre class="overflow-x-auto rounded-md border border-border bg-surface-subtle p-3 font-mono text-[11px] text-text-primary">{{ JSON.stringify(selectedLog.after_data, null, 2) }}</pre>
        </div>
      </div>
    </SlideOver>
  </div>
</template>
