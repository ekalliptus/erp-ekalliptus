/**
 * What the printer maintenance tab shows and when it lets the user run something.
 * Kept free of Vue so it can be checked directly.
 */

export const MAINTENANCE_ACTIONS = [
  'clean_1',
  'clean_2',
  'clean_3',
  'verify_page',
  'quality_report',
  'align',
  'status_report',
  'paper_feed_clean',
  'smear_clean',
] as const;

export type MaintenanceAction = (typeof MAINTENANCE_ACTIONS)[number];

export type MaintenanceStatus =
  | 'queued'
  | 'running'
  | 'succeeded'
  | 'failed'
  | 'needs_scan'
  | 'unknown';

export interface MaintenanceRun {
  id: string;
  action: MaintenanceAction;
  status: MaintenanceStatus;
  requested_by_name: string | null;
  requested_at: string;
  started_at: string | null;
  finished_at: string | null;
  message: string | null;
}

export interface MaintenanceOverview {
  actions: MaintenanceAction[];
  available: boolean;
  busy: boolean;
  history: MaintenanceRun[];
}

export const MAINTENANCE_ACTION_LABELS: Record<MaintenanceAction, string> = {
  clean_1: 'Bersihkan nozzle (tingkat 1)',
  clean_2: 'Bersihkan nozzle (tingkat 2)',
  clean_3: 'Bersihkan nozzle (tingkat 3)',
  verify_page: 'Cetak halaman verifikasi',
  quality_report: 'Cetak halaman uji kualitas cetak',
  align: 'Selaraskan kepala cetak',
  status_report: 'Cetak laporan status printer',
  paper_feed_clean: 'Bersihkan roda penarik kertas',
  smear_clean: 'Bersihkan noda pada hasil cetak',
};

/** A sentence under each button saying what it does and what it costs. */
export const MAINTENANCE_ACTION_NOTES: Record<MaintenanceAction, string> = {
  clean_1:
    'Untuk garis-garis halus atau warna yang pudar. Memakai sedikit tinta dan tidak memakai kertas.',
  clean_2:
    'Pembersihan lebih dalam, bila hasil tingkat 1 belum bersih. Memakai lebih banyak tinta daripada tingkat 1.',
  clean_3:
    'Pembersihan paling dalam, bila tingkat 1 dan 2 belum membantu. Memakai tinta paling banyak.',
  verify_page: 'Mencetak satu halaman untuk melihat apakah hasil setelah pembersihan sudah bersih. Memakai satu lembar kertas.',
  quality_report:
    'Mencetak satu halaman pola warna dan garis untuk memeriksa kualitas cetak. Memakai satu lembar kertas.',
  align: 'Mencetak satu halaman penyelarasan. Setelah itu halaman harus dipindai di printer untuk menyelesaikannya.',
  status_report: 'Mencetak informasi printer, jaringan, dan perkiraan tinta. Memakai satu lembar kertas.',
  paper_feed_clean: 'Membersihkan roda yang menarik kertas, bila kertas sering macet atau kertas miring.',
  smear_clean: 'Membersihkan tinta yang menempel di dalam printer, bila hasil cetak bernoda.',
};

/** What each group is for, shown as the heading above its buttons. */
export const MAINTENANCE_GROUPS: ReadonlyArray<{ title: string; actions: MaintenanceAction[] }> = [
  {
    title: 'Periksa hasil cetak',
    actions: ['quality_report', 'verify_page'],
  },
  {
    title: 'Bersihkan nozzle',
    actions: ['clean_1', 'clean_2', 'clean_3'],
  },
  {
    title: 'Lainnya',
    actions: ['align', 'paper_feed_clean', 'smear_clean', 'status_report'],
  },
];

export const MAINTENANCE_STATUS_LABELS: Record<MaintenanceStatus, string> = {
  queued: 'Menunggu bridge',
  running: 'Berjalan',
  succeeded: 'Selesai',
  failed: 'Gagal',
  needs_scan: 'Menunggu pindai',
  unknown: 'Tidak diketahui',
};

export interface ActionAvailability {
  available: boolean;
  busy: boolean;
  supported: boolean;
  canMaintain: boolean;
}

/** Why the button is switched off, or `null` when it can be used. */
export function disabledReason(state: ActionAvailability): string | null {
  if (!state.canMaintain) {
    return 'Anda tidak memiliki izin untuk menjalankan perawatan.';
  }
  if (!state.supported) {
    return 'Printer ini tidak mendukung perawatan tersebut.';
  }
  if (state.busy) {
    return 'Masih ada perawatan yang berjalan. Tunggu sampai selesai.';
  }
  if (!state.available) {
    return 'Printer sedang offline atau sedang mencetak. Nyalakan printer dan pastikan bridge tersambung.';
  }
  return null;
}

/** What the page suggests doing after an action finished. It suggests; the user decides. */
export function nextMaintenanceStep(
  action: MaintenanceAction,
  results: Partial<Record<MaintenanceAction, MaintenanceStatus>>,
): MaintenanceAction | null {
  const outcome = results[action];
  if (outcome !== 'succeeded' && outcome !== 'needs_scan') return null;
  // After a cleaning, the useful next step is to look at the result. Whether it calls for a deeper
  // clean is judged from that page, which only the user can see.
  if (action === 'clean_1' || action === 'clean_2' || action === 'clean_3') return 'verify_page';
  return null;
}

function randomUuid(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

/**
 * The body sent to request an action. Pass the previous attempt to retry it: the same request id means
 * the ERP treats it as the same run, so a lost answer cannot clean the printer a second time.
 */
export function createRequestOptions(
  action: MaintenanceAction,
  previous?: { action: MaintenanceAction; request_id: string },
): { action: MaintenanceAction; request_id: string } {
  const request_id = previous?.action === action ? previous.request_id : randomUuid();
  return { action, request_id };
}

export function formatMaintenanceTime(iso: string | null, locale: string): string {
  if (!iso) return '-';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '-';
  return new Intl.DateTimeFormat(locale, {
    dateStyle: 'medium',
    timeStyle: 'short',
    timeZone: 'Asia/Jakarta',
  }).format(date);
}
