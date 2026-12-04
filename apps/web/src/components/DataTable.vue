<script setup lang="ts" generic="TData">
import {
  FlexRender,
  getCoreRowModel,
  getFilteredRowModel,
  getPaginationRowModel,
  getSortedRowModel,
  useVueTable,
  type ColumnDef,
  type RowSelectionState,
  type SortingState,
  type Updater,
} from '@tanstack/vue-table';
import { ArrowDown, ArrowUp, ArrowUpDown, Download, Search } from 'lucide-vue-next';
import { computed, h, ref, useId, useSlots } from 'vue';
import { downloadCsv } from '../lib/format.ts';
import type { DataTableExportConfig, DataTableFilterOption } from './dataTableTypes.ts';

const props = withDefaults(
  defineProps<{
    data: TData[];
    columns: Array<ColumnDef<TData, any>>;
    searchPlaceholder?: string;
    globalFilterFn?: (row: TData, query: string) => boolean;
    searchKeys?: Array<keyof TData & string>;
    filterLabel?: string;
    filterOptions?: DataTableFilterOption[];
    filterValue?: string;
    exportConfig?: DataTableExportConfig<TData>;
    enableSelection?: boolean;
    pageSize?: number;
  }>(),
  {
    searchPlaceholder: 'Cari data...',
    enableSelection: false,
    pageSize: 12,
  },
);

const emit = defineEmits<{
  'filter-change': [value: string];
  'update:filterValue': [value: string];
}>();

const slots = useSlots();
const searchId = useId();
const filterId = useId();
const sorting = ref<SortingState>([]);
const query = ref('');
const rowSelection = ref<RowSelectionState>({});

const filteredByQuery = computed(() => {
  const q = query.value.trim().toLowerCase();
  if (!q) return props.data;
  return props.data.filter((row) => {
    if (props.globalFilterFn) return props.globalFilterFn(row, q);
    if (props.searchKeys && props.searchKeys.length > 0) {
      return props.searchKeys.some((key) => {
        const val = row[key];
        return val !== null && val !== undefined && String(val).toLowerCase().includes(q);
      });
    }
    return JSON.stringify(row).toLowerCase().includes(q);
  });
});

const effectiveColumns = computed<Array<ColumnDef<TData, any>>>(() => {
  if (!props.enableSelection) return props.columns;
  const selectCol: ColumnDef<TData, any> = {
    id: '__select',
    header: ({ table: t }) =>
      h('input', {
        type: 'checkbox',
        'aria-label': 'Pilih semua baris pada halaman ini',
        checked: t.getIsAllPageRowsSelected(),
        onChange: t.getToggleAllPageRowsSelectedHandler(),
        class: 'h-4 w-4 rounded border-border-strong accent-accent',
      }),
    cell: ({ row }) =>
      h('input', {
        type: 'checkbox',
        'aria-label': 'Pilih baris',
        checked: row.getIsSelected(),
        disabled: !row.getCanSelect(),
        onChange: row.getToggleSelectedHandler(),
        class: 'h-4 w-4 rounded border-border-strong accent-accent',
      }),
    enableSorting: false,
  };
  return [selectCol, ...props.columns];
});

function applyUpdater<T>(updaterOrValue: Updater<T>, current: T): T {
  return typeof updaterOrValue === 'function'
    ? (updaterOrValue as (old: T) => T)(current)
    : updaterOrValue;
}

const table = useVueTable({
  data: filteredByQuery,
  get columns() {
    return effectiveColumns.value;
  },
  state: {
    get sorting() {
      return sorting.value;
    },
    get rowSelection() {
      return rowSelection.value;
    },
  },
  initialState: {
    pagination: { pageSize: props.pageSize },
  },
  get enableRowSelection() {
    return props.enableSelection;
  },
  onSortingChange: (updater) => {
    sorting.value = applyUpdater(updater, sorting.value);
  },
  onRowSelectionChange: (updater) => {
    rowSelection.value = applyUpdater(updater, rowSelection.value);
  },
  getCoreRowModel: getCoreRowModel(),
  getSortedRowModel: getSortedRowModel(),
  getFilteredRowModel: getFilteredRowModel(),
  getPaginationRowModel: getPaginationRowModel(),
});

const selectedRows = computed(() =>
  table.getSelectedRowModel().rows.map((r) => r.original),
);
const pageCount = computed(() => table.getPageCount());
const currentPage = computed(() => table.getState().pagination.pageIndex + 1);
const hasRowActions = computed(() => Boolean(slots['row-actions']));
const hasEmptySlot = computed(() => Boolean(slots.empty));
const hasBulkActions = computed(() => Boolean(slots['bulk-actions']));

function clearSelection(): void {
  rowSelection.value = {};
}

function handleFilterSelectChange(event: Event): void {
  const val = (event.target as HTMLSelectElement).value;
  emit('filter-change', val);
  emit('update:filterValue', val);
}

function handleExportCsv(): void {
  if (!props.exportConfig || filteredByQuery.value.length === 0) return;
  downloadCsv(
    props.exportConfig.filename,
    props.exportConfig.headers,
    filteredByQuery.value.map(props.exportConfig.mapRow),
  );
}
</script>

