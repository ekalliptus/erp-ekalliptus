<script setup lang="ts">
import {
  hasPermission,
  PRINT_COLOR_MODES,
  PRINT_FITS,
  PRINT_ORIENTATIONS,
  PRINT_PAPER_SIZES,
  PRINT_QUALITIES,
  type PrintColorMode,
  type PrintFit,
  type PrintOrientation,
  type PrintPaperSize,
  type PrintQuality,
} from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import {
  Check,
  CheckCircle2,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  KeyRound,
  Lock,
  MessageSquare,
  Pencil,
  Plus,
  Printer,
  QrCode,
  RefreshCw,
  RotateCcw,
  Search,
  Trash2,
  Upload,
  Usb,
  Wallet,
  Wifi,
  WifiOff,
  XCircle,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId, watch } from 'vue';
import PrinterMaintenancePanel from '../components/PrinterMaintenancePanel.vue';
import QrCodeCanvas from '../components/QrCodeCanvas.vue';
import { ModulePageSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge, type BadgeTone } from '../components/statusBadge.ts';
import {
  erpApi,
  uploadFileViaPresign,
  type MeResponse,
  type PrintDeviceRow,
  type PrintJobRow,
  type PrintJobStatus,
  type PrintPricingRuleRow,
} from '../lib/api.ts';
import { formatDateTimeId, formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import {
  extractPrinterConnectivity,
  getTransportBadgeMeta,
  validateWifiProvisionInput,
  type WifiSecurityMode,
} from '../lib/printerWifi.ts';
import { useErpRealtime } from '../lib/realtime.ts';

type ActiveTab = 'queue' | 'pricing' | 'devices' | 'maintenance';
type StatusFilter = 'all' | 'pending_approval' | 'in_progress' | 'printed' | 'failed' | 'rejected';

interface PricingDraft {
  price: string;
  duplex: string;
  active: boolean;
}

const STATUS_META: Record<PrintJobStatus, { label: string; tone: BadgeTone }> = {
  pending_approval: { label: 'Menunggu Approval', tone: 'warning' },
  approved: { label: 'Disetujui', tone: 'info' },
  queued: { label: 'Dalam Antrean', tone: 'info' },
  printing: { label: 'Sedang Mencetak', tone: 'accent' },
  printed: { label: 'Selesai Cetak', tone: 'success' },
  rejected: { label: 'Ditolak', tone: 'danger' },
  failed: { label: 'Gagal', tone: 'danger' },
  cancelled: { label: 'Dibatalkan', tone: 'neutral' },
};

const SOURCE_LABELS: Record<PrintJobRow['source'], string> = {
  whatsapp: 'WhatsApp',
  manual_web: 'Manual Web',
  manual_mobile: 'Manual Mobile',
};

const STATUS_FILTERS: ReadonlyArray<{ id: StatusFilter; label: string }> = [
  { id: 'all', label: 'Semua' },
  { id: 'pending_approval', label: 'Menunggu' },
  { id: 'in_progress', label: 'Antre / Cetak' },
  { id: 'printed', label: 'Selesai' },
  { id: 'failed', label: 'Gagal' },
  { id: 'rejected', label: 'Ditolak' },
];

const PRINTER_REALTIME_KEYS = [['printer'], ['me']] as const;

function parsePageRangeCountClient(
  pageRange: string,
  detectedPageCount: number,
): { pages: number; error: string | null } {
  const maxPages = Math.max(1, detectedPageCount);
  const trimmed = pageRange.trim();
  if (!trimmed) return { pages: maxPages, error: null };

  const unique = new Set<number>();
  for (const rawPart of trimmed.split(',')) {
    const part = rawPart.trim();
    if (!part) continue;
    const m = /^(\d+)\s*-\s*(\d+)$/.exec(part);
    if (m) {
      const start = Number.parseInt(m[1], 10);
      const end = Number.parseInt(m[2], 10);
      if (start < 1 || end < start) {
        return { pages: maxPages, error: `Rentang "${part}" tidak valid.` };
      }
      if (end > maxPages) {
        return { pages: maxPages, error: `Halaman ${end} melebihi ${maxPages} hal.` };
      }
      for (let i = start; i <= end; i += 1) unique.add(i);
      continue;
    }
    if (/^\d+$/.test(part)) {
      const n = Number.parseInt(part, 10);
      if (n < 1 || n > maxPages) {
        return { pages: maxPages, error: `Halaman ${n} di luar rentang 1-${maxPages}.` };
      }
      unique.add(n);
      continue;
    }
    return { pages: maxPages, error: `Format "${part}" tidak valid (contoh: 1-3,5).` };
  }
  return { pages: Math.max(1, unique.size), error: null };
}

function calcTotalBigInt(params: {
  pages: number;
  copies: number;
  pricePerPage: bigint;
  duplex: boolean;
  duplexDiscount: bigint;
  discount: bigint;
}): { unit: bigint; total: bigint } {
  const unit = params.duplex
    ? params.pricePerPage > params.duplexDiscount
      ? params.pricePerPage - params.duplexDiscount
      : 0n
    : params.pricePerPage;
  const gross = unit * BigInt(Math.max(1, params.pages)) * BigInt(Math.max(1, params.copies));
  const total = gross > params.discount ? gross - params.discount : 0n;
  return { unit, total };
}

function formatBytes(raw: string): string {
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return '-';
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(2)} MB`;
}

function getStatusMeta(status: PrintJobStatus): { label: string; tone: BadgeTone } {
  return STATUS_META[status] ?? { label: status, tone: 'neutral' };
}

const REASON_LABELS: Record<string, string> = {
  'media-empty-report': 'Baki kertas kosong (cek & isi ulang kertas)',
  'media-empty': 'Kertas printer habis',
  'media-needed': 'Printer menunggu kertas dimasukkan',
  'media-jam': 'Kertas macet di dalam printer',
  'toner-empty': 'Tinta / toner habis',
  'marker-supply-empty': 'Tinta warna printer habis',
  'marker-supply-low': 'Tinta printer menipis',
  'toner-low': 'Tinta / toner menipis',
  offline: 'Printer tidak merespons di Wi-Fi',
  paused: 'Antrean printer sedang dijeda',
  'door-open': 'Penutup printer terbuka',
  'cover-open': 'Penutup printer terbuka',
};

function formatPrinterReasons(reasons?: string[] | null): string | null {
  if (!reasons || reasons.length === 0) return null;
  const normalized = reasons
    .map((r) => r.trim())
    .filter((r) => r && r !== 'none' && r !== 'other');
  if (normalized.length === 0) return null;
  return normalized.map((r) => REASON_LABELS[r.toLowerCase()] ?? r).join('; ');
}

function getDeviceHealthMeta(dev: PrintDeviceRow): { tone: BadgeTone; label: string } {
  if (!dev.is_online) {
    return { tone: 'danger', label: 'Bridge Offline' };
  }
  const reasons = new Set((dev.printer_state_reasons ?? []).map((r) => r.trim().toLowerCase()));
  if (
    dev.printer_state === 'stopped' ||
    reasons.has('media-jam') ||
    reasons.has('door-open') ||
    reasons.has('cover-open') ||
    reasons.has('offline')
  ) {
    return { tone: 'danger', label: `Printer Bermasalah (${dev.printer_state})` };
  }
  if (
    reasons.has('media-empty-report') ||
    reasons.has('media-empty') ||
    reasons.has('media-needed') ||
    reasons.has('marker-supply-empty') ||
    reasons.has('marker-supply-low') ||
    reasons.has('toner-low')
  ) {
    return { tone: 'warning', label: `Perlu Cek Printer (${dev.printer_state})` };
  }
  if (dev.printer_state === 'processing') {
    return { tone: 'info', label: 'Sedang Mencetak' };
  }
  return { tone: 'success', label: `Bridge Online (${dev.printer_state})` };
}

function isTankPrinterModel(model?: string | null): boolean {
  return /smart\s*tank|ink\s*tank|ecotank|megatank|pixma\s*g/i.test(model ?? '');
}

function detectInkChannel(rawName: string, rawColor?: string | null): 'cyan' | 'magenta' | 'yellow' | 'black' | 'other' {
  const n = rawName.toLowerCase();
  if (n.includes('cyan')) return 'cyan';
  if (n.includes('magenta')) return 'magenta';
  if (n.includes('yellow')) return 'yellow';
  if (n.includes('black') || n.includes('hitam')) return 'black';
  const c = (rawColor ?? '').trim().toLowerCase();
  if (c === '#00ffff' || c === '#06b6d4') return 'cyan';
  if (c === '#ff00ff' || c === '#ec4899') return 'magenta';
  if (c === '#ffff00' || c === '#eab308') return 'yellow';
  if (c === '#000000') return 'black';
  return 'other';
}

function formatInkName(rawName: string): string {
  const n = rawName.toLowerCase();
  if (n.includes('cyan')) return 'Cyan';
  if (n.includes('magenta')) return 'Magenta';
  if (n.includes('yellow')) return 'Yellow';
  if (n.includes('black') || n.includes('hitam')) return 'Black';
  const cleaned = rawName.replace(/\s+ink$/i, '').trim();
  if (!cleaned) return 'Ink';
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

function getInkVisual(
  ink: { name: string; level?: number | null; color?: string | null },
  isTank: boolean,
): {
  displayName: string;
  statusLabel: string;
  titleText: string;
  barWidthPct: number;
  barClass: string;
  fallbackColor: string;
  statusClass: string;
} {
  const displayName = formatInkName(ink.name);
  const channel = detectInkChannel(ink.name, ink.color);
  const barClass =
    channel === 'cyan'
      ? 'bg-[#0E7490] dark:bg-[#22D3EE]'
      : channel === 'magenta'
        ? 'bg-[#DB2777] dark:bg-[#F472B6]'
        : channel === 'yellow'
          ? 'bg-[#A16207] dark:bg-[#FACC15]'
          : channel === 'black'
            ? 'bg-[#1F2937] dark:bg-[#CBD5E1]'
            : '';
  const fallbackColor = ink.color || '#115E59';

  if (ink.level === null || ink.level === undefined || ink.level < 0) {
    return {
      displayName,
      statusLabel: 'N/A',
      titleText: `${displayName}: tidak terbaca`,
      barWidthPct: 0,
      barClass,
      fallbackColor,
      statusClass: 'text-text-secondary',
    };
  }

  const clamped = Math.max(0, Math.min(100, ink.level));
  if (isTank) {
    if (clamped <= 5) {
      return {
        displayName,
        statusLabel: 'Habis',
        titleText: `${displayName}: Habis (sensor IPP: ${clamped}%; cek fisik pada tangki printer)`,
        barWidthPct: Math.max(8, clamped),
        barClass,
        fallbackColor,
        statusClass: 'text-[#B91C1C] dark:text-[#FCA5A5]',
      };
    }
    if (clamped <= 15) {
      return {
        displayName,
        statusLabel: 'Rendah',
        titleText: `${displayName}: Rendah (sensor IPP: ${clamped}%; cek fisik pada tangki printer)`,
        barWidthPct: Math.max(15, clamped),
        barClass,
        fallbackColor,
        statusClass: 'text-[#B45309] dark:text-[#FCD34D]',
      };
    }
    return {
      displayName,
      statusLabel: 'Normal',
      titleText: `${displayName}: Normal (sensor IPP: ${clamped}%; cek fisik pada tangki printer)`,
      barWidthPct: 100,
      barClass,
      fallbackColor,
      statusClass: 'text-text-secondary',
    };
  }

  const statusClass =
    clamped <= 5
      ? 'text-[#B91C1C] dark:text-[#FCA5A5]'
      : clamped <= 15
        ? 'text-[#B45309] dark:text-[#FCD34D]'
        : 'text-text-secondary';

  return {
    displayName,
    statusLabel: `${clamped}%`,
    titleText: `${displayName}: ${clamped}%`,
    barWidthPct: clamped,
    barClass,
    fallbackColor,
    statusClass,
  };
}

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const qc = useQueryClient();
const baseId = useId();

const canView = computed(() => hasPermission(me.value.permissions, 'printer', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'printer', 'create'));
const canUpdate = computed(() => hasPermission(me.value.permissions, 'printer', 'update'));
const canDelete = computed(() => hasPermission(me.value.permissions, 'printer', 'delete'));
const canApprove = computed(() => hasPermission(me.value.permissions, 'printer', 'approve'));
const canMaintain = computed(() => hasPermission(me.value.permissions, 'printer', 'maintain'));
const canPairWhatsapp = computed(() => canCreate.value || canUpdate.value);
const canFinanceView = computed(() => hasPermission(me.value.permissions, 'finance', 'view'));
const canFinancePost = computed(
  () => hasPermission(me.value.permissions, 'finance', 'create') || canApprove.value,
);

useErpRealtime({
  feed: 'erp:printer',
  enabled: canView,
  queryKeysToInvalidate: PRINTER_REALTIME_KEYS,
});

const tab = ref<ActiveTab>('queue');
const statusFilter = ref<StatusFilter>('all');
const searchQuery = ref('');
const selectedJobId = ref<string | null>(null);
const manualModalOpen = ref(false);
const deviceModalOpen = ref(false);
const editingDeviceId = ref<string | null>(null);
const waDeviceId = ref<string | null>(null);
const deletingDevice = ref<PrintDeviceRow | null>(null);
const qrPanelExpanded = ref(true);
const linkCodeCopied = ref(false);
const revealedToken = ref<{ deviceName: string; token: string } | null>(null);
const tokenCopied = ref(false);
const bannerNotice = ref<{ kind: 'success' | 'error'; text: string } | null>(null);

let linkCodeTimer: ReturnType<typeof setTimeout> | null = null;
let waCodeTimer: ReturnType<typeof setTimeout> | null = null;

function setBanner(kind: 'success' | 'error', text: string) {
  bannerNotice.value = { kind, text };
}

const devicesQuery = useQuery({
  queryKey: ['printer', 'devices'],
  queryFn: erpApi.printer.devices,
  enabled: canView,
  refetchInterval: (query) => {
    const list = query.state.data?.devices ?? [];
    const activePairingOrCmd = list.some(
      (d) => Boolean(d.pending_command) || (d.is_online && d.openwa_status === 'qr_required'),
    );
    return activePairingOrCmd ? 5_000 : 60_000;
  },
  refetchIntervalInBackground: false,
});

const pricingQuery = useQuery({
  queryKey: ['printer', 'pricing'],
  queryFn: erpApi.printer.pricing,
  enabled: canView,
});

const jobsQuery = useQuery({
  queryKey: computed(() => ['printer', 'jobs', statusFilter.value, searchQuery.value] as const),
  queryFn: () =>
    erpApi.printer.jobs({
      status: statusFilter.value,
      q: searchQuery.value,
      limit: 80,
    }),
  enabled: canView,
  refetchInterval: (query) => {
    const list = query.state.data?.jobs ?? [];
    const hasInFlightJob = list.some(
      (j) => j.status === 'pending_approval' || j.status === 'queued' || j.status === 'printing',
    );
    return hasInFlightJob ? 15_000 : 60_000;
  },
  refetchIntervalInBackground: false,
});

const accountsQuery = useQuery({
  queryKey: ['finance', 'accounts'],
  queryFn: erpApi.finance.accounts,
  enabled: computed(() => canView.value && canFinanceView.value),
});

const jobDetailQuery = useQuery({
  queryKey: computed(() => ['printer', 'job', selectedJobId.value] as const),
  queryFn: () => erpApi.printer.jobDetail(selectedJobId.value!),
  enabled: computed(() => canView.value && Boolean(selectedJobId.value)),
});

const pricingMap = computed(() => {
  const map = new Map<string, PrintPricingRuleRow>();
  for (const rule of pricingQuery.data.value?.pricing_rules ?? []) {
    map.set(`${rule.paper_size}:${rule.color_mode}`, rule);
  }
  return map;
});

const devices = computed(() => devicesQuery.data.value?.devices ?? []);
const pricingRules = computed(() => pricingQuery.data.value?.pricing_rules ?? []);
const jobs = computed(() => jobsQuery.data.value?.jobs ?? []);
const accounts = computed(() => (accountsQuery.data.value?.accounts ?? []).filter((a) => a.is_active));

const summary = computed(
  () =>
    jobsQuery.data.value?.summary ?? {
      pending_approval: 0,
      queued: 0,
      printing: 0,
      failed: 0,
      printed_today: 0,
      revenue_today: '0',
    },
);

const primaryDevice = computed(() => {
  const list = devices.value;
  return list.find((d) => d.is_online) ?? list[0] ?? null;
});

const primaryInkItems = computed(() => {
  const dev = primaryDevice.value;
  if (!dev?.ink_levels?.length) return [];
  const isTank = isTankPrinterModel(dev.model);
  return dev.ink_levels.map((ink) => getInkVisual(ink, isTank));
});

const pairingDevice = computed(() => {
  return devices.value.find((d) => d.is_online && d.openwa_status === 'qr_required') ?? null;
});

const waDevice = computed(() => devices.value.find((d) => d.id === waDeviceId.value) ?? null);
const editingDevice = computed(() =>
  editingDeviceId.value ? (devices.value.find((d) => d.id === editingDeviceId.value) ?? null) : null,
);
const editingConnectivity = computed(() =>
  extractPrinterConnectivity(editingDevice.value?.capabilities ?? null),
);

const tabs = computed(() => [
  { id: 'queue' as const, label: `Antrean Cetak (${jobs.value.length})` },
  { id: 'pricing' as const, label: `Tarif Cetak (${pricingRules.value.length})` },
  { id: 'devices' as const, label: `Perangkat & Bridge (${devices.value.length})` },
  { id: 'maintenance' as const, label: 'Perawatan' },
]);

function invalidatePrinter() {
  void qc.invalidateQueries({ queryKey: ['printer'] });
  void qc.invalidateQueries({ queryKey: ['me'] });
}

async function copyLinkCode(code: string) {
  try {
    await navigator.clipboard.writeText(code);
    linkCodeCopied.value = true;
    if (linkCodeTimer) clearTimeout(linkCodeTimer);
    linkCodeTimer = setTimeout(() => {
      linkCodeCopied.value = false;
    }, 2000);
  } catch {
    setBanner('error', 'Gagal menyalin kode pairing ke clipboard.');
  }
}

async function copyRevealedToken(token: string) {
  try {
    await navigator.clipboard.writeText(token);
    tokenCopied.value = true;
  } catch {
    setBanner('error', 'Gagal menyalin token ke clipboard.');
  }
}

// Delete device mutation
const deleteDeviceMut = useMutation({
  mutationFn: (id: string) => erpApi.printer.deleteDevice(id),
  onSuccess: (_res, id) => {
    const targetName = deletingDevice.value?.device_name || 'Perangkat';
    deletingDevice.value = null;
    if (waDeviceId.value === id) waDeviceId.value = null;
    if (editingDeviceId.value === id) editingDeviceId.value = null;
    setBanner('success', `Perangkat "${targetName}" dihapus permanen.`);
    invalidatePrinter();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal menghapus perangkat bridge.');
  },
});

// Escape key handling for confirmation/token modals
function onModalEscape(e: KeyboardEvent) {
  if (e.key !== 'Escape') return;
  if (revealedToken.value) {
    e.preventDefault();
    revealedToken.value = null;
    return;
  }
  if (deletingDevice.value && !deleteDeviceMut.isPending.value) {
    e.preventDefault();
    deletingDevice.value = null;
  }
}

watch(
  [deletingDevice, revealedToken],
  ([del, tok], _prev, onCleanup) => {
    if (!del && !tok) return;
    window.addEventListener('keydown', onModalEscape);
    onCleanup(() => {
      window.removeEventListener('keydown', onModalEscape);
    });
  },
  { flush: 'post' },
);

// Pricing matrix state & mutation
const pricingDrafts = ref<Record<string, PricingDraft>>({});

watch(
  pricingRules,
  (rules) => {
    const next: Record<string, PricingDraft> = {};
    for (const r of rules) {
      next[`${r.paper_size}:${r.color_mode}`] = {
        price: r.price_per_page,
        duplex: r.duplex_discount_per_page,
        active: r.is_active,
      };
    }
    pricingDrafts.value = next;
  },
  { immediate: true },
);

function getPricingDraft(r: PrintPricingRuleRow): PricingDraft {
  const key = `${r.paper_size}:${r.color_mode}`;
  return (
    pricingDrafts.value[key] ?? {
      price: r.price_per_page,
      duplex: r.duplex_discount_per_page,
      active: r.is_active,
    }
  );
}

function updatePricingPrice(r: PrintPricingRuleRow, event: Event) {
  const input = event.target as HTMLInputElement;
  const cleaned = input.value.replace(/\D/g, '');
  if (input.value !== cleaned) input.value = cleaned;
  const key = `${r.paper_size}:${r.color_mode}`;
  const current = getPricingDraft(r);
  pricingDrafts.value = {
    ...pricingDrafts.value,
    [key]: { ...current, price: cleaned },
  };
}

function updatePricingDuplex(r: PrintPricingRuleRow, event: Event) {
  const input = event.target as HTMLInputElement;
  const cleaned = input.value.replace(/\D/g, '');
  if (input.value !== cleaned) input.value = cleaned;
  const key = `${r.paper_size}:${r.color_mode}`;
  const current = getPricingDraft(r);
  pricingDrafts.value = {
    ...pricingDrafts.value,
    [key]: { ...current, duplex: cleaned },
  };
}

function updatePricingActive(r: PrintPricingRuleRow, event: Event) {
  const checked = (event.target as HTMLInputElement).checked;
  const key = `${r.paper_size}:${r.color_mode}`;
  const current = getPricingDraft(r);
  pricingDrafts.value = {
    ...pricingDrafts.value,
    [key]: { ...current, active: checked },
  };
}

const savePricingMut = useMutation({
  mutationFn: erpApi.printer.upsertPricing,
  onSuccess: (res) => {
    setBanner(
      'success',
      `Tarif ${res.pricing_rule.paper_size.toUpperCase()} (${res.pricing_rule.color_mode}) diperbarui menjadi ${formatRupiah(res.pricing_rule.price_per_page)}.`,
    );
    invalidatePrinter();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal menyimpan tarif.');
  },
});

// Device token rotation
const rotateTokenMut = useMutation({
  mutationFn: (id: string) => erpApi.printer.rotateDeviceToken(id),
  onSuccess: (res) => {
    tokenCopied.value = false;
    revealedToken.value = { deviceName: res.device.device_name, token: res.agent_token };
    invalidatePrinter();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal memutar token.');
  },
});

// Job detail panel state & mutations
const jobPaperSize = ref<PrintPaperSize>('a4');
const jobColorMode = ref<PrintColorMode>('color');
const jobQuality = ref<PrintQuality>('normal');
const jobCopies = ref('1');
const jobOrientation = ref<PrintOrientation>('auto');
const jobFit = ref<PrintFit>('contain');
const jobBorderless = ref(false);
const jobDuplex = ref(false);
const jobPageRange = ref('');
const jobDiscountDigits = ref('0');
const jobDeviceId = ref('');
const jobAutoPostFinance = ref(true);
const jobFinanceAccountId = ref('');
const jobRejectReason = ref('');

const activeJob = computed(() => jobDetailQuery.data.value?.job ?? null);
const activeJobDownloadUrl = computed(() => jobDetailQuery.data.value?.download_url ?? null);

watch(
  () => (activeJob.value ? `${activeJob.value.id}:${activeJob.value.updated_at}` : ''),
  (key) => {
    if (!key || !activeJob.value) return;
    const job = activeJob.value;
    jobPaperSize.value = job.paper_size;
    jobColorMode.value = job.color_mode;
    jobQuality.value = job.quality;
    jobCopies.value = String(job.copies);
    jobOrientation.value = job.orientation;
    jobFit.value = job.fit;
    jobBorderless.value = job.borderless;
    jobDuplex.value = job.duplex;
    jobPageRange.value = job.page_range ?? '';
    jobDiscountDigits.value = job.discount_amount || '0';
    jobDeviceId.value = job.device_id ?? primaryDevice.value?.id ?? devices.value[0]?.id ?? '';
    jobAutoPostFinance.value = true;
    jobFinanceAccountId.value = job.finance_account_id ?? accounts.value[0]?.id ?? '';
    jobRejectReason.value = '';
  },
  { immediate: true },
);

watch(accounts, (list) => {
  if (!jobFinanceAccountId.value && list.length > 0) {
    jobFinanceAccountId.value = list[0].id;
  }
  if (!manualFinanceAccountId.value && list.length > 0) {
    manualFinanceAccountId.value = list[0].id;
  }
});

watch(devices, (list) => {
  if (!jobDeviceId.value && list.length > 0) {
    jobDeviceId.value = (list.find((d) => d.is_online) ?? list[0]).id;
  }
});

const jobIsPending = computed(() => activeJob.value?.status === 'pending_approval');
const jobCopiesInt = computed(() =>
  Math.min(99, Math.max(1, Number.parseInt(jobCopies.value || '1', 10) || 1)),
);
const jobPageRangeCalc = computed(() =>
  parsePageRangeCountClient(jobPageRange.value, activeJob.value?.detected_page_count ?? 1),
);
const jobActiveRule = computed(() =>
  pricingMap.value.get(`${jobPaperSize.value}:${jobColorMode.value}`),
);
const jobPricePerPage = computed(() =>
  BigInt(jobActiveRule.value?.price_per_page ?? activeJob.value?.unit_price_per_page ?? '1500'),
);
const jobDuplexDiscount = computed(() =>
  BigInt(jobActiveRule.value?.duplex_discount_per_page ?? '0'),
);
const jobDiscountBig = computed(() => BigInt(jobDiscountDigits.value.replace(/\D/g, '') || '0'));
const jobCalc = computed(() =>
  calcTotalBigInt({
    pages: jobPageRangeCalc.value.pages,
    copies: jobCopiesInt.value,
    pricePerPage: jobPricePerPage.value,
    duplex: jobDuplex.value,
    duplexDiscount: jobDuplexDiscount.value,
    discount: jobDiscountBig.value,
  }),
);
const jobIsImage = computed(() => Boolean(activeJob.value?.file_mime.startsWith('image/')));
const jobIsPdf = computed(() =>
  Boolean(
    activeJob.value &&
      (activeJob.value.file_mime === 'application/pdf' ||
        activeJob.value.file_name.toLowerCase().endsWith('.pdf')),
  ),
);
const jobCanReject = computed(() =>
  Boolean(
    activeJob.value &&
      ['pending_approval', 'queued', 'printing'].includes(activeJob.value.status),
  ),
);
const jobCanReprint = computed(() =>
  Boolean(
    activeJob.value &&
      ['printed', 'failed', 'printing'].includes(activeJob.value.status) &&
      !activeJob.value.file_deleted_at,
  ),
);

function handleJobDiscountInput(event: Event) {
  const input = event.target as HTMLInputElement;
  const cleaned = input.value.replace(/\D/g, '');
  if (input.value !== cleaned) input.value = cleaned;
  jobDiscountDigits.value = cleaned;
}

function handleJobCompleted(msg: string) {
  setBanner('success', msg);
  invalidatePrinter();
  void jobDetailQuery.refetch();
}

const saveOptionsMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.updateJobOptions(job.id, {
      paper_size: jobPaperSize.value,
      color_mode: jobColorMode.value,
      quality: jobQuality.value,
      copies: jobCopiesInt.value,
      orientation: jobOrientation.value,
      fit: jobFit.value,
      borderless: jobBorderless.value,
      duplex: jobDuplex.value,
      page_range: jobPageRange.value.trim() || null,
      discount_amount: jobDiscountBig.value.toString(),
    });
  },
  onSuccess: (res) => handleJobCompleted(`Opsi cetak ${res.job.job_code} disimpan.`),
  onError: (err) =>
    setBanner('error', err instanceof Error ? err.message : 'Gagal menyimpan opsi cetak.'),
});

const approveJobMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.approveJob(job.id, {
      paper_size: jobPaperSize.value,
      color_mode: jobColorMode.value,
      quality: jobQuality.value,
      copies: jobCopiesInt.value,
      orientation: jobOrientation.value,
      fit: jobFit.value,
      borderless: jobBorderless.value,
      duplex: jobDuplex.value,
      page_range: jobPageRange.value.trim() || null,
      discount_amount: jobDiscountBig.value.toString(),
      device_id: jobDeviceId.value || null,
      auto_post_finance: Boolean(jobAutoPostFinance.value && jobFinanceAccountId.value),
      finance_account_id:
        jobAutoPostFinance.value && jobFinanceAccountId.value ? jobFinanceAccountId.value : null,
    });
  },
  onSuccess: (res) =>
    handleJobCompleted(`Job ${res.job.job_code} disetujui dan masuk antrean print bridge.`),
  onError: (err) => setBanner('error', err instanceof Error ? err.message : 'Gagal menyetujui job.'),
});

const rejectJobMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.rejectJob(job.id, jobRejectReason.value.trim());
  },
  onSuccess: (res) => handleJobCompleted(`Job ${res.job.job_code} ditolak.`),
  onError: (err) => setBanner('error', err instanceof Error ? err.message : 'Gagal menolak job.'),
});

const reprintJobMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.reprintJob(job.id, {
      device_id: jobDeviceId.value || null,
    });
  },
  onSuccess: (res) =>
    handleJobCompleted(`Job ${res.job.job_code} dimasukkan ke antrean cetak ulang.`),
  onError: (err) => setBanner('error', err instanceof Error ? err.message : 'Gagal cetak ulang.'),
});

const postFinMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.postFinance(job.id, jobFinanceAccountId.value);
  },
  onSuccess: () =>
    handleJobCompleted(`Pendapatan ${activeJob.value?.job_code ?? ''} tercatat ke rekening kas.`),
  onError: (err) =>
    setBanner('error', err instanceof Error ? err.message : 'Gagal mencatat ke keuangan.'),
});

const delFileMut = useMutation({
  mutationFn: () => {
    const job = activeJob.value;
    if (!job) throw new Error('Detail job tidak tersedia.');
    return erpApi.printer.deleteJobFile(job.id);
  },
  onSuccess: (res) =>
    handleJobCompleted(`File dokumen ${res.job.job_code} telah dihapus permanen.`),
  onError: (err) => setBanner('error', err instanceof Error ? err.message : 'Gagal menghapus file.'),
});

// Manual upload form state
const manualFileInputRef = ref<HTMLInputElement | null>(null);
const manualFile = ref<File | null>(null);
const manualCustomerName = ref('');
const manualCustomerNote = ref('');
const manualPaperSize = ref<PrintPaperSize>('a4');
const manualColorMode = ref<PrintColorMode>('color');
const manualCopies = ref('1');
const manualPageCount = ref('1');
const manualAutoApprove = ref(false);
const manualAutoPostFinance = ref(false);
const manualFinanceAccountId = ref('');
const manualSubmitting = ref(false);

watch(manualModalOpen, (isOpen) => {
  if (isOpen) {
    manualFile.value = null;
    if (manualFileInputRef.value) manualFileInputRef.value.value = '';
    manualCustomerName.value = '';
    manualCustomerNote.value = '';
    manualPaperSize.value = 'a4';
    manualColorMode.value = 'color';
    manualCopies.value = '1';
    manualPageCount.value = '1';
    manualAutoApprove.value = canApprove.value;
    manualAutoPostFinance.value = false;
    manualFinanceAccountId.value = accounts.value[0]?.id ?? '';
  }
});

const manualCopiesInt = computed(() =>
  Math.min(99, Math.max(1, Number.parseInt(manualCopies.value || '1', 10) || 1)),
);
const manualPagesInt = computed(() =>
  Math.min(2000, Math.max(1, Number.parseInt(manualPageCount.value || '1', 10) || 1)),
);
const manualPreviewTotal = computed(() => {
  const rule = pricingMap.value.get(`${manualPaperSize.value}:${manualColorMode.value}`);
  const unitPrice = BigInt(rule?.price_per_page ?? '1500');
  return unitPrice * BigInt(manualCopiesInt.value) * BigInt(manualPagesInt.value);
});

function handleManualFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const picked = input.files?.[0] ?? null;
  if (!picked) return;
  const lower = picked.name.toLowerCase();
  if (
    lower.endsWith('.html') ||
    lower.endsWith('.htm') ||
    lower.endsWith('.xhtml') ||
    lower.endsWith('.svg') ||
    picked.type === 'text/html' ||
    picked.type === 'image/svg+xml'
  ) {
    setBanner('error', 'Format HTML/SVG diblokir demi keamanan. Gunakan PDF, gambar (PNG/JPG/WEBP), teks, atau dokumen Office.');
    input.value = '';
    manualFile.value = null;
    return;
  }
  if (picked.size > 26_214_400) {
    setBanner('error', 'Ukuran file maksimal 25 MB.');
    input.value = '';
    manualFile.value = null;
    return;
  }
  manualFile.value = picked;
}

async function handleManualSubmit() {
  if (!manualFile.value) {
    setBanner('error', 'Pilih file PDF atau gambar terlebih dahulu.');
    return;
  }
  manualSubmitting.value = true;
  try {
    const file = manualFile.value;
    const contentType = file.type || 'application/octet-stream';
    const objectKey = await uploadFileViaPresign('print-jobs', file);
    const res = await erpApi.printer.createManualJob({
      file_name: file.name,
      file_mime: contentType,
      file_size_bytes: file.size,
      file_object_key: objectKey,
      detected_page_count: manualPagesInt.value,
      customer_name: manualCustomerName.value.trim() || null,
      customer_note: manualCustomerNote.value.trim() || null,
      paper_size: manualPaperSize.value,
      color_mode: manualColorMode.value,
      copies: manualCopiesInt.value,
      auto_approve: manualAutoApprove.value,
      auto_post_finance:
        manualAutoApprove.value &&
        manualAutoPostFinance.value &&
        Boolean(manualFinanceAccountId.value),
      finance_account_id:
        manualAutoApprove.value && manualAutoPostFinance.value
          ? manualFinanceAccountId.value || null
          : null,
      source: 'manual_web',
    });
    manualModalOpen.value = false;
    setBanner(
      'success',
      `Job ${res.job.job_code} dibuat (${getStatusMeta(res.job.status).label}).`,
    );
    invalidatePrinter();
    selectedJobId.value = res.job.id;
  } catch (err) {
    setBanner('error', err instanceof Error ? err.message : 'Gagal membuat print job manual.');
  } finally {
    manualSubmitting.value = false;
  }
}

// Register bridge device state & mutation
const regDeviceName = ref('HP Smart Tank 583 Kasir');
const regHost = ref('');
const regMdnsHost = ref('HP48EA6283D5C2.local');

watch(deviceModalOpen, (isOpen) => {
  if (isOpen) {
    regDeviceName.value = 'HP Smart Tank 583 Kasir';
    regHost.value = '';
    regMdnsHost.value = 'HP48EA6283D5C2.local';
  }
});

const registerDeviceMut = useMutation({
  mutationFn: () =>
    erpApi.printer.registerDevice({
      device_name: regDeviceName.value.trim(),
      host: regHost.value.trim() || null,
      mdns_host: regMdnsHost.value.trim() || null,
      model: 'HP Smart Tank 580-590 series',
    }),
  onSuccess: (res) => {
    deviceModalOpen.value = false;
    tokenCopied.value = false;
    revealedToken.value = { deviceName: res.device.device_name, token: res.agent_token };
    invalidatePrinter();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal mendaftarkan perangkat.');
  },
});

// Edit bridge device state & mutation
const editDeviceName = ref('');
const editHost = ref('');
const editMdnsHost = ref('');
const editModel = ref('HP Smart Tank 580-590 series');
const editDryRunMode = ref(false);
const editIsActive = ref(true);

const wifiSelectedSsid = ref('');
const wifiManualMode = ref(false);
const wifiManualSsid = ref('');
const wifiSecurityMode = ref<WifiSecurityMode>('wpa2');
const wifiPassword = ref('');
const wifiShowPassword = ref(false);
const wifiPrinterPin = ref('');
const wifiShowPinField = ref(false);
const wifiFormError = ref<string | null>(null);

watch(editingDeviceId, (id) => {
  const dev = id ? (devices.value.find((d) => d.id === id) ?? null) : null;
  if (!dev) return;
  editDeviceName.value = dev.device_name;
  editHost.value = dev.host ?? '';
  editMdnsHost.value = dev.mdns_host ?? '';
  editModel.value = dev.model || 'HP Smart Tank 580-590 series';
  editDryRunMode.value = Boolean(dev.dry_run_mode);
  editIsActive.value = Boolean(dev.is_active);

  const conn = extractPrinterConnectivity(dev.capabilities ?? null);
  const firstSupported = conn.wifiNetworks.find((n) => n.bandSupported) ?? null;
  wifiSelectedSsid.value = firstSupported?.ssid ?? conn.wifiSsid ?? '';
  wifiManualMode.value = conn.wifiNetworks.length === 0;
  wifiManualSsid.value = conn.wifiSsid ?? '';
  wifiSecurityMode.value =
    firstSupported?.security === 'open'
      ? 'open'
      : firstSupported?.security === 'wpa'
        ? 'wpa'
        : 'wpa2';
  wifiPassword.value = '';
  wifiShowPassword.value = false;
  wifiPrinterPin.value = '';
  wifiShowPinField.value = false;
  wifiFormError.value = null;
});

watch(
  () => editingConnectivity.value.wifiNetworks,
  (networks) => {
    if (!editingDeviceId.value || networks.length === 0) return;
    if (!wifiSelectedSsid.value) {
      const firstSupported = networks.find((n) => n.bandSupported) ?? null;
      if (firstSupported) {
        wifiSelectedSsid.value = firstSupported.ssid;
        wifiManualMode.value = false;
        wifiSecurityMode.value =
          firstSupported.security === 'open'
            ? 'open'
            : firstSupported.security === 'wpa'
              ? 'wpa'
              : 'wpa2';
      }
    }
  },
);

watch(
  [editingDeviceId, () => editingDevice.value?.pending_command ?? null],
  ([id, pending], _prev, onCleanup) => {
    if (!id || (pending !== 'scan_wifi' && pending !== 'configure_wifi')) return;
    const timer = setInterval(() => {
      void devicesQuery.refetch();
    }, 3000);
    onCleanup(() => {
      clearInterval(timer);
    });
  },
  { flush: 'post' },
);

const editDeviceMut = useMutation({
  mutationFn: () => {
    const dev = editingDevice.value;
    if (!dev) throw new Error('Perangkat bridge tidak ditemukan.');
    return erpApi.printer.updateDevice(dev.id, {
      device_name: editDeviceName.value.trim(),
      host: editHost.value.trim() || null,
      mdns_host: editMdnsHost.value.trim() || null,
      model: editModel.value.trim() || 'HP Smart Tank 580-590 series',
      dry_run_mode: editDryRunMode.value,
      is_active: editIsActive.value,
    });
  },
  onSuccess: (res) => {
    editingDeviceId.value = null;
    setBanner('success', `Pengaturan perangkat "${res.device.device_name}" diperbarui.`);
    invalidatePrinter();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal memperbarui perangkat.');
  },
});

const wifiActionMut = useMutation({
  mutationFn: (payload: {
    action: 'scan_wifi' | 'configure_wifi';
    ssid?: string;
    password?: string | null;
    security_mode?: WifiSecurityMode;
    printer_pin?: string | null;
  }) => {
    const dev = editingDevice.value;
    if (!dev) throw new Error('Perangkat bridge tidak ditemukan.');
    return erpApi.printer.wifiAction(dev.id, payload);
  },
  onSuccess: (_res, variables) => {
    wifiFormError.value = null;
    if (variables.action === 'configure_wifi') {
      wifiPassword.value = '';
      wifiPrinterPin.value = '';
      setBanner(
        'success',
        `Perintah hubungkan Wi-Fi "${variables.ssid || ''}" dikirim ke bridge.`,
      );
    } else {
      setBanner('success', 'Memindai jaringan Wi-Fi melalui bridge...');
    }
    invalidatePrinter();
    void devicesQuery.refetch();
  },
  onError: (err) => {
    const msg = err instanceof Error ? err.message : 'Gagal mengirim perintah Wi-Fi ke bridge.';
    wifiFormError.value = msg;
    setBanner('error', msg);
  },
});

function selectScannedWifiNetwork(ssid: string, security: string) {
  wifiManualMode.value = false;
  wifiSelectedSsid.value = ssid;
  wifiSecurityMode.value = security === 'open' ? 'open' : security === 'wpa' ? 'wpa' : 'wpa2';
  wifiFormError.value = null;
}

function handleWifiConfigureSubmit() {
  const dev = editingDevice.value;
  if (!dev) return;
  const targetSsid = (wifiManualMode.value ? wifiManualSsid.value : wifiSelectedSsid.value).trim();
  const pw = wifiSecurityMode.value === 'open' ? '' : wifiPassword.value;
  const validationErr = validateWifiProvisionInput({
    ssid: targetSsid,
    password: pw,
    securityMode: wifiSecurityMode.value,
    printerPin: wifiShowPinField.value ? wifiPrinterPin.value : '',
  });
  if (validationErr) {
    wifiFormError.value = validationErr;
    return;
  }
  wifiFormError.value = null;
  wifiActionMut.mutate({
    action: 'configure_wifi',
    ssid: targetSsid,
    password: pw ? pw : null,
    security_mode: wifiSecurityMode.value,
    printer_pin: wifiShowPinField.value && wifiPrinterPin.value.trim() ? wifiPrinterPin.value.trim() : null,
  });
}

// WhatsApp control panel state & mutation
const waPhoneInput = ref('');
const waCodeCopied = ref(false);

watch(waDeviceId, () => {
  waPhoneInput.value = '';
  waCodeCopied.value = false;
});

async function copyWaLinkCode(code: string) {
  try {
    await navigator.clipboard.writeText(code);
    waCodeCopied.value = true;
    if (waCodeTimer) clearTimeout(waCodeTimer);
    waCodeTimer = setTimeout(() => {
      waCodeCopied.value = false;
    }, 2000);
  } catch {
    setBanner('error', 'Gagal menyalin kode pairing ke clipboard.');
  }
}

const waActionMut = useMutation({
  mutationFn: (payload: {
    action: 'connect_qr' | 'reset_qr' | 'pair_link_code' | 'logout_wa';
    phone?: string | null;
  }) => {
    const dev = waDevice.value;
    if (!dev) throw new Error('Perangkat bridge tidak ditemukan.');
    return erpApi.printer.whatsappAction(dev.id, payload);
  },
  onSuccess: (res) => {
    setBanner(
      'success',
      `Perintah "${res.queued_command}" dikirim ke bridge. Tunggu beberapa detik.`,
    );
    invalidatePrinter();
    void devicesQuery.refetch();
  },
  onError: (err) => {
    setBanner('error', err instanceof Error ? err.message : 'Gagal mengirim perintah WhatsApp.');
  },
});

onUnmounted(() => {
  if (linkCodeTimer) clearTimeout(linkCodeTimer);
  if (waCodeTimer) clearTimeout(waCodeTimer);
});
</script>

<template>
  <ErrorState
    v-if="!canView"
    message="Akun Anda belum memiliki izin printer:view untuk membuka Smart Printer."
  />

  <ModulePageSkeleton
    v-else-if="jobsQuery.isLoading.value && !jobsQuery.data.value"
    variant="printer"
    label="Memuat Smart Printer Command Center..."
  />

  <ErrorState
    v-else-if="jobsQuery.isError.value"
    :message="
      jobsQuery.error.value instanceof Error
        ? jobsQuery.error.value.message
        : 'Gagal memuat antrean Smart Printer.'
    "
    @retry="void jobsQuery.refetch()"
  />

  <div v-else class="min-w-0 space-y-6">
    <!-- Header & Device Status Strip -->
    <div class="flex flex-wrap items-start justify-between gap-4">
      <div class="min-w-0 space-y-1">
        <h2 class="font-display text-lg font-bold text-text-primary">Smart Printer Otomatis</h2>
        <p class="text-xs text-text-secondary">
          Antrean cetak WhatsApp &amp; manual untuk HP Smart Tank 583 dengan persetujuan operator
          dan pencatatan kas otomatis.
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[40px]"
          @click="manualModalOpen = true"
        >
          <Upload class="h-4 w-4" aria-hidden="true" />
          <span>Upload &amp; Cetak Manual</span>
        </button>
        <button
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-[40px]"
          @click="invalidatePrinter"
        >
          <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
          <span>Segarkan</span>
        </button>
      </div>
    </div>

    <!-- Live Printer + OpenWA Status Card -->
    <section class="rounded-xl border border-border bg-surface p-4">
      <div
        v-if="primaryDevice"
        class="flex flex-col gap-4 xl:flex-row xl:items-start xl:justify-between"
      >
        <div class="flex min-w-0 flex-wrap items-center gap-3">
          <div
            class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg border border-border bg-surface-subtle text-text-primary"
          >
            <Printer class="h-5 w-5" aria-hidden="true" />
          </div>
          <div class="min-w-0 space-y-0.5">
            <div class="flex flex-wrap items-center gap-2">
              <span class="font-display text-sm font-bold text-text-primary">
                {{ primaryDevice.device_name }}
              </span>
              <StatusBadge
                :tone="getDeviceHealthMeta(primaryDevice).tone"
                :label="getDeviceHealthMeta(primaryDevice).label"
              />
              <StatusBadge
                :tone="
                  primaryDevice.openwa_status === 'connected'
                    ? 'success'
                    : primaryDevice.openwa_status === 'qr_required'
                      ? 'warning'
                      : 'neutral'
                "
                :label="
                  primaryDevice.openwa_status === 'connected'
                    ? 'OpenWA Terhubung'
                    : primaryDevice.openwa_status === 'qr_required'
                      ? 'OpenWA Perlu Scan QR'
                      : 'OpenWA Terputus'
                "
              />
              <StatusBadge
                v-if="primaryDevice.dry_run_mode"
                tone="info"
                label="Mode Uji (Dry-Run)"
              />
              <button
                v-if="canPairWhatsapp"
                type="button"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1 rounded-md border border-border-strong bg-canvas px-2.5 text-[11px] font-semibold text-text-primary hover:border-accent sm:min-h-[28px]"
                @click="waDeviceId = primaryDevice.id"
              >
                <MessageSquare class="h-3 w-3 text-accent" aria-hidden="true" />
                <span>
                  {{
                    primaryDevice.openwa_status === 'connected'
                      ? 'Kelola WhatsApp'
                      : 'Sambungkan WhatsApp'
                  }}
                </span>
              </button>
            </div>
            <p class="text-xs text-text-secondary">
              {{ primaryDevice.model }} | IP:
              <span class="font-mono">{{ primaryDevice.host || 'Auto-discovery' }}</span> | mDNS:
              <span class="font-mono">{{ primaryDevice.mdns_host || '-' }}</span> | Heartbeat:
              {{
                primaryDevice.last_heartbeat_at
                  ? formatDateTimeId(primaryDevice.last_heartbeat_at)
                  : 'Belum pernah'
              }}
            </p>
            <p
              v-if="formatPrinterReasons(primaryDevice.printer_state_reasons)"
              class="text-xs font-semibold text-[#B45309] dark:text-[#FCD34D]"
            >
              Peringatan Printer: {{ formatPrinterReasons(primaryDevice.printer_state_reasons) }}
            </p>
          </div>
        </div>

        <div
          v-if="primaryInkItems.length > 0"
          class="w-full space-y-1.5 xl:w-[440px] xl:shrink-0"
        >
          <div class="grid grid-cols-2 gap-2 sm:grid-cols-4">
            <div
              v-for="meta in primaryInkItems"
              :key="meta.displayName + meta.titleText"
              :title="meta.titleText"
              class="min-w-0 rounded-lg border border-border bg-canvas px-2.5 py-2"
            >
              <div class="flex items-center justify-between gap-1.5 text-[11px] font-semibold">
                <span class="truncate text-text-primary">{{ meta.displayName }}</span>
                <span class="shrink-0 font-mono" :class="meta.statusClass">
                  {{ meta.statusLabel }}
                </span>
              </div>
              <div class="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle">
                <div
                  class="h-full rounded-full transition-all"
                  :class="meta.barClass"
                  :style="{
                    width: `${meta.barWidthPct}%`,
                    ...(meta.barClass ? {} : { backgroundColor: meta.fallbackColor }),
                  }"
                />
              </div>
            </div>
          </div>
          <p v-if="isTankPrinterModel(primaryDevice.model)" class="text-[11px] text-text-secondary">
            Sensor seri Smart Tank hanya membaca status Normal/Rendah. Cek volume fisik di jendela tangki depan printer.
          </p>
        </div>
        <p v-else class="text-xs text-text-secondary">
          Level tinta CMYK akan tampil setelah bridge mengirim heartbeat.
        </p>
      </div>

      <div v-else class="flex flex-wrap items-center justify-between gap-3">
        <div class="space-y-0.5">
          <p class="text-sm font-semibold text-text-primary">
            Belum Ada Perangkat Bridge Terdaftar
          </p>
          <p class="text-xs text-text-secondary">
            Daftarkan laptop/PC toko yang terhubung Wi-Fi HP Smart Tank 583 untuk mendapatkan Agent
            Token.
          </p>
        </div>
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[40px]"
          @click="
            tab = 'devices';
            deviceModalOpen = true;
          "
        >
          <Plus class="h-4 w-4" aria-hidden="true" />
          <span>Daftar Perangkat Bridge</span>
        </button>
      </div>

      <!-- Web-only OpenWA Pairing QR Panel -->
      <div
        v-if="canPairWhatsapp && pairingDevice"
        class="mt-4 border-t border-border pt-4"
      >
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="flex items-center gap-2">
            <QrCode class="h-4 w-4 text-accent" aria-hidden="true" />
            <p class="text-xs font-semibold text-text-primary">
              Tautkan WhatsApp Bridge ({{ pairingDevice.device_name }})
            </p>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-canvas px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[34px]"
              @click="void devicesQuery.refetch()"
            >
              <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Muat Ulang</span>
            </button>
            <button
              type="button"
              class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-canvas px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[34px]"
              @click="qrPanelExpanded = !qrPanelExpanded"
            >
              {{ qrPanelExpanded ? 'Sembunyikan QR' : 'Tampilkan QR WhatsApp' }}
            </button>
          </div>
        </div>

        <div v-if="qrPanelExpanded" class="mt-3 rounded-lg border border-border bg-canvas p-4">
          <div
            v-if="pairingDevice.openwa_qr_code"
            class="flex flex-col items-start gap-5 sm:flex-row sm:items-center"
          >
            <QrCodeCanvas
              :value="pairingDevice.openwa_qr_code"
              :size="220"
              :label="`QR Code WhatsApp untuk ${pairingDevice.device_name}`"
            />
            <div class="space-y-2 text-xs text-text-secondary">
              <p class="font-semibold text-text-primary">
                Pindai QR ini langsung dari WhatsApp di ponsel toko
              </p>
              <ol class="list-decimal space-y-1 pl-4">
                <li>Buka WhatsApp di HP toko, lalu pilih menu Perangkat Tertaut.</li>
                <li>Ketuk Tautkan Perangkat dan arahkan kamera ke QR Code di samping.</li>
                <li>
                  QR diperbarui otomatis tiap 3 detik dan panel ini tertutup otomatis setelah status
                  OpenWA Terhubung.
                </li>
              </ol>
              <p
                v-if="pairingDevice.openwa_qr_updated_at"
                class="text-[11px] text-text-secondary"
              >
                Diperbarui: {{ formatDateTimeId(pairingDevice.openwa_qr_updated_at) }}
              </p>
            </div>
          </div>

          <div
            v-else-if="pairingDevice.openwa_link_code"
            class="space-y-2.5 text-xs text-text-secondary"
          >
            <p class="font-semibold text-text-primary">
              Kode Pairing 8 Digit (Tautkan dengan Nomor Telepon)
            </p>
            <div class="flex flex-wrap items-center gap-3">
              <span
                class="rounded-lg border border-border bg-surface px-4 py-2 font-mono text-2xl font-bold tracking-widest text-text-primary"
              >
                {{ pairingDevice.openwa_link_code }}
              </span>
              <button
                type="button"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[38px]"
                @click="void copyLinkCode(pairingDevice.openwa_link_code ?? '')"
              >
                <Check v-if="linkCodeCopied" class="h-4 w-4" aria-hidden="true" />
                <Copy v-else class="h-4 w-4" aria-hidden="true" />
                <span>{{ linkCodeCopied ? 'Tersalin' : 'Salin Kode' }}</span>
              </button>
            </div>
            <p>
              Buka WhatsApp di HP toko, pilih Perangkat Tertaut -&gt; Tautkan dengan nomor telepon,
              lalu masukkan 8 digit kode di atas.
            </p>
          </div>

          <p v-else class="text-xs text-text-secondary">
            Menunggu QR Code terbaru dari print-bridge lokal...
          </p>
        </div>
      </div>
    </section>

    <!-- KPI Strip -->
    <div class="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <div class="rounded-xl border border-border bg-surface p-4">
        <p class="text-xs font-medium text-text-secondary">Menunggu Approval</p>
        <p class="mt-1 font-display text-2xl font-bold tabular-nums text-text-primary">
          {{ summary.pending_approval }}
        </p>
      </div>
      <div class="rounded-xl border border-border bg-surface p-4">
        <p class="text-xs font-medium text-text-secondary">Antre / Sedang Cetak</p>
        <p class="mt-1 font-display text-2xl font-bold tabular-nums text-text-primary">
          {{ summary.queued + summary.printing }}
        </p>
        <p
          v-if="summary.failed > 0"
          class="mt-1 text-[11px] font-semibold text-[#991B1B] dark:text-[#FCA5A5]"
        >
          {{ summary.failed }} job gagal (cek Detail)
        </p>
      </div>
      <div class="rounded-xl border border-border bg-surface p-4">
        <p class="text-xs font-medium text-text-secondary">Selesai Hari Ini</p>
        <p class="mt-1 font-display text-2xl font-bold tabular-nums text-text-primary">
          {{ summary.printed_today }}
        </p>
      </div>
      <div class="rounded-xl border border-border bg-surface p-4">
        <p class="text-xs font-medium text-text-secondary">Pendapatan Hari Ini</p>
        <p class="mt-1 font-mono text-xl font-bold tabular-nums text-text-primary">
          {{ formatRupiah(summary.revenue_today) }}
        </p>
      </div>
    </div>

    <div
      v-if="bannerNotice"
      role="status"
      :class="[
        'flex items-center justify-between gap-3 rounded-lg border px-4 py-3 text-xs font-medium',
        bannerNotice.kind === 'success'
          ? 'border-[#86EFAC] bg-[#F0FDF4] text-[#166534] dark:border-[#166534] dark:bg-[#052E16] dark:text-[#86EFAC]'
          : 'border-[#FCA5A5] bg-danger-soft text-[#991B1B] dark:border-[#991B1B] dark:text-[#FCA5A5]',
      ]"
    >
      <span>{{ bannerNotice.text }}</span>
      <button
        type="button"
        class="min-h-[32px] shrink-0 cursor-pointer px-1 font-semibold underline"
        @click="bannerNotice = null"
      >
        Tutup
      </button>
    </div>

    <!-- Tabs -->
    <div class="flex flex-wrap gap-2 border-b border-border pb-3" role="tablist">
      <button
        v-for="item in tabs"
        :key="item.id"
        type="button"
        role="tab"
        :aria-selected="tab === item.id"
        :class="[
          'min-h-[44px] cursor-pointer rounded-md border px-3.5 text-xs font-semibold transition-colors sm:min-h-[40px]',
          tab === item.id
            ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
            : 'border-border bg-surface text-text-secondary hover:bg-surface-subtle hover:text-text-primary',
        ]"
        @click="tab = item.id"
      >
        {{ item.label }}
      </button>
    </div>

    <!-- Queue Tab -->
    <div v-if="tab === 'queue'" class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap gap-1.5">
          <button
            v-for="f in STATUS_FILTERS"
            :key="f.id"
            type="button"
            :class="[
              'min-h-[44px] cursor-pointer rounded-full border px-3 text-xs font-semibold sm:min-h-[36px]',
              statusFilter === f.id
                ? 'border-accent bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                : 'border-border bg-surface text-text-secondary hover:text-text-primary',
            ]"
            @click="statusFilter = f.id"
          >
            {{ f.label }}
          </button>
        </div>

        <div class="relative w-full sm:w-64">
          <Search
            class="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-text-secondary"
            aria-hidden="true"
          />
          <input
            v-model="searchQuery"
            type="search"
            placeholder="Cari kode, nama file, pelanggan..."
            aria-label="Cari pekerjaan cetak"
            class="h-11 w-full rounded-md border border-border bg-surface pr-3 pl-9 text-xs text-text-primary placeholder:text-text-secondary focus:border-accent focus:outline-none sm:h-10"
          />
        </div>
      </div>

      <EmptyState
        v-if="jobs.length === 0"
        title="Belum ada pekerjaan cetak"
        description="Dokumen dari WhatsApp pribadi atau upload manual akan muncul di sini untuk disetujui."
      />

      <div v-else class="overflow-x-auto rounded-xl border border-border bg-surface">
        <table class="w-full min-w-[780px] text-left text-xs">
          <thead
            class="border-b border-border bg-surface-subtle text-[11px] font-semibold uppercase tracking-wide text-text-secondary"
          >
            <tr>
              <th class="px-4 py-3">Kode / Sumber</th>
              <th class="px-4 py-3">Pelanggan</th>
              <th class="px-4 py-3">Dokumen &amp; Opsi</th>
              <th class="px-4 py-3 text-right">Biaya</th>
              <th class="px-4 py-3">Status</th>
              <th class="px-4 py-3 text-right">Aksi</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-border">
            <tr v-for="job in jobs" :key="job.id" class="hover:bg-surface-subtle/60">
              <td class="px-4 py-3 align-top">
                <p class="font-mono font-semibold text-text-primary">{{ job.job_code }}</p>
                <p class="mt-0.5 text-[11px] text-text-secondary">
                  {{ SOURCE_LABELS[job.source] }} | {{ formatDateTimeId(job.created_at) }}
                </p>
              </td>
              <td class="px-4 py-3 align-top">
                <p class="font-semibold text-text-primary">
                  {{ job.customer_name || 'Tanpa Nama' }}
                </p>
                <p class="font-mono text-[11px] text-text-secondary">
                  {{ job.customer_phone || '-' }}
                </p>
              </td>
              <td class="px-4 py-3 align-top">
                <p class="max-w-[260px] truncate font-medium text-text-primary">
                  {{ job.file_name }}
                </p>
                <p class="mt-0.5 text-[11px] text-text-secondary">
                  {{ job.pages_to_print }} hal x {{ job.copies }} |
                  {{ job.paper_size.toUpperCase() }} |
                  {{ job.color_mode === 'mono' ? 'Mono' : 'Warna' }} |
                  {{ formatBytes(job.file_size_bytes) }}
                </p>
              </td>
              <td class="px-4 py-3 text-right align-top">
                <p class="font-mono font-semibold tabular-nums text-text-primary">
                  {{ formatRupiah(job.total_price) }}
                </p>
                <span
                  v-if="job.finance_transaction_id"
                  class="mt-1 inline-flex items-center gap-1 rounded bg-success-soft px-1.5 py-0.5 text-[10px] font-semibold text-[#14532D] dark:text-[#86EFAC]"
                >
                  <Wallet class="h-3 w-3" aria-hidden="true" />
                  Masuk Kas
                </span>
              </td>
              <td class="px-4 py-3 align-top">
                <StatusBadge
                  :tone="getStatusMeta(job.status).tone"
                  :label="getStatusMeta(job.status).label"
                />
                <p
                  v-if="job.status === 'failed' && job.error_message"
                  :title="job.error_message"
                  class="mt-1 max-w-[220px] truncate text-[11px] font-medium text-[#991B1B] dark:text-[#FCA5A5]"
                >
                  {{ job.error_message }}
                </p>
              </td>
              <td class="px-4 py-3 text-right align-top">
                <button
                  type="button"
                  class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[34px]"
                  @click="selectedJobId = job.id"
                >
                  {{ job.status === 'pending_approval' ? 'Review & Cetak' : 'Detail' }}
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- Pricing Matrix Tab -->
    <div
      v-else-if="tab === 'pricing'"
      class="overflow-x-auto rounded-xl border border-border bg-surface"
    >
      <table class="w-full min-w-[660px] text-left text-xs">
        <thead
          class="border-b border-border bg-surface-subtle text-[11px] font-semibold uppercase tracking-wide text-text-secondary"
        >
          <tr>
            <th class="px-4 py-3">Kertas</th>
            <th class="px-4 py-3">Mode Warna</th>
            <th class="px-4 py-3">Harga / Halaman (Rp)</th>
            <th class="px-4 py-3">Diskon Bolak-Balik / Hal</th>
            <th class="px-4 py-3">Aktif</th>
            <th class="px-4 py-3 text-right">Simpan</th>
          </tr>
        </thead>
        <tbody class="divide-y divide-border">
          <tr v-for="r in pricingRules" :key="r.id">
            <td class="px-4 py-2.5 font-mono font-semibold text-text-primary">
              {{ r.paper_size.toUpperCase() }}
            </td>
            <td class="px-4 py-2.5 text-text-primary">
              {{ r.color_mode === 'mono' ? 'Hitam Putih' : 'Warna' }}
            </td>
            <td class="px-4 py-2.5">
              <input
                type="text"
                inputmode="numeric"
                :disabled="!canUpdate"
                :value="getPricingDraft(r).price"
                aria-label="Harga per halaman"
                class="h-11 w-32 rounded-md border border-border bg-canvas px-2.5 font-mono text-xs tabular-nums text-text-primary sm:h-9"
                @input="updatePricingPrice(r, $event)"
              />
            </td>
            <td class="px-4 py-2.5">
              <input
                type="text"
                inputmode="numeric"
                :disabled="!canUpdate"
                :value="getPricingDraft(r).duplex"
                aria-label="Diskon bolak-balik per halaman"
                class="h-11 w-32 rounded-md border border-border bg-canvas px-2.5 font-mono text-xs tabular-nums text-text-primary sm:h-9"
                @input="updatePricingDuplex(r, $event)"
              />
            </td>
            <td class="px-4 py-2.5">
              <input
                type="checkbox"
                :disabled="!canUpdate"
                :checked="getPricingDraft(r).active"
                aria-label="Tarif aktif"
                class="h-4 w-4 accent-accent"
                @change="updatePricingActive(r, $event)"
              />
            </td>
            <td class="px-4 py-2.5 text-right">
              <button
                v-if="canUpdate"
                type="button"
                :disabled="savePricingMut.isPending.value"
                class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[34px]"
                @click="
                  savePricingMut.mutate({
                    paper_size: r.paper_size,
                    color_mode: r.color_mode,
                    price_per_page: getPricingDraft(r).price || '0',
                    duplex_discount_per_page: getPricingDraft(r).duplex || '0',
                    is_active: getPricingDraft(r).active,
                  })
                "
              >
                Simpan
              </button>
              <span v-else>-</span>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- Maintenance Tab -->
    <PrinterMaintenancePanel
      v-else-if="tab === 'maintenance'"
      :devices="devices"
      :can-maintain="canMaintain"
      @notice="setBanner"
    />

    <!-- Devices Tab -->
    <div v-else class="space-y-4">
      <div class="flex justify-end">
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex min-h-[44px] cursor-pointer items-center gap-2 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[40px]"
          @click="deviceModalOpen = true"
        >
          <Plus class="h-4 w-4" aria-hidden="true" />
          <span>Tambah Perangkat Bridge</span>
        </button>
      </div>

      <EmptyState
        v-if="devices.length === 0"
        title="Belum ada perangkat bridge"
        description="Tambahkan perangkat untuk menghubungkan HP Smart Tank 583 dan OpenWA."
      />

      <div v-else class="grid grid-cols-1 gap-4 md:grid-cols-2">
        <div
          v-for="dev in devices"
          :key="dev.id"
          class="space-y-3 rounded-xl border border-border bg-surface p-4"
        >
          <div class="flex items-start justify-between gap-2">
            <div class="min-w-0">
              <p class="font-display text-sm font-bold text-text-primary">{{ dev.device_name }}</p>
              <p class="text-xs text-text-secondary">{{ dev.model }}</p>
            </div>
            <div class="flex flex-wrap items-center gap-1.5">
              <StatusBadge
                :tone="getTransportBadgeMeta(extractPrinterConnectivity(dev.capabilities)).tone"
                :label="getTransportBadgeMeta(extractPrinterConnectivity(dev.capabilities)).label"
              />
              <StatusBadge v-if="dev.dry_run_mode" tone="info" label="Dry-Run" />
              <StatusBadge v-if="!dev.is_active" tone="neutral" label="Nonaktif" />
              <StatusBadge
                :tone="getDeviceHealthMeta(dev).tone"
                :label="getDeviceHealthMeta(dev).label"
              />
            </div>
          </div>
          <div class="space-y-1 text-xs text-text-secondary">
            <p>
              IP: <span class="font-mono text-text-primary">{{ dev.host || 'Auto-discovery' }}</span> |
              mDNS:
              <span class="font-mono text-text-primary">{{ dev.mdns_host || '-' }}</span>
            </p>
            <p>
              Status Printer:
              <span class="font-mono text-text-primary">{{ dev.printer_state }}</span> | Mode:
              <span class="font-semibold text-text-primary">
                {{ dev.dry_run_mode ? 'Uji Tanpa Kertas' : 'Cetak Fisik' }}
              </span>
            </p>
            <p
              v-if="formatPrinterReasons(dev.printer_state_reasons)"
              class="font-semibold text-[#B45309] dark:text-[#FCD34D]"
            >
              Alert: {{ formatPrinterReasons(dev.printer_state_reasons) }}
            </p>
            <p>
              OpenWA:
              <span class="font-mono text-text-primary">{{ dev.openwa_status }}</span>
              <span v-if="dev.pending_command" class="ml-2 text-accent">
                (Perintah aktif: {{ dev.pending_command }})
              </span>
            </p>
            <p>
              Heartbeat Terakhir:
              {{ dev.last_heartbeat_at ? formatDateTimeId(dev.last_heartbeat_at) : 'Belum ada' }}
            </p>
            <p v-if="dev.last_command_result" class="text-[11px] text-text-primary">
              Info Bridge: {{ dev.last_command_result }}
            </p>
          </div>
          <div
            v-if="canPairWhatsapp || canUpdate || canDelete"
            class="flex flex-wrap items-center gap-2 pt-1"
          >
            <button
              v-if="canPairWhatsapp"
              type="button"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[36px]"
              @click="waDeviceId = dev.id"
            >
              <QrCode v-if="dev.openwa_status === 'qr_required'" class="h-3.5 w-3.5" aria-hidden="true" />
              <MessageSquare v-else class="h-3.5 w-3.5" aria-hidden="true" />
              <span>
                {{
                  dev.openwa_status === 'qr_required'
                    ? 'Scan QR WhatsApp'
                    : dev.openwa_status === 'connected'
                      ? 'Kelola WhatsApp'
                      : 'Sambungkan WhatsApp'
                }}
              </span>
            </button>
            <button
              v-if="canUpdate"
              type="button"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[36px]"
              @click="editingDeviceId = dev.id"
            >
              <Pencil class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Edit</span>
            </button>
            <button
              v-if="canUpdate"
              type="button"
              :disabled="rotateTokenMut.isPending.value"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[36px]"
              @click="rotateTokenMut.mutate(dev.id)"
            >
              <KeyRound class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Putar Token</span>
            </button>
            <button
              v-if="canDelete"
              type="button"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-[#991B1B]/30 bg-surface px-3 text-xs font-semibold text-[#991B1B] hover:border-[#991B1B] dark:text-[#FCA5A5] sm:min-h-[36px]"
              @click="deletingDevice = dev"
            >
              <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Hapus</span>
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- Detail & Approval SlideOver -->
    <SlideOver
      :open="Boolean(selectedJobId)"
      :title="
        activeJob?.job_code ? `Detail Cetak ${activeJob.job_code}` : 'Detail Pekerjaan Cetak'
      "
      :subtitle="activeJob?.file_name"
      @close="selectedJobId = null"
    >
      <ModulePageSkeleton
        v-if="jobDetailQuery.isLoading.value"
        variant="printer"
        label="Memuat detail dokumen..."
      />
      <ErrorState
        v-else-if="jobDetailQuery.isError.value || !activeJob"
        message="Gagal memuat detail print job."
        @retry="void jobDetailQuery.refetch()"
      />
      <div v-else class="space-y-5 text-xs">
        <div
          class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-canvas p-3"
        >
          <div>
            <p class="font-semibold text-text-primary">
              {{ activeJob.customer_name || 'Pelanggan' }} ({{ activeJob.customer_phone || '-' }})
            </p>
            <p class="text-[11px] text-text-secondary">
              {{ SOURCE_LABELS[activeJob.source] }} | {{ activeJob.detected_page_count }} halaman
              terdeteksi | {{ formatBytes(activeJob.file_size_bytes) }}
            </p>
          </div>
          <StatusBadge
            :tone="getStatusMeta(activeJob.status).tone"
            :label="getStatusMeta(activeJob.status).label"
          />
        </div>

        <div v-if="activeJob.customer_note" class="rounded-lg border border-border bg-surface-subtle p-3">
          <p class="font-semibold text-text-primary">Catatan Pengirim:</p>
          <p class="mt-0.5 text-text-secondary">{{ activeJob.customer_note }}</p>
        </div>

        <div
          v-if="activeJob.error_message"
          class="rounded-lg border border-[#FCA5A5] bg-danger-soft p-3 text-[#991B1B] dark:text-[#FCA5A5]"
        >
          <p class="font-semibold">Error Printer:</p>
          <p class="mt-0.5">{{ activeJob.error_message }}</p>
        </div>

        <!-- File Preview -->
        <div class="space-y-2">
          <div class="flex items-center justify-between">
            <span class="font-semibold text-text-primary">Preview Dokumen</span>
            <a
              v-if="activeJobDownloadUrl"
              :href="activeJobDownloadUrl"
              target="_blank"
              rel="noreferrer"
              class="inline-flex min-h-[36px] items-center gap-1 font-semibold text-accent hover:underline"
            >
              <span>Buka di Tab Baru</span>
              <ExternalLink class="h-3.5 w-3.5" aria-hidden="true" />
            </a>
          </div>
          <div
            v-if="activeJob.file_deleted_at"
            class="rounded-lg border border-border bg-canvas p-4 text-center text-text-secondary"
          >
            File dokumen sudah dihapus permanen pada {{ formatDateTimeId(activeJob.file_deleted_at) }}.
          </div>
          <div
            v-else-if="!activeJobDownloadUrl"
            class="rounded-lg border border-border bg-canvas p-4 text-center text-text-secondary"
          >
            URL preview tidak tersedia.
          </div>
          <img
            v-else-if="jobIsImage"
            :src="activeJobDownloadUrl"
            :alt="activeJob.file_name"
            class="max-h-72 w-full rounded-lg border border-border bg-canvas object-contain"
          />
          <iframe
            v-else-if="jobIsPdf"
            sandbox="allow-same-origin"
            :title="`Preview ${activeJob.file_name}`"
            :src="activeJobDownloadUrl"
            class="h-72 w-full rounded-lg border border-border bg-white"
          />
          <div
            v-else
            class="flex items-center gap-3 rounded-lg border border-border bg-canvas p-3"
          >
            <FileText class="h-5 w-5 shrink-0 text-text-secondary" aria-hidden="true" />
            <div class="min-w-0 flex-1">
              <p class="truncate font-semibold text-text-primary">{{ activeJob.file_name }}</p>
              <p class="text-[11px] text-text-secondary">{{ activeJob.file_mime }}</p>
            </div>
          </div>
        </div>

        <!-- Print Options -->
        <div class="space-y-3 rounded-lg border border-border bg-canvas p-3.5">
          <p class="font-semibold text-text-primary">Opsi Cetak &amp; Kalkulasi Tarif</p>
          <div class="grid grid-cols-2 gap-3">
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Ukuran Kertas</span>
              <select
                v-model="jobPaperSize"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary disabled:opacity-60 sm:h-10"
              >
                <option v-for="s in PRINT_PAPER_SIZES" :key="s" :value="s">
                  {{ s.toUpperCase() }}
                </option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Warna</span>
              <select
                v-model="jobColorMode"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary disabled:opacity-60 sm:h-10"
              >
                <option v-for="m in PRINT_COLOR_MODES" :key="m" :value="m">
                  {{ m === 'mono' ? 'Hitam Putih' : 'Warna' }}
                </option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Kualitas</span>
              <select
                v-model="jobQuality"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary disabled:opacity-60 sm:h-10"
              >
                <option v-for="q in PRINT_QUALITIES" :key="q" :value="q">{{ q }}</option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Salinan (Copies)</span>
              <input
                v-model="jobCopies"
                type="number"
                min="1"
                max="99"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 font-mono tabular-nums text-text-primary disabled:opacity-60 sm:h-10"
              />
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Orientasi</span>
              <select
                v-model="jobOrientation"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary disabled:opacity-60 sm:h-10"
              >
                <option v-for="o in PRINT_ORIENTATIONS" :key="o" :value="o">{{ o }}</option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Skala (Fit)</span>
              <select
                v-model="jobFit"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary disabled:opacity-60 sm:h-10"
              >
                <option v-for="f in PRINT_FITS" :key="f" :value="f">{{ f }}</option>
              </select>
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Rentang Halaman</span>
              <input
                v-model="jobPageRange"
                type="text"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                :placeholder="`Semua (1-${activeJob.detected_page_count})`"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 font-mono text-text-primary disabled:opacity-60 sm:h-10"
              />
            </label>
            <label class="space-y-1">
              <span class="block font-medium text-text-secondary">Diskon Job (Rp)</span>
              <input
                type="text"
                inputmode="numeric"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                :value="jobDiscountDigits"
                class="h-11 w-full rounded-md border border-border bg-surface px-2.5 font-mono tabular-nums text-text-primary disabled:opacity-60 sm:h-10"
                @input="handleJobDiscountInput"
              />
            </label>
          </div>

          <div class="flex flex-wrap gap-4 pt-1">
            <label class="inline-flex min-h-[36px] items-center gap-2 text-text-primary">
              <input
                v-model="jobBorderless"
                type="checkbox"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-4 w-4 accent-accent"
              />
              <span>Borderless</span>
            </label>
            <label class="inline-flex min-h-[36px] items-center gap-2 text-text-primary">
              <input
                v-model="jobDuplex"
                type="checkbox"
                :disabled="!jobIsPending || (!canUpdate && !canApprove)"
                class="h-4 w-4 accent-accent"
              />
              <span>Bolak-Balik (Duplex)</span>
            </label>
          </div>

          <p
            v-if="jobPageRangeCalc.error"
            class="text-[11px] font-semibold text-[#991B1B] dark:text-[#FCA5A5]"
          >
            {{ jobPageRangeCalc.error }}
          </p>

          <div class="flex items-center justify-between border-t border-border pt-2.5">
            <span class="text-text-secondary">
              {{ jobPageRangeCalc.pages }} hal x {{ jobCopiesInt }} x
              {{ formatRupiah(jobCalc.unit.toString()) }}
              {{ jobDiscountBig > 0n ? ` - Diskon ${formatRupiah(jobDiscountBig.toString())}` : '' }}
            </span>
            <span class="font-mono text-base font-bold tabular-nums text-text-primary">
              {{
                formatRupiah(
                  (jobIsPending ? jobCalc.total : BigInt(activeJob.total_price)).toString(),
                )
              }}
            </span>
          </div>

          <button
            v-if="jobIsPending && canUpdate"
            type="button"
            :disabled="saveOptionsMut.isPending.value || Boolean(jobPageRangeCalc.error)"
            class="min-h-[44px] w-full cursor-pointer rounded-md border border-border-strong bg-surface px-3 font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[38px]"
            @click="saveOptionsMut.mutate()"
          >
            {{ saveOptionsMut.isPending.value ? 'Menyimpan...' : 'Simpan Opsi & Hitung Ulang' }}
          </button>
        </div>

        <!-- Finance & Approval Action Box -->
        <div
          v-if="jobIsPending && canApprove"
          class="space-y-3 rounded-lg border border-border bg-surface-subtle/60 p-3.5"
        >
          <label v-if="devices.length > 0" class="block space-y-1">
            <span class="block font-medium text-text-secondary">Target Print Bridge</span>
            <select
              v-model="jobDeviceId"
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="d in devices" :key="d.id" :value="d.id">
                {{ d.device_name }} ({{ d.is_online ? 'Online' : 'Offline' }})
              </option>
            </select>
          </label>

          <div v-if="accounts.length > 0" class="space-y-2">
            <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-2 font-medium text-text-primary">
              <input
                v-model="jobAutoPostFinance"
                type="checkbox"
                class="h-4 w-4 accent-accent"
              />
              <span>Catat otomatis ke Keuangan saat selesai cetak</span>
            </label>
            <select
              v-if="jobAutoPostFinance"
              v-model="jobFinanceAccountId"
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="acc in accounts" :key="acc.id" :value="acc.id">
                {{ acc.name }} ({{ acc.type }})
              </option>
            </select>
          </div>

          <button
            type="button"
            :disabled="approveJobMut.isPending.value || Boolean(jobPageRangeCalc.error)"
            class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-2 rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[42px]"
            @click="approveJobMut.mutate()"
          >
            <CheckCircle2 class="h-4 w-4" aria-hidden="true" />
            <span>
              {{ approveJobMut.isPending.value ? 'Memproses...' : 'Setujui & Masuk Antrean Cetak' }}
            </span>
          </button>

          <div class="space-y-2 border-t border-border pt-3">
            <input
              v-model="jobRejectReason"
              type="text"
              placeholder="Alasan penolakan (min 2 karakter)..."
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary placeholder:text-text-secondary sm:h-10"
            />
            <button
              type="button"
              :disabled="rejectJobMut.isPending.value || jobRejectReason.trim().length < 2"
              class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-1.5 rounded-md border border-[#FCA5A5] bg-danger-soft px-3 font-semibold text-[#991B1B] disabled:opacity-50 dark:text-[#FCA5A5] sm:min-h-[38px]"
              @click="rejectJobMut.mutate()"
            >
              <XCircle class="h-4 w-4" aria-hidden="true" />
              <span>{{ rejectJobMut.isPending.value ? 'Menolak...' : 'Tolak & Hapus File' }}</span>
            </button>
          </div>
        </div>

        <!-- Manual Finance Posting after Printed -->
        <div
          v-if="
            activeJob.status === 'printed' &&
            !activeJob.finance_transaction_id &&
            canFinancePost &&
            accounts.length > 0
          "
          class="space-y-2.5 rounded-lg border border-border bg-surface-subtle p-3.5"
        >
          <p class="font-semibold text-text-primary">Catat Pendapatan ke Kas</p>
          <div class="flex flex-wrap gap-2">
            <select
              v-model="jobFinanceAccountId"
              class="h-11 flex-1 rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="acc in accounts" :key="acc.id" :value="acc.id">
                {{ acc.name }} ({{ acc.type }})
              </option>
            </select>
            <button
              type="button"
              :disabled="postFinMut.isPending.value || !jobFinanceAccountId"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3.5 font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[40px]"
              @click="postFinMut.mutate()"
            >
              <Wallet class="h-4 w-4" aria-hidden="true" />
              <span>{{ postFinMut.isPending.value ? 'Mencatat...' : 'Posting Kas' }}</span>
            </button>
          </div>
        </div>

        <!-- Secondary Actions -->
        <div
          v-if="canApprove && !jobIsPending && (jobCanReprint || jobCanReject)"
          class="space-y-3 rounded-lg border border-border bg-canvas p-3.5"
        >
          <label v-if="jobCanReprint && devices.length > 0" class="block space-y-1">
            <span class="block font-medium text-text-secondary">Target Print Bridge Cetak Ulang</span>
            <select
              v-model="jobDeviceId"
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="d in devices" :key="d.id" :value="d.id">
                {{ d.device_name }} ({{ d.is_online ? 'Online' : 'Offline' }})
              </option>
            </select>
          </label>

          <div class="flex flex-wrap gap-2">
            <button
              v-if="jobCanReprint"
              type="button"
              :disabled="reprintJobMut.isPending.value"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[38px]"
              @click="reprintJobMut.mutate()"
            >
              <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
              <span>{{ activeJob.status === 'printing' ? 'Reset & Cetak Ulang' : 'Cetak Ulang' }}</span>
            </button>

            <button
              v-if="canDelete && !activeJob.file_deleted_at"
              type="button"
              :disabled="delFileMut.isPending.value"
              class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 font-semibold text-[#991B1B] hover:border-[#FCA5A5] disabled:opacity-50 dark:text-[#FCA5A5] sm:min-h-[38px]"
              @click="delFileMut.mutate()"
            >
              <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Hapus File Storage</span>
            </button>
          </div>

          <div v-if="jobCanReject" class="space-y-2 border-t border-border pt-3">
            <input
              v-model="jobRejectReason"
              type="text"
              placeholder="Alasan pembatalan antrean (min 2 karakter)..."
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary placeholder:text-text-secondary sm:h-10"
            />
            <button
              type="button"
              :disabled="rejectJobMut.isPending.value || jobRejectReason.trim().length < 2"
              class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-1.5 rounded-md border border-[#FCA5A5] bg-danger-soft px-3 font-semibold text-[#991B1B] disabled:opacity-50 dark:text-[#FCA5A5] sm:min-h-[38px]"
              @click="rejectJobMut.mutate()"
            >
              <XCircle class="h-4 w-4" aria-hidden="true" />
              <span>{{ rejectJobMut.isPending.value ? 'Membatalkan...' : 'Batalkan & Hapus File' }}</span>
            </button>
          </div>
        </div>

        <div v-else-if="canDelete && !activeJob.file_deleted_at" class="flex flex-wrap gap-2">
          <button
            type="button"
            :disabled="delFileMut.isPending.value"
            class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 font-semibold text-[#991B1B] hover:border-[#FCA5A5] disabled:opacity-50 dark:text-[#FCA5A5] sm:min-h-[38px]"
            @click="delFileMut.mutate()"
          >
            <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
            <span>Hapus File Storage</span>
          </button>
        </div>
      </div>
    </SlideOver>

    <!-- Manual Upload SlideOver -->
    <SlideOver
      :open="manualModalOpen"
      title="Upload & Cetak Manual"
      subtitle="Unggah PDF atau gambar (maksimal 25 MB) langsung dari browser."
      @close="manualModalOpen = false"
    >
      <form class="space-y-4 text-xs" @submit.prevent="void handleManualSubmit()">
        <div class="space-y-1.5">
          <label :for="`${baseId}-manual-file`" class="block font-semibold text-text-primary">
            Pilih File Dokumen / Gambar (Max 25 MB) *
          </label>
          <input
            :id="`${baseId}-manual-file`"
            ref="manualFileInputRef"
            type="file"
            required
            accept=".pdf,.png,.jpg,.jpeg,.webp,.txt,.md,.docx,.xlsx,.pptx"
            class="block w-full rounded-md border border-border bg-canvas p-2 text-text-primary"
            @change="handleManualFileChange"
          />
        </div>

        <div class="grid grid-cols-2 gap-3">
          <label class="space-y-1">
            <span class="block font-semibold text-text-primary">Nama Pelanggan</span>
            <input
              v-model="manualCustomerName"
              type="text"
              placeholder="Opsional (walk-in)"
              class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 text-text-primary sm:h-10"
            />
          </label>
          <label class="space-y-1">
            <span class="block font-semibold text-text-primary">Estimasi Halaman</span>
            <input
              v-model="manualPageCount"
              type="number"
              min="1"
              max="2000"
              class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 font-mono tabular-nums text-text-primary sm:h-10"
            />
          </label>
          <label class="space-y-1">
            <span class="block font-semibold text-text-primary">Ukuran Kertas</span>
            <select
              v-model="manualPaperSize"
              class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="s in PRINT_PAPER_SIZES" :key="s" :value="s">
                {{ s.toUpperCase() }}
              </option>
            </select>
          </label>
          <label class="space-y-1">
            <span class="block font-semibold text-text-primary">Mode Warna</span>
            <select
              v-model="manualColorMode"
              class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="m in PRINT_COLOR_MODES" :key="m" :value="m">
                {{ m === 'mono' ? 'Hitam Putih' : 'Warna' }}
              </option>
            </select>
          </label>
          <label class="space-y-1">
            <span class="block font-semibold text-text-primary">Jumlah Salinan</span>
            <input
              v-model="manualCopies"
              type="number"
              min="1"
              max="99"
              class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 font-mono tabular-nums text-text-primary sm:h-10"
            />
          </label>
        </div>

        <label class="block space-y-1">
          <span class="block font-semibold text-text-primary">Catatan</span>
          <input
            v-model="manualCustomerNote"
            type="text"
            placeholder="Contoh: Jilid spiral, cetak kertas foto"
            class="h-11 w-full rounded-md border border-border bg-canvas px-2.5 text-text-primary sm:h-10"
          />
        </label>

        <div
          v-if="canApprove"
          class="space-y-2 rounded-lg border border-border bg-surface-subtle/60 p-3"
        >
          <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-2 font-medium text-text-primary">
            <input v-model="manualAutoApprove" type="checkbox" class="h-4 w-4 accent-accent" />
            <span>Langsung setujui &amp; masukkan ke antrean printer</span>
          </label>
          <template v-if="manualAutoApprove && accounts.length > 0">
            <label class="inline-flex min-h-[36px] cursor-pointer items-center gap-2 font-medium text-text-primary">
              <input v-model="manualAutoPostFinance" type="checkbox" class="h-4 w-4 accent-accent" />
              <span>Catat otomatis ke Keuangan saat selesai cetak</span>
            </label>
            <select
              v-if="manualAutoPostFinance"
              v-model="manualFinanceAccountId"
              class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
            >
              <option v-for="acc in accounts" :key="acc.id" :value="acc.id">
                {{ acc.name }} ({{ acc.type }})
              </option>
            </select>
          </template>
        </div>

        <div
          class="flex items-center justify-between rounded-lg border border-border bg-canvas p-3"
        >
          <span class="text-text-secondary">Estimasi Total:</span>
          <span class="font-mono text-base font-bold tabular-nums text-text-primary">
            {{ formatRupiah(manualPreviewTotal.toString()) }}
          </span>
        </div>

        <button
          type="submit"
          :disabled="manualSubmitting || !manualFile"
          class="min-h-[44px] w-full cursor-pointer rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[42px]"
        >
          {{ manualSubmitting ? 'Mengunggah & Menyimpan...' : 'Kirim ke Antrean Cetak' }}
        </button>
      </form>
    </SlideOver>

    <!-- Register Bridge Device SlideOver -->
    <SlideOver
      :open="deviceModalOpen"
      title="Daftar Perangkat Bridge Baru"
      subtitle="Hubungkan laptop/PC yang terpasang HP Smart Tank 583."
      @close="deviceModalOpen = false"
    >
      <form class="space-y-4 text-xs" @submit.prevent="registerDeviceMut.mutate()">
        <label class="block space-y-1">
          <span class="block font-semibold text-text-primary">Nama Perangkat Bridge *</span>
          <input
            v-model="regDeviceName"
            type="text"
            required
            minlength="2"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-text-primary sm:h-10"
          />
        </label>
        <label class="block space-y-1">
          <span class="block font-semibold text-text-primary">IP Printer Wi-Fi (Opsional)</span>
          <input
            v-model="regHost"
            type="text"
            placeholder="Kosongkan untuk auto-discovery Wi-Fi"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-text-primary sm:h-10"
          />
        </label>
        <label class="block space-y-1">
          <span class="block font-semibold text-text-primary">Hostname mDNS (Opsional)</span>
          <input
            v-model="regMdnsHost"
            type="text"
            placeholder="HP48EA6283D5C2.local"
            class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-text-primary sm:h-10"
          />
        </label>
        <button
          type="submit"
          :disabled="registerDeviceMut.isPending.value"
          class="min-h-[44px] w-full cursor-pointer rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[42px]"
        >
          {{
            registerDeviceMut.isPending.value
              ? 'Mendaftarkan...'
              : 'Buat Perangkat & Generate Token'
          }}
        </button>
      </form>
    </SlideOver>

    <!-- Edit Bridge Device SlideOver -->
    <SlideOver
      :open="Boolean(editingDevice)"
      :title="editingDevice ? `Edit ${editingDevice.device_name}` : 'Edit Perangkat Bridge'"
      subtitle="Ubah nama, IP printer Wi-Fi, mDNS, status aktif, atau atur Wi-Fi via USB."
      @close="editingDeviceId = null"
    >
      <div v-if="editingDevice" class="space-y-6 text-xs">
        <form class="space-y-4" @submit.prevent="editDeviceMut.mutate()">
          <label class="block space-y-1">
            <span class="block font-semibold text-text-primary">Nama Perangkat Bridge *</span>
            <input
              v-model="editDeviceName"
              type="text"
              required
              minlength="2"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-text-primary sm:h-10"
            />
          </label>
          <label class="block space-y-1">
            <span class="block font-semibold text-text-primary">Model Printer</span>
            <input
              v-model="editModel"
              type="text"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 text-text-primary sm:h-10"
            />
          </label>
          <label class="block space-y-1">
            <span class="block font-semibold text-text-primary">IP Printer Wi-Fi</span>
            <input
              v-model="editHost"
              type="text"
              placeholder="Kosongkan untuk auto-discovery Wi-Fi"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-text-primary sm:h-10"
            />
          </label>
          <label class="block space-y-1">
            <span class="block font-semibold text-text-primary">Hostname mDNS</span>
            <input
              v-model="editMdnsHost"
              type="text"
              placeholder="HP48EA6283D5C2.local"
              class="h-11 w-full rounded-md border border-border bg-canvas px-3 font-mono text-text-primary sm:h-10"
            />
          </label>
          <div class="space-y-2.5 rounded-lg border border-border bg-canvas p-3">
            <label class="flex min-h-[36px] cursor-pointer items-center gap-2 text-text-primary">
              <input v-model="editDryRunMode" type="checkbox" class="h-4 w-4 accent-accent" />
              <span>Mode Uji Tanpa Kertas (Dry-Run via IPP Validate-Job saja)</span>
            </label>
            <label class="flex min-h-[36px] cursor-pointer items-center gap-2 text-text-primary">
              <input v-model="editIsActive" type="checkbox" class="h-4 w-4 accent-accent" />
              <span>Perangkat Aktif (izinkan bridge mengirim heartbeat &amp; menerima job)</span>
            </label>
          </div>
          <button
            type="submit"
            :disabled="editDeviceMut.isPending.value"
            class="min-h-[44px] w-full cursor-pointer rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[42px]"
          >
            {{ editDeviceMut.isPending.value ? 'Menyimpan...' : 'Simpan Pengaturan Perangkat' }}
          </button>
        </form>

        <!-- Auto-detected USB & Wi-Fi Provisioning Section -->
        <section
          aria-label="Koneksi USB dan Pengaturan Wi-Fi Printer"
          class="space-y-3 border-t border-border pt-5"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <Usb class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-sm font-bold text-text-primary">
                Koneksi USB &amp; Wi-Fi Printer
              </h3>
            </div>
            <StatusBadge
              :tone="getTransportBadgeMeta(editingConnectivity).tone"
              :label="getTransportBadgeMeta(editingConnectivity).label"
            />
          </div>

          <div class="space-y-1 rounded-lg border border-border bg-canvas p-3 text-text-secondary">
            <p class="flex items-center gap-1.5">
              <Usb class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>
                USB:
                <strong class="text-text-primary">
                  {{
                    editingConnectivity.usbConnected
                      ? `Terdeteksi (${editingConnectivity.usbPortName || 'USB WinUSB'})`
                      : 'Tidak terhubung'
                  }}
                </strong>
              </span>
            </p>
            <p class="flex items-center gap-1.5">
              <Wifi
                v-if="editingConnectivity.wifiConnected"
                class="h-3.5 w-3.5 shrink-0 text-[#15803D] dark:text-[#86EFAC]"
                aria-hidden="true"
              />
              <WifiOff v-else class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>
                Wi-Fi:
                <strong class="text-text-primary">
                  {{
                    editingConnectivity.wifiConnected
                      ? `${editingConnectivity.wifiSsid || 'Terhubung'}${editingConnectivity.wifiIp ? ` (${editingConnectivity.wifiIp})` : ''}`
                      : 'Offline / belum terhubung'
                  }}
                </strong>
              </span>
            </p>
          </div>

          <div
            v-if="editingDevice.pending_command === 'scan_wifi' || editingDevice.pending_command === 'configure_wifi'"
            class="rounded-lg border border-border-strong bg-surface-subtle px-3 py-2 text-text-primary"
          >
            Bridge sedang menjalankan perintah
            <span class="font-mono font-semibold">{{ editingDevice.pending_command }}</span>...
          </div>
          <div
            v-else-if="editingDevice.last_command_result"
            class="rounded-lg border border-border bg-canvas px-3 py-2 text-text-primary"
          >
            Info bridge: {{ editingDevice.last_command_result }}
          </div>

          <div v-if="editingConnectivity.usbConnected" class="space-y-3 rounded-lg border border-border bg-canvas p-3.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <p class="font-semibold text-text-primary">Atur Wi-Fi Printer via USB</p>
              <button
                type="button"
                :disabled="wifiActionMut.isPending.value || editingDevice.pending_command === 'scan_wifi'"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[36px]"
                @click="wifiActionMut.mutate({ action: 'scan_wifi' })"
              >
                <RefreshCw
                  :class="['h-3.5 w-3.5', editingDevice.pending_command === 'scan_wifi' ? 'animate-spin' : '']"
                  aria-hidden="true"
                />
                <span>
                  {{
                    editingDevice.pending_command === 'scan_wifi'
                      ? 'Memindai...'
                      : 'Scan Jaringan Wi-Fi'
                  }}
                </span>
              </button>
            </div>

            <div v-if="editingConnectivity.wifiNetworks.length > 0" class="space-y-1.5">
              <div class="flex items-center justify-between">
                <span class="font-medium text-text-secondary">Jaringan Terdeteksi (2.4 GHz)</span>
                <button
                  type="button"
                  class="min-h-[32px] cursor-pointer text-[11px] font-semibold text-accent hover:underline"
                  @click="wifiManualMode = !wifiManualMode"
                >
                  {{ wifiManualMode ? 'Pilih dari daftar' : 'Ketik SSID manual' }}
                </button>
              </div>
              <div v-if="!wifiManualMode" class="max-h-44 space-y-1.5 overflow-y-auto pr-1">
                <button
                  v-for="net in editingConnectivity.wifiNetworks"
                  :key="net.ssid"
                  type="button"
                  :disabled="!net.bandSupported"
                  :class="[
                    'flex min-h-[44px] w-full cursor-pointer items-center justify-between gap-2 rounded-md border px-3 py-2 text-left transition-colors',
                    wifiSelectedSsid === net.ssid
                      ? 'border-accent bg-surface-subtle text-text-primary'
                      : 'border-border bg-surface text-text-primary hover:border-border-strong',
                    !net.bandSupported ? 'cursor-not-allowed opacity-60' : '',
                  ]"
                  @click="selectScannedWifiNetwork(net.ssid, net.security)"
                >
                  <span class="flex min-w-0 items-center gap-2">
                    <Lock v-if="net.security !== 'open'" class="h-3.5 w-3.5 shrink-0 text-text-secondary" aria-hidden="true" />
                    <span class="truncate font-semibold">{{ net.ssid }}</span>
                  </span>
                  <span class="shrink-0 text-[11px] text-text-secondary">
                    <template v-if="!net.bandSupported">5 GHz (tidak didukung)</template>
                    <template v-else>{{ net.signalPercent }}% | {{ net.security.toUpperCase() }}</template>
                  </span>
                </button>
              </div>
            </div>

            <div v-if="wifiManualMode || editingConnectivity.wifiNetworks.length === 0" class="space-y-1">
              <label class="block space-y-1">
                <span class="block font-semibold text-text-primary">Nama Wi-Fi (SSID) *</span>
                <input
                  v-model="wifiManualSsid"
                  type="text"
                  maxlength="32"
                  placeholder="Contoh: WiFi-Toko-2.4G"
                  class="h-11 w-full rounded-md border border-border bg-surface px-3 text-text-primary sm:h-10"
                />
              </label>
            </div>

            <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
              <label class="block space-y-1">
                <span class="block font-semibold text-text-primary">Keamanan Wi-Fi</span>
                <select
                  v-model="wifiSecurityMode"
                  class="h-11 w-full rounded-md border border-border bg-surface px-2.5 text-text-primary sm:h-10"
                >
                  <option value="wpa2">WPA2-Personal</option>
                  <option value="wpa">WPA-Personal</option>
                  <option value="open">Terbuka (Tanpa Sandi)</option>
                </select>
              </label>

              <div v-if="wifiSecurityMode !== 'open'" class="space-y-1">
                <label class="block font-semibold text-text-primary" for="printer-wifi-password">
                  Kata Sandi Wi-Fi *
                </label>
                <div class="flex items-center gap-1.5">
                  <input
                    id="printer-wifi-password"
                    v-model="wifiPassword"
                    :type="wifiShowPassword ? 'text' : 'password'"
                    autocomplete="new-password"
                    placeholder="Minimal 8 karakter"
                    class="h-11 min-w-0 flex-1 rounded-md border border-border bg-surface px-3 text-text-primary sm:h-10"
                  />
                  <button
                    type="button"
                    :aria-label="wifiShowPassword ? 'Sembunyikan kata sandi Wi-Fi' : 'Tampilkan kata sandi Wi-Fi'"
                    class="inline-flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border bg-surface text-text-primary hover:border-accent sm:h-10 sm:w-10"
                    @click="wifiShowPassword = !wifiShowPassword"
                  >
                    <EyeOff v-if="wifiShowPassword" class="h-4 w-4" aria-hidden="true" />
                    <Eye v-else class="h-4 w-4" aria-hidden="true" />
                  </button>
                </div>
              </div>
            </div>

            <div class="space-y-2">
              <button
                type="button"
                class="min-h-[32px] cursor-pointer text-[11px] font-semibold text-text-secondary hover:text-text-primary hover:underline"
                @click="wifiShowPinField = !wifiShowPinField"
              >
                {{
                  wifiShowPinField
                    ? 'Sembunyikan PIN Admin Printer'
                    : 'Printer meminta PIN Admin? Masukkan PIN (opsional)'
                }}
              </button>
              <label v-if="wifiShowPinField" class="block space-y-1">
                <span class="block font-semibold text-text-primary">PIN Admin Printer (8 digit)</span>
                <input
                  v-model="wifiPrinterPin"
                  type="password"
                  autocomplete="off"
                  placeholder="Tertera di stiker pintu tinta printer"
                  class="h-11 w-full rounded-md border border-border bg-surface px-3 font-mono text-text-primary sm:h-10"
                />
              </label>
            </div>

            <p
              v-if="wifiFormError"
              role="alert"
              class="rounded-md border border-[#991B1B]/30 bg-surface px-3 py-2 font-medium text-[#991B1B] dark:text-[#FCA5A5]"
            >
              {{ wifiFormError }}
            </p>

            <button
              type="button"
              :disabled="wifiActionMut.isPending.value || editingDevice.pending_command === 'configure_wifi'"
              class="inline-flex min-h-[44px] w-full cursor-pointer items-center justify-center gap-2 rounded-md border border-border-strong bg-surface px-4 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[40px]"
              @click="handleWifiConfigureSubmit"
            >
              <Wifi class="h-4 w-4" aria-hidden="true" />
              <span>
                {{
                  wifiActionMut.isPending.value || editingDevice.pending_command === 'configure_wifi'
                    ? 'Menghubungkan Wi-Fi...'
                    : 'Hubungkan Printer ke Wi-Fi'
                }}
              </span>
            </button>
          </div>

          <p
            v-else
            class="rounded-lg border border-border bg-canvas px-3 py-2.5 text-text-secondary"
          >
            Printer belum terdeteksi lewat kabel USB. Sambungkan kabel USB printer ke PC bridge
            untuk memindai dan mengatur Wi-Fi langsung dari sini.
          </p>
        </section>
      </div>
    </SlideOver>

    <!-- Web-Only WhatsApp Control & QR SlideOver -->
    <SlideOver
      :open="Boolean(waDeviceId)"
      title="Kelola Koneksi WhatsApp Bridge"
      subtitle="Pindai QR, pakai kode 8 digit, reset sesi, atau logout WhatsApp langsung dari web."
      @close="waDeviceId = null"
    >
      <template v-if="waDeviceId">
        <ErrorState v-if="!waDevice" message="Perangkat bridge tidak ditemukan." />
        <div v-else class="space-y-4 text-xs">
          <!-- Device Live State -->
          <div class="space-y-2 rounded-lg border border-border bg-canvas p-3.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div>
                <p class="font-display text-sm font-bold text-text-primary">
                  {{ waDevice.device_name }}
                </p>
                <p class="text-[11px] text-text-secondary">Host: {{ waDevice.host || '-' }}</p>
              </div>
              <div class="flex flex-wrap items-center gap-1.5">
                <StatusBadge
                  :tone="waDevice.is_online ? 'success' : 'danger'"
                  :label="waDevice.is_online ? 'Bridge Online' : 'Bridge Offline'"
                />
                <StatusBadge
                  :tone="
                    waDevice.openwa_status === 'connected'
                      ? 'success'
                      : waDevice.openwa_status === 'qr_required'
                        ? 'warning'
                        : 'neutral'
                  "
                  :label="
                    waDevice.openwa_status === 'connected'
                      ? 'OpenWA Terhubung'
                      : waDevice.openwa_status === 'qr_required'
                        ? 'Perlu Scan QR'
                        : 'Terputus'
                  "
                />
              </div>
            </div>
            <p v-if="waDevice.pending_command" class="font-medium text-accent">
              Sedang memproses perintah "{{ waDevice.pending_command }}" di PC toko...
            </p>
            <p v-if="waDevice.last_command_result" class="text-text-secondary">
              Info terakhir: {{ waDevice.last_command_result }}
            </p>
          </div>

          <div
            v-if="!waDevice.is_online"
            class="space-y-2 rounded-lg border border-border bg-surface-subtle/60 p-3.5"
          >
            <p class="font-semibold text-text-primary">
              Layanan latar belakang di PC toko sedang tidak aktif
            </p>
            <p class="text-text-secondary">
              Perintah dari web akan otomatis dijalankan begitu layanan bridge di PC toko menyala.
              Untuk PC baru, jalankan sekali installer layanan senyap tanpa terminal:
            </p>
            <code
              class="block overflow-x-auto rounded border border-border bg-canvas px-2.5 py-2 font-mono text-[11px] text-text-primary"
            >
              cd services\print-bridge &amp;&amp; npm run service:install
            </code>
          </div>

          <!-- QR Pairing Section -->
          <div class="space-y-3 rounded-lg border border-border bg-canvas p-3.5">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <p class="font-semibold text-text-primary">Tautkan dengan QR Code</p>
              <button
                type="button"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2.5 text-[11px] font-semibold text-text-primary hover:border-accent sm:min-h-[32px]"
                @click="void devicesQuery.refetch()"
              >
                <RefreshCw class="h-3 w-3" aria-hidden="true" />
                <span>Segarkan</span>
              </button>
            </div>

            <div
              v-if="waDevice.is_online && waDevice.openwa_qr_code"
              class="flex flex-col items-center gap-3 py-1"
            >
              <QrCodeCanvas
                :value="waDevice.openwa_qr_code"
                :size="220"
                :label="`QR Code WhatsApp ${waDevice.device_name}`"
              />
              <p class="text-center text-[11px] text-text-secondary">
                Buka WhatsApp di HP toko -&gt; Perangkat Tertaut -&gt; Tautkan Perangkat, lalu
                pindai QR di atas.
              </p>
            </div>
            <p v-else-if="waDevice.openwa_status === 'connected'" class="text-text-secondary">
              WhatsApp sudah terhubung dan siap menerima dokumen cetak dari chat pribadi.
            </p>
            <p v-else class="text-text-secondary">
              Klik tombol di bawah untuk memulai sesi OpenWA dan memunculkan QR Code langsung di
              layar ini.
            </p>

            <div class="flex flex-wrap gap-2">
              <button
                type="button"
                :disabled="waActionMut.isPending.value"
                class="inline-flex min-h-[44px] flex-1 cursor-pointer items-center justify-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:min-h-[38px]"
                @click="waActionMut.mutate({ action: 'connect_qr' })"
              >
                <QrCode class="h-3.5 w-3.5" aria-hidden="true" />
                <span>Sambungkan / Tampilkan QR</span>
              </button>
              <button
                type="button"
                :disabled="waActionMut.isPending.value"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[38px]"
                @click="waActionMut.mutate({ action: 'reset_qr' })"
              >
                <RotateCcw class="h-3.5 w-3.5" aria-hidden="true" />
                <span>Reset Sesi &amp; QR Baru</span>
              </button>
            </div>
          </div>

          <!-- 8-Digit Phone Linking Code Section -->
          <div class="space-y-3 rounded-lg border border-border bg-canvas p-3.5">
            <p class="font-semibold text-text-primary">
              Atau Tautkan via Kode 8 Digit (Tanpa Kamera)
            </p>
            <div
              v-if="waDevice.is_online && waDevice.openwa_link_code"
              class="flex flex-wrap items-center gap-2.5"
            >
              <span
                class="rounded-lg border border-border bg-surface px-3.5 py-2 font-mono text-xl font-bold tracking-widest text-text-primary"
              >
                {{ waDevice.openwa_link_code }}
              </span>
              <button
                type="button"
                class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-[36px]"
                @click="void copyWaLinkCode(waDevice.openwa_link_code ?? '')"
              >
                <Check v-if="waCodeCopied" class="h-3.5 w-3.5" aria-hidden="true" />
                <Copy v-else class="h-3.5 w-3.5" aria-hidden="true" />
                <span>{{ waCodeCopied ? 'Tersalin' : 'Salin' }}</span>
              </button>
            </div>
            <form
              class="flex flex-wrap gap-2"
              @submit.prevent="
                waActionMut.mutate({ action: 'pair_link_code', phone: waPhoneInput })
              "
            >
              <input
                v-model="waPhoneInput"
                type="tel"
                required
                placeholder="Nomor WA format 628xxxxxxxxxx"
                class="h-11 min-w-[190px] flex-1 rounded-md border border-border bg-surface px-3 font-mono text-text-primary sm:h-10"
              />
              <button
                type="submit"
                :disabled="waActionMut.isPending.value"
                class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:min-h-[40px]"
              >
                Buat Kode 8 Digit
              </button>
            </form>
          </div>

          <!-- Disconnect / Logout Session -->
          <div
            class="flex items-center justify-between gap-3 rounded-lg border border-border bg-canvas p-3.5"
          >
            <div>
              <p class="font-semibold text-text-primary">Putuskan / Ganti Akun WhatsApp</p>
              <p class="text-[11px] text-text-secondary">
                Menghapus sesi lokal OpenWA di PC toko dan menghentikan koneksi WhatsApp aktif.
              </p>
            </div>
            <button
              type="button"
              :disabled="waActionMut.isPending.value"
              class="inline-flex min-h-[44px] shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-[#991B1B]/30 bg-surface px-3 text-xs font-semibold text-[#991B1B] hover:border-[#991B1B] disabled:opacity-50 dark:text-[#FCA5A5] sm:min-h-[36px]"
              @click="waActionMut.mutate({ action: 'logout_wa' })"
            >
              <XCircle class="h-3.5 w-3.5" aria-hidden="true" />
              <span>Logout WA</span>
            </button>
          </div>
        </div>
      </template>
    </SlideOver>

    <!-- Delete Device Confirmation Modal -->
    <div v-if="deletingDevice" class="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div
        class="fixed inset-0 bg-black/50"
        aria-hidden="true"
        @click="!deleteDeviceMut.isPending.value && (deletingDevice = null)"
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Konfirmasi hapus perangkat bridge"
        class="relative z-10 w-full max-w-md space-y-4 rounded-xl border border-border-strong bg-surface p-5 text-text-primary shadow-xl"
      >
        <div class="space-y-1">
          <h3 class="font-display text-base font-bold">
            Hapus Perangkat "{{ deletingDevice.device_name }}"?
          </h3>
          <p class="text-xs text-text-secondary">
            Token bridge perangkat ini akan dicabut permanen sehingga laptop/PC terkait tidak bisa
            lagi terhubung. Riwayat print job dan transaksi keuangan tetap aman tersimpan.
          </p>
        </div>
        <div class="flex flex-wrap justify-end gap-2">
          <button
            type="button"
            :disabled="deleteDeviceMut.isPending.value"
            class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary disabled:opacity-50 sm:min-h-[38px]"
            @click="deletingDevice = null"
          >
            Batal
          </button>
          <button
            type="button"
            :disabled="deleteDeviceMut.isPending.value"
            class="min-h-[44px] cursor-pointer rounded-md bg-[#991B1B] px-3.5 text-xs font-semibold text-white hover:bg-[#7F1D1D] disabled:opacity-50 sm:min-h-[38px]"
            @click="deleteDeviceMut.mutate(deletingDevice.id)"
          >
            {{ deleteDeviceMut.isPending.value ? 'Menghapus...' : 'Ya, Hapus Perangkat' }}
          </button>
        </div>
      </div>
    </div>

    <!-- One-time Token Modal -->
    <div v-if="revealedToken" class="fixed inset-0 z-50 flex items-center justify-center p-4">
      <div class="fixed inset-0 bg-black/50" aria-hidden="true" @click="revealedToken = null" />
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Agent Token Print Bridge"
        class="relative z-10 w-full max-w-lg space-y-4 rounded-xl border border-border-strong bg-surface p-5 text-text-primary shadow-xl"
      >
        <div class="space-y-1">
          <h3 class="font-display text-base font-bold">
            Token Bridge: {{ revealedToken.deviceName }}
          </h3>
          <p class="text-xs text-text-secondary">
            Simpan token ini ke <span class="font-mono">services/print-bridge/.env</span> pada
            variabel <span class="font-mono">PRINT_AGENT_TOKEN</span>. Token hanya ditampilkan satu
            kali.
          </p>
        </div>
        <div
          class="rounded-lg border border-border bg-canvas p-3 font-mono text-xs break-all text-text-primary"
        >
          {{ revealedToken.token }}
        </div>
        <div class="flex flex-wrap justify-end gap-2">
          <button
            type="button"
            class="inline-flex min-h-[44px] cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-[40px]"
            @click="void copyRevealedToken(revealedToken.token)"
          >
            <Check v-if="tokenCopied" class="h-4 w-4" aria-hidden="true" />
            <Copy v-else class="h-4 w-4" aria-hidden="true" />
            <span>{{ tokenCopied ? 'Tersalin' : 'Salin Token' }}</span>
          </button>
          <button
            type="button"
            class="min-h-[44px] cursor-pointer rounded-md border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary sm:min-h-[40px]"
            @click="revealedToken = null"
          >
            Tutup
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
