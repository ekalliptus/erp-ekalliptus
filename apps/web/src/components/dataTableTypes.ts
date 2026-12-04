export interface DataTableFilterOption {
  label: string;
  value: string;
}

export interface DataTableExportConfig<TData = unknown> {
  filename: string;
  headers: string[];
  mapRow: (row: TData) => Array<unknown>;
}