<template>
  <div class="space-y-3">
    <div class="flex flex-col gap-2.5 sm:flex-row sm:items-center sm:justify-between">
      <div class="flex min-w-0 flex-1 flex-wrap items-center gap-2">
        <div class="relative min-w-[210px] flex-1 sm:max-w-xs">
          <label :for="searchId" class="sr-only">
            {{ searchPlaceholder }}
          </label>
          <Search
            class="pointer-events-none absolute left-3 top-1/2 h-4 w-4 -translate-y-1/2 text-text-secondary"
            aria-hidden="true"
          />
          <input
            :id="searchId"
            v-model="query"
            type="search"
            :placeholder="searchPlaceholder"
            class="h-11 w-full rounded-md border border-border-strong bg-surface pl-9 pr-3 text-sm text-text-primary placeholder:text-text-secondary focus:border-accent sm:h-9"
          />
        </div>

        <div v-if="filterOptions" class="flex items-center gap-2">
          <label :for="filterId" class="text-xs font-medium text-text-secondary">
            {{ filterLabel || 'Filter' }}
          </label>
          <select
            :id="filterId"
            :value="filterValue ?? ''"
            class="h-11 rounded-md border border-border-strong bg-surface px-2.5 text-sm text-text-primary focus:border-accent sm:h-9"
            @change="handleFilterSelectChange"
          >
            <option v-for="opt in filterOptions" :key="opt.value" :value="opt.value">
              {{ opt.label }}
            </option>
          </select>
        </div>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <slot
          v-if="selectedRows.length > 0 && hasBulkActions"
          name="bulk-actions"
          :selected-rows="selectedRows"
          :clear-selection="clearSelection"
        />
        <button
          v-if="exportConfig && filteredByQuery.length > 0"
          type="button"
          class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9"
          @click="handleExportCsv"
        >
          <Download class="h-3.5 w-3.5" aria-hidden="true" />
          Export CSV
        </button>
      </div>
    </div>

    <slot v-if="filteredByQuery.length === 0 && hasEmptySlot" name="empty" />

    <div v-else class="overflow-hidden rounded-lg border border-border bg-surface">
      <div class="overflow-x-auto">
        <table class="w-full border-collapse text-left text-sm">
          <thead class="border-b border-border bg-surface-subtle">
            <tr v-for="headerGroup in table.getHeaderGroups()" :key="headerGroup.id">
              <th
                v-for="header in headerGroup.headers"
                :key="header.id"
                scope="col"
                :aria-sort="
                  header.column.getIsSorted() === 'asc'
                    ? 'ascending'
                    : header.column.getIsSorted() === 'desc'
                      ? 'descending'
                      : 'none'
                "
                class="whitespace-nowrap px-3.5 py-2.5 text-xs font-semibold uppercase tracking-wide text-text-secondary"
              >
                <template v-if="!header.isPlaceholder">
                  <button
                    v-if="header.column.getCanSort()"
                    type="button"
                    class="inline-flex items-center gap-1 text-left font-semibold text-text-secondary hover:text-text-primary"
                    @click="header.column.getToggleSortingHandler()?.($event)"
                  >
                    <FlexRender
                      :render="header.column.columnDef.header"
                      :props="header.getContext()"
                    />
                    <ArrowUp
                      v-if="header.column.getIsSorted() === 'asc'"
                      class="h-3.5 w-3.5"
                      aria-hidden="true"
                    />
                    <ArrowDown
                      v-else-if="header.column.getIsSorted() === 'desc'"
                      class="h-3.5 w-3.5"
                      aria-hidden="true"
                    />
                    <ArrowUpDown
                      v-else
                      class="h-3.5 w-3.5 opacity-60"
                      aria-hidden="true"
                    />
                  </button>
                  <FlexRender
                    v-else
                    :render="header.column.columnDef.header"
                    :props="header.getContext()"
                  />
                </template>
              </th>
              <th
                v-if="hasRowActions"
                scope="col"
                class="whitespace-nowrap px-3.5 py-2.5 text-xs font-semibold uppercase tracking-wide text-text-secondary"
              >
                Aksi
              </th>
            </tr>
          </thead>
          <tbody class="divide-y divide-border">
            <tr
              v-for="row in table.getRowModel().rows"
              :key="row.id"
              class="hover:bg-surface-subtle/60"
            >
              <td
                v-for="cell in row.getVisibleCells()"
                :key="cell.id"
                class="whitespace-nowrap px-3.5 py-2.5 text-sm text-text-primary"
              >
                <FlexRender
                  :render="cell.column.columnDef.cell"
                  :props="cell.getContext()"
                />
              </td>
              <td
                v-if="hasRowActions"
                class="whitespace-nowrap px-3.5 py-2.5 text-sm text-text-primary"
              >
                <slot name="row-actions" :row="row.original" />
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <div
        v-if="pageCount > 1"
        class="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-surface-subtle/50 px-3.5 py-2.5 text-xs text-text-secondary"
      >
        <span class="tabular-nums">
          Halaman <strong class="text-text-primary">{{ currentPage }}</strong> dari
          <strong class="text-text-primary">{{ pageCount }}</strong>
          ({{ filteredByQuery.length }} baris)
        </span>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            :disabled="!table.getCanPreviousPage()"
            class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0 sm:px-2.5"
            @click="table.previousPage()"
          >
            Sebelumnya
          </button>
          <button
            type="button"
            :disabled="!table.getCanNextPage()"
            class="min-h-11 rounded border border-border-strong bg-surface px-3 py-1 font-medium text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:min-h-0 sm:px-2.5"
            @click="table.nextPage()"
          >
            Berikutnya
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
