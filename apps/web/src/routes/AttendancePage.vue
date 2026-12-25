<script setup lang="ts">
import {
  createOfficeSchema,
  hasPermission,
  leaveRequestSchema,
  updateOfficeSchema,
} from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import type { ColumnDef } from '@tanstack/vue-table';
import {
  CalendarPlus,
  Check,
  ChevronDown,
  ChevronUp,
  Clock,
  Crosshair,
  Laptop,
  LogOut,
  MapPin,
  Pencil,
  Plus,
  ScanFace,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-vue-next';
import { computed, h, onMounted, onUnmounted, ref } from 'vue';
import DataTable from '../components/DataTable.vue';
import type { DataTableExportConfig, DataTableFilterOption } from '../components/dataTableTypes.ts';
import FaceVerificationModal from '../components/FaceVerificationModal.vue';
import type { VerifiedFaceResult } from '../components/faceVerificationTypes.ts';
import OfficeMapPicker from '../components/OfficeMapPicker.vue';
import { TableSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  erpApi,
  type AttendanceDeviceInfo,
  type AttendanceRecord,
  type MeResponse,
  type OfficeLocation,
} from '../lib/api.ts';
import { preloadFaceModels } from '../lib/faceRecognition.ts';
import { formatDateId, formatDateTimeId } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';
import { useErpRealtime } from '../lib/realtime.ts';

type AttendanceTab = 'records' | 'offices';
type RecordStatusFilter = 'all' | 'present' | 'late' | 'leave' | 'sick' | 'absent' | 'pending';

const ATTENDANCE_REALTIME_KEYS = [['attendance'], ['me']] as const;

const RECORD_FILTER_OPTIONS: DataTableFilterOption[] = [
  { value: 'all', label: 'Semua Status' },
  { value: 'present', label: 'Hadir Tepat Waktu' },
  { value: 'late', label: 'Terlambat' },
  { value: 'leave', label: 'Cuti / Izin' },
  { value: 'sick', label: 'Sakit' },
  { value: 'absent', label: 'Tidak Hadir' },
  { value: 'pending', label: 'Menunggu Approval' },
];

function haversineMeters(lat1: number, lon1: number, lat2: number, lon2: number): number {
  const R = 6371000;
  const toRad = (d: number) => (d * Math.PI) / 180;
  const dLat = toRad(lat2 - lat1);
  const dLon = toRad(lon2 - lon1);
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos(toRad(lat1)) * Math.cos(toRad(lat2)) * Math.sin(dLon / 2) ** 2;
  return 2 * R * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function formatDistanceId(meters: number): string {
  if (meters < 1000) return `${Math.round(meters)}m`;
  return `${(meters / 1000).toFixed(2)} km`;
}

function todayJakartaDateStr(): string {
  return new Intl.DateTimeFormat('en-CA', { timeZone: 'Asia/Jakarta' }).format(new Date());
}

function formatJakartaClockDots(date: Date): string {
  return new Intl.DateTimeFormat('en-GB', {
    timeZone: 'Asia/Jakarta',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
    .format(date)
    .replace(/:/g, '.');
}

function formatJakartaDateFull(date: Date): string {
  return new Intl.DateTimeFormat('id-ID', {
    timeZone: 'Asia/Jakarta',
    weekday: 'long',
    day: '2-digit',
    month: 'short',
    year: 'numeric',
  }).format(date);
}

function collectBrowserDeviceInfo(
  gpsAccuracyMeters?: number | null,
  biometricType?: string | null,
  faceSimilarityPercent?: number | null,
): AttendanceDeviceInfo {
  const ua = typeof navigator !== 'undefined' ? navigator.userAgent : '';
  const brand = ua.includes('Edg/')
    ? 'Edge'
    : ua.includes('Chrome/') && !ua.includes('Edg/')
      ? 'Chrome'
      : ua.includes('Firefox/')
        ? 'Firefox'
        : ua.includes('Safari/') && !ua.includes('Chrome/')
          ? 'Safari'
          : 'Web Browser';
  const os = ua.includes('Windows')
    ? 'Windows'
    : ua.includes('Android')
      ? 'Android'
      : /iPhone|iPad|iPod/.test(ua)
        ? 'iOS'
        : ua.includes('Mac OS X')
          ? 'macOS'
          : ua.includes('Linux')
            ? 'Linux'
            : 'Web OS';
  const isMobileUa = /Android|iPhone|iPad|iPod|Mobile/i.test(ua);
  return {
    brand,
    model: isMobileUa ? 'Mobile Web' : 'Desktop Web',
    manufacturer: 'Web',
    os_version: os,
    platform: 'web',
    is_physical_device: true,
    gps_accuracy_meters:
      typeof gpsAccuracyMeters === 'number' && Number.isFinite(gpsAccuracyMeters)
        ? Math.round(gpsAccuracyMeters * 10) / 10
        : null,
    is_mocked_gps: false,
    biometric_type: biometricType ?? null,
    face_similarity_percent: faceSimilarityPercent ?? null,
  };
}

function acquireBrowserGps(): Promise<{ latitude: number; longitude: number; accuracy: number }> {
  return new Promise((resolve, reject) => {
    if (typeof navigator === 'undefined' || !navigator.geolocation) {
      reject(
        new Error(
          'Browser ini tidak mendukung Geolocation API. Gunakan perangkat dengan GPS atau aplikasi mobile.',
        ),
      );
      return;
    }
    navigator.geolocation.getCurrentPosition(
      (pos) => {
        resolve({
          latitude: Number(pos.coords.latitude.toFixed(6)),
          longitude: Number(pos.coords.longitude.toFixed(6)),
          accuracy: pos.coords.accuracy,
        });
      },
      (err) => {
        const msg =
          err.code === err.PERMISSION_DENIED
            ? 'Izin lokasi GPS browser ditolak. Aktifkan izin lokasi di browser agar bisa presensi.'
            : err.code === err.TIMEOUT
              ? 'Pembacaan GPS browser timeout (12 detik). Pastikan sinyal GPS perangkat aktif.'
              : `Gagal mengambil GPS browser: ${err.message}`;
        reject(new Error(msg));
      },
      { enableHighAccuracy: true, timeout: 12000, maximumAge: 0 },
    );
  });
}

const props = defineProps<{
  me?: MeResponse;
}>();

const injectedMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? injectedMe!.value);

const queryClient = useQueryClient();
const canView = computed(() => hasPermission(me.value.permissions, 'attendance', 'view'));
const canCreate = computed(() => hasPermission(me.value.permissions, 'attendance', 'create'));
const canApprove = computed(() => hasPermission(me.value.permissions, 'attendance', 'approve'));
const isOwner = computed(() => me.value.role === 'owner');
const isHrOrOwner = computed(() => me.value.role === 'owner' || me.value.role === 'hr');

useErpRealtime({
  feed: 'erp:attendance',
  enabled: canView,
  queryKeysToInvalidate: ATTENDANCE_REALTIME_KEYS,
});

const nowClock = ref(new Date());
let clockTimer: number | null = null;
let preloadIdleId: number | null = null;
let preloadTimerId: number | null = null;

type IdleWindow = Window & {
  requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
  cancelIdleCallback?: (id: number) => void;
};

onMounted(() => {
  clockTimer = window.setInterval(() => {
    nowClock.value = new Date();
  }, 1000);

  if (canCreate.value) {
    const warmModels = () => {
      preloadIdleId = null;
      preloadTimerId = null;
      void Promise.resolve()
        .then(() => preloadFaceModels())
        .catch(() => undefined);
    };
    const idleWin = window as IdleWindow;
    if (typeof idleWin.requestIdleCallback === 'function') {
      preloadIdleId = idleWin.requestIdleCallback(warmModels, { timeout: 2500 });
    } else {
      preloadTimerId = window.setTimeout(warmModels, 1200);
    }
  }
});

onUnmounted(() => {
  if (clockTimer !== null) {
    window.clearInterval(clockTimer);
    clockTimer = null;
  }
  const idleWin = window as IdleWindow;
  if (preloadIdleId !== null && typeof idleWin.cancelIdleCallback === 'function') {
    idleWin.cancelIdleCallback(preloadIdleId);
    preloadIdleId = null;
  }
  if (preloadTimerId !== null) {
    window.clearTimeout(preloadTimerId);
    preloadTimerId = null;
  }
});

const formattedClockDots = computed(() => formatJakartaClockDots(nowClock.value));
const formattedClockDate = computed(() => formatJakartaDateFull(nowClock.value));

const tab = ref<AttendanceTab>('records');
const statusFilter = ref<RecordStatusFilter>('all');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);

// Clock-in & telemetry state
const officeId = ref('');
const latInput = ref('');
const lngInput = ref('');
const gpsAccuracy = ref<number | null>(null);
const qrToken = ref('');
const busyStage = ref<string | null>(null);
const showManualOptions = ref(false);
const confirmDeleteFace = ref(false);
const verifyModalMode = ref<'closed' | 'clock_in' | 'clock_out' | 'enroll'>('closed');
const verifyModalReplace = ref(false);
const verifyModalError = ref<string | null>(null);
const pendingCoords = ref<{
  latitude: number;
  longitude: number;
  accuracy: number | null;
} | null>(null);

// SlideOvers
const leaveDrawerOpen = ref(false);
const leaveFormError = ref<string | null>(null);
const officeModalMode = ref<'closed' | 'create' | 'edit'>('closed');
const editingOfficeId = ref<string | null>(null);
const officeFormError = ref<string | null>(null);

// Leave form
const leaveDate = ref(todayJakartaDateStr());
const leaveStatus = ref<'leave' | 'sick'>('leave');
const leaveNote = ref('');

// Office form
const offName = ref('');
const offLat = ref('-6.8694');
const offLng = ref('109.1402');
const offRadius = ref('250');
const offStart = ref('09:00');
const offEnd = ref('17:00');

const officesQuery = useQuery({
  queryKey: ['attendance', 'offices'],
  queryFn: erpApi.attendance.offices,
  enabled: canView,
});

const recordsQuery = useQuery({
  queryKey: ['attendance', 'records'],
  queryFn: erpApi.attendance.records,
  enabled: canView,
});

const faceStatusQuery = useQuery({
  queryKey: ['attendance', 'face-status'],
  queryFn: erpApi.attendance.faceStatus,
  enabled: canCreate,
});

async function invalidateAtt(): Promise<void> {
  await queryClient.invalidateQueries({ queryKey: ['attendance'] });
  await queryClient.invalidateQueries({ queryKey: ['me'] });
}

const clockInMut = useMutation({
  mutationFn: erpApi.attendance.clockIn,
  onSuccess: async (res) => {
    await invalidateAtt();
    qrToken.value = '';
    feedback.value = {
      kind: 'success',
      text: `Clock-in berhasil tercatat (${formatDistanceId(res.distance_meters)} dari titik kantor).`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const clockOutMut = useMutation({
  mutationFn: erpApi.attendance.clockOut,
  onSuccess: async () => {
    await invalidateAtt();
    qrToken.value = '';
    feedback.value = { kind: 'success', text: 'Clock-out berhasil dicatat.' };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const leaveMut = useMutation({
  mutationFn: erpApi.attendance.requestLeave,
  onSuccess: async () => {
    await invalidateAtt();
    leaveDrawerOpen.value = false;
    leaveFormError.value = null;
    leaveNote.value = '';
    feedback.value = { kind: 'success', text: 'Pengajuan cuti/sakit berhasil dikirim.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    leaveFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const approveMut = useMutation({
  mutationFn: (vars: { id: string; decision: 'approved' | 'rejected' }) =>
    erpApi.attendance.approveAttendance(vars.id, vars.decision),
  onSuccess: async () => {
    await invalidateAtt();
    feedback.value = { kind: 'success', text: 'Status pengajuan absensi diperbarui.' };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const createOfficeMut = useMutation({
  mutationFn: erpApi.attendance.createOffice,
  onSuccess: async () => {
    await invalidateAtt();
    officeModalMode.value = 'closed';
    editingOfficeId.value = null;
    officeFormError.value = null;
    offName.value = '';
    feedback.value = { kind: 'success', text: 'Lokasi kantor berhasil ditambahkan.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    officeFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const updateOfficeMut = useMutation({
  mutationFn: (vars: {
    id: string;
    body: Partial<{
      name: string;
      latitude: number;
      longitude: number;
      radius_meters: number;
      work_start_time: string;
      work_end_time: string;
    }>;
  }) => erpApi.attendance.updateOffice(vars.id, vars.body),
  onSuccess: async () => {
    await invalidateAtt();
    officeModalMode.value = 'closed';
    editingOfficeId.value = null;
    officeFormError.value = null;
    feedback.value = { kind: 'success', text: 'Posisi & radius kantor berhasil diperbarui.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    officeFormError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const deleteFaceMut = useMutation({
  mutationFn: () => erpApi.attendance.deleteMyFace(),
  onSuccess: async () => {
    confirmDeleteFace.value = false;
    await queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] });
    await queryClient.invalidateQueries({ queryKey: ['profile-summary'] });
    feedback.value = { kind: 'success', text: 'Data wajah terdaftar telah dihapus.' };
  },
  onError: (err) => {
    confirmDeleteFace.value = false;
    feedback.value = {
      kind: 'error',
      text: err instanceof Error ? err.message : 'Gagal menghapus data wajah.',
    };
  },
});

const offices = computed(() => officesQuery.data.value?.offices ?? []);
const records = computed(() => recordsQuery.data.value?.records ?? []);
const selectedOffice = computed(
  () => offices.value.find((o) => o.id === officeId.value) ?? offices.value[0] ?? null,
);

const filteredRecords = computed(() => {
  if (statusFilter.value === 'all') return records.value;
  if (statusFilter.value === 'pending') {
    return records.value.filter((r) => r.approval_status === 'pending');
  }
  return records.value.filter((r) => r.status === statusFilter.value);
});

const todayDateStr = computed(() => todayJakartaDateStr());
const todayRecord = computed(
  () =>
    records.value.find(
      (r) => r.employee_id === me.value.employee.id && r.attendance_date === todayDateStr.value,
    ) ?? null,
);
const hasClockedIn = computed(() => Boolean(todayRecord.value?.clock_in_at));
const hasClockedOut = computed(() => Boolean(todayRecord.value?.clock_out_at));
const browserPreviewDevice = computed(() => collectBrowserDeviceInfo(gpsAccuracy.value));

const estimatedDistance = computed(() => {
  if (!selectedOffice.value) return null;
  const lat = Number(latInput.value);
  const lng = Number(lngInput.value);
  if (!Number.isFinite(lat) || !Number.isFinite(lng) || !latInput.value || !lngInput.value) {
    return null;
  }
  return Math.round(
    haversineMeters(lat, lng, selectedOffice.value.latitude, selectedOffice.value.longitude),
  );
});

const officeMapLat = computed(() => {
  const num = Number(offLat.value);
  return Number.isFinite(num) ? num : -6.8694;
});

const officeMapLng = computed(() => {
  const num = Number(offLng.value);
  return Number.isFinite(num) ? num : 109.1402;
});

const officeMapRadius = computed(() =>
  Math.max(20, Math.min(5000, Math.trunc(Number(offRadius.value) || 250))),
);

const recordExportConfig: DataTableExportConfig<AttendanceRecord> = {
  filename: 'riwayat-absensi-myekalliptus.csv',
  headers: ['Tanggal', 'Kode', 'Nama', 'Kantor', 'ClockIn', 'ClockOut', 'Status', 'Approval'],
  mapRow: (r) => [
    r.attendance_date,
    r.employee_code,
    r.employee_name,
    r.office_name ?? '-',
    r.clock_in_at ?? '-',
    r.clock_out_at ?? '-',
    r.status,
    r.approval_status,
  ],
};

const columns = computed<Array<ColumnDef<AttendanceRecord, any>>>(() => [
  {
    accessorKey: 'attendance_date',
    header: 'Tanggal',
    cell: ({ row }) => h('span', formatDateId(row.original.attendance_date)),
  },
  {
    accessorKey: 'employee_name',
    header: 'Karyawan',
    cell: ({ row }) =>
      h('div', [
        h('p', { class: 'font-semibold text-text-primary' }, row.original.employee_name),
        h('p', { class: 'text-xs text-text-secondary' }, row.original.employee_code),
      ]),
  },
  {
    accessorKey: 'clock_in_at',
    header: 'Masuk / Keluar',
    cell: ({ row }) =>
      h('div', { class: 'text-xs tabular-nums' }, [
        h(
          'p',
          `In: ${row.original.clock_in_at ? formatDateTimeId(row.original.clock_in_at) : '-'}`,
        ),
        h(
          'p',
          { class: 'text-text-secondary' },
          `Out: ${row.original.clock_out_at ? formatDateTimeId(row.original.clock_out_at) : '-'}`,
        ),
      ]),
  },
  {
    accessorKey: 'status',
    header: 'Kehadiran',
    cell: ({ row }) => {
      const st = row.original.status;
      return h(StatusBadge, {
        tone:
          st === 'present'
            ? 'success'
            : st === 'late'
              ? 'warning'
              : st === 'absent'
                ? 'danger'
                : 'info',
        label: `${st.toUpperCase()}${
          row.original.late_minutes > 0 ? ` (${row.original.late_minutes}m)` : ''
        }`,
      });
    },
  },
  {
    id: 'telemetry',
    header: 'Verifikasi & Perangkat',
    cell: ({ row }) => {
      const rec = row.original;
      const method = rec.clock_in_method;
      const methodLabel =
        method === 'biometric'
          ? 'Biometrik'
          : method === 'face_scan'
            ? 'Scan Wajah'
            : method === 'qr'
              ? 'QR Kantor'
              : method === 'selfie'
                ? 'Selfie'
                : '-';
      const deviceText = rec.clock_in_device?.model || rec.clock_in_device?.brand || null;
      const ipText = rec.clock_in_ip || rec.clock_in_device?.local_ip || null;
      return h('div', { class: 'text-xs' }, [
        h('p', { class: 'font-semibold text-text-primary' }, methodLabel),
        h(
          'p',
          { class: 'text-text-secondary' },
          `${deviceText ?? 'Perangkat standar'}${ipText ? ` | ${ipText}` : ''}`,
        ),
      ]);
    },
  },
  {
    accessorKey: 'approval_status',
    header: 'Approval',
    cell: ({ row }) => {
      const ap = row.original.approval_status;
      return h(StatusBadge, {
        tone: ap === 'approved' ? 'accent' : ap === 'pending' ? 'warning' : 'danger',
        label: ap.toUpperCase(),
      });
    },
  },
  {
    id: 'actions',
    header: 'Aksi',
    enableSorting: false,
    cell: ({ row }) => {
      if (!canApprove.value || row.original.approval_status !== 'pending') return '-';
      return h('div', { class: 'flex items-center gap-1.5' }, [
        h(
          'button',
          {
            type: 'button',
            onClick: () => approveMut.mutate({ id: row.original.id, decision: 'approved' }),
            class:
              'inline-flex min-h-11 items-center gap-1 rounded border border-border-strong bg-accent-soft px-2.5 py-1 text-xs font-semibold text-[#115E59] dark:text-[#34D399] sm:min-h-0 sm:px-2',
          },
          [h(Check, { class: 'h-3 w-3', 'aria-hidden': 'true' }), 'Setujui'],
        ),
        h(
          'button',
          {
            type: 'button',
            onClick: () => approveMut.mutate({ id: row.original.id, decision: 'rejected' }),
            class:
              'inline-flex min-h-11 items-center gap-1 rounded border border-border-strong bg-danger-soft px-2.5 py-1 text-xs font-semibold text-[#991B1B] dark:text-[#FCA5A5] sm:min-h-0 sm:px-2',
          },
          [h(X, { class: 'h-3 w-3', 'aria-hidden': 'true' }), 'Tolak'],
        ),
      ]);
    },
  },
]);

function openLeaveDrawer(): void {
  leaveFormError.value = null;
  leaveDrawerOpen.value = true;
}

function openCreateOffice(): void {
  officeFormError.value = null;
  officeModalMode.value = 'create';
  editingOfficeId.value = null;
  offName.value = '';
  offLat.value = '-6.8694';
  offLng.value = '109.1402';
  offRadius.value = '250';
  offStart.value = '09:00';
  offEnd.value = '17:00';
}

function openEditOffice(office: OfficeLocation): void {
  officeFormError.value = null;
  officeModalMode.value = 'edit';
  editingOfficeId.value = office.id;
  offName.value = office.name;
  offLat.value = String(office.latitude);
  offLng.value = String(office.longitude);
  offRadius.value = String(office.radius_meters);
  offStart.value = office.work_start_time;
  offEnd.value = office.work_end_time;
}

function handleOfficeMapPick(lat: number, lng: number): void {
  offLat.value = String(lat);
  offLng.value = String(lng);
}

function captureOfficeBrowserGps(): void {
  if (!navigator.geolocation) {
    feedback.value = { kind: 'error', text: 'Browser tidak mendukung Geolocation API.' };
    return;
  }
  navigator.geolocation.getCurrentPosition(
    (pos) => {
      offLat.value = pos.coords.latitude.toFixed(6);
      offLng.value = pos.coords.longitude.toFixed(6);
    },
    (err) => {
      feedback.value = { kind: 'error', text: `Gagal mengambil GPS browser: ${err.message}` };
    },
    { enableHighAccuracy: true, timeout: 10000 },
  );
}

function closeVerifyModal(): void {
  verifyModalMode.value = 'closed';
  verifyModalReplace.value = false;
  verifyModalError.value = null;
}

function handleFaceEnrolled(): void {
  void queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] });
  void queryClient.invalidateQueries({ queryKey: ['profile-summary'] });
}

function ensureFaceStatusFresh(): void {
  if (canCreate.value && !faceStatusQuery.data.value && !faceStatusQuery.isFetching.value) {
    void faceStatusQuery.refetch();
  }
}

async function handleRetryFaceStatus(): Promise<void> {
  if (!canCreate.value || faceStatusQuery.isFetching.value) return;
  await faceStatusQuery.refetch();
}

function handleStartEnrollFace(replace = false): void {
  if (busyStage.value || clockInMut.isPending.value || clockOutMut.isPending.value) return;
  feedback.value = null;
  verifyModalError.value = null;
  verifyModalReplace.value = replace;
  ensureFaceStatusFresh();
  verifyModalMode.value = 'enroll';
}

async function captureBrowserGps(): Promise<void> {
  busyStage.value = 'Membaca GPS perangkat...';
  try {
    const pos = await acquireBrowserGps();
    latInput.value = pos.latitude.toFixed(6);
    lngInput.value = pos.longitude.toFixed(6);
    gpsAccuracy.value = pos.accuracy;
    feedback.value = {
      kind: 'success',
      text: `Koordinat GPS diambil (akurasi ${Math.round(pos.accuracy)}m).`,
    };
  } catch (err) {
    showManualOptions.value = true;
    feedback.value = { kind: 'error', text: (err as Error).message };
  } finally {
    busyStage.value = null;
  }
}

async function submitClockInWithPayload(params: {
  latitude: number;
  longitude: number;
  accuracy: number | null;
  selfie_object_key?: string | null;
  qr_token?: string | null;
  verification_method: 'face_scan' | 'qr' | 'selfie';
  biometric_type: string;
  face_model?: 'web_faceapi_128d';
  face_descriptor?: number[];
  face_similarity_percent?: number | null;
}): Promise<void> {
  if (!selectedOffice.value) return;
  await clockInMut.mutateAsync({
    office_id: selectedOffice.value.id,
    latitude: params.latitude,
    longitude: params.longitude,
    selfie_object_key: params.selfie_object_key ?? null,
    qr_token: params.qr_token ?? null,
    verification_method: params.verification_method,
    face_model: params.face_model,
    face_descriptor: params.face_descriptor,
    device_info: collectBrowserDeviceInfo(
      params.accuracy,
      params.biometric_type,
      params.face_similarity_percent,
    ),
  });
}

async function handleOneClickClockIn(): Promise<void> {
  if (!selectedOffice.value || busyStage.value || clockInMut.isPending.value) return;
  feedback.value = null;
  verifyModalError.value = null;

  let lat = Number(latInput.value);
  let lng = Number(lngInput.value);
  let acc = gpsAccuracy.value;

  if (!latInput.value || !lngInput.value || !Number.isFinite(lat) || !Number.isFinite(lng)) {
    busyStage.value = 'Membaca lokasi GPS browser...';
    try {
      const pos = await acquireBrowserGps();
      lat = pos.latitude;
      lng = pos.longitude;
      acc = pos.accuracy;
      latInput.value = lat.toFixed(6);
      lngInput.value = lng.toFixed(6);
      gpsAccuracy.value = acc;
    } catch (err) {
      busyStage.value = null;
      showManualOptions.value = true;
      feedback.value = { kind: 'error', text: (err as Error).message };
      return;
    }
    busyStage.value = null;
  }

  const trimmedQr = qrToken.value.trim();
  if (trimmedQr) {
    busyStage.value = 'Mengirim presensi masuk...';
    try {
      await submitClockInWithPayload({
        latitude: lat,
        longitude: lng,
        accuracy: acc,
        qr_token: trimmedQr,
        verification_method: 'qr',
        biometric_type: 'web_qr',
      });
    } finally {
      busyStage.value = null;
    }
    return;
  }

  pendingCoords.value = { latitude: lat, longitude: lng, accuracy: acc };
  verifyModalReplace.value = false;
  ensureFaceStatusFresh();
  verifyModalMode.value = 'clock_in';
}

async function handleVerifiedFaceSubmit(result: VerifiedFaceResult): Promise<void> {
  verifyModalError.value = null;
  if (verifyModalMode.value === 'clock_out') {
    busyStage.value = 'Mencatat Clock-Out...';
    try {
      await clockOutMut.mutateAsync({
        latitude: pendingCoords.value?.latitude,
        longitude: pendingCoords.value?.longitude,
        selfie_object_key: result.selfieKey,
        verification_method: 'face_scan',
        face_model: result.model,
        face_descriptor: result.descriptor,
        device_info: collectBrowserDeviceInfo(
          pendingCoords.value?.accuracy ?? gpsAccuracy.value,
          'web_face_scan',
          result.similarityPercent ?? null,
        ),
      });
      await queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] });
      closeVerifyModal();
    } finally {
      busyStage.value = null;
    }
    return;
  }

  if (!pendingCoords.value) {
    throw new Error('Koordinat GPS belum tersedia. Silakan ulangi absensi.');
  }

  busyStage.value = 'Mencatat Clock-In...';
  try {
    await submitClockInWithPayload({
      latitude: pendingCoords.value.latitude,
      longitude: pendingCoords.value.longitude,
      accuracy: pendingCoords.value.accuracy,
      selfie_object_key: result.selfieKey,
      verification_method: 'face_scan',
      face_model: result.model,
      face_descriptor: result.descriptor,
      face_similarity_percent: result.similarityPercent ?? null,
      biometric_type: 'web_face_scan',
    });
    await queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] });
    closeVerifyModal();
  } finally {
    busyStage.value = null;
  }
}

async function handleModalQrSubmit(tokenInput: string): Promise<void> {
  const trimmed = tokenInput.trim();
  if (trimmed.length < 3) {
    throw new Error('Masukkan token QR kantor minimal 3 karakter.');
  }
  verifyModalError.value = null;

  if (verifyModalMode.value === 'clock_out') {
    busyStage.value = 'Memverifikasi token QR...';
    try {
      await clockOutMut.mutateAsync({
        latitude: pendingCoords.value?.latitude,
        longitude: pendingCoords.value?.longitude,
        qr_token: trimmed,
        verification_method: 'qr',
        device_info: collectBrowserDeviceInfo(
          pendingCoords.value?.accuracy ?? gpsAccuracy.value,
          'web_qr',
        ),
      });
      closeVerifyModal();
    } finally {
      busyStage.value = null;
    }
    return;
  }

  if (!pendingCoords.value) {
    throw new Error('Koordinat GPS belum tersedia. Silakan ulangi absensi.');
  }
  busyStage.value = 'Memverifikasi token QR...';
  try {
    await submitClockInWithPayload({
      latitude: pendingCoords.value.latitude,
      longitude: pendingCoords.value.longitude,
      accuracy: pendingCoords.value.accuracy,
      qr_token: trimmed,
      verification_method: 'qr',
      biometric_type: 'web_qr',
    });
    closeVerifyModal();
  } finally {
    busyStage.value = null;
  }
}

async function handleOneClickClockOut(): Promise<void> {
  if (busyStage.value || clockOutMut.isPending.value) return;
  feedback.value = null;
  verifyModalError.value = null;
  busyStage.value = 'Membaca GPS perangkat...';

  let lat =
    latInput.value && Number.isFinite(Number(latInput.value)) ? Number(latInput.value) : undefined;
  let lng =
    lngInput.value && Number.isFinite(Number(lngInput.value)) ? Number(lngInput.value) : undefined;
  let acc = gpsAccuracy.value;

  if (lat === undefined || lng === undefined) {
    try {
      const pos = await acquireBrowserGps();
      lat = pos.latitude;
      lng = pos.longitude;
      acc = pos.accuracy;
      latInput.value = lat.toFixed(6);
      lngInput.value = lng.toFixed(6);
      gpsAccuracy.value = acc;
    } catch {
      // Backend /clock-out mengizinkan absen pulang tanpa GPS saat sensor tidak tersedia.
    }
  }

  const trimmedQr = qrToken.value.trim();
  if (trimmedQr) {
    busyStage.value = 'Mengirim Clock-Out...';
    try {
      await clockOutMut.mutateAsync({
        latitude: lat,
        longitude: lng,
        qr_token: trimmedQr,
        verification_method: 'qr',
        device_info: collectBrowserDeviceInfo(acc, 'web_qr'),
      });
    } finally {
      busyStage.value = null;
    }
    return;
  }

  busyStage.value = null;
  pendingCoords.value =
    lat !== undefined && lng !== undefined
      ? { latitude: lat, longitude: lng, accuracy: acc }
      : null;
  verifyModalReplace.value = false;
  ensureFaceStatusFresh();
  verifyModalMode.value = 'clock_out';
}

function submitLeaveRequest(): void {
  leaveFormError.value = null;
  const parsed = leaveRequestSchema.safeParse({
    attendance_date: leaveDate.value,
    status: leaveStatus.value,
    note: leaveNote.value.trim(),
  });
  if (!parsed.success) {
    leaveFormError.value =
      parsed.error.issues[0]?.message ?? 'Tanggal dan keterangan izin minimal 3 karakter.';
    return;
  }
  leaveMut.mutate(parsed.data);
}

function submitOfficeForm(): void {
  officeFormError.value = null;
  const payload = {
    name: offName.value.trim(),
    latitude: Number(offLat.value),
    longitude: Number(offLng.value),
    radius_meters: Math.max(20, Math.min(5000, Math.trunc(Number(offRadius.value) || 150))),
    work_start_time: offStart.value.trim(),
    work_end_time: offEnd.value.trim(),
  };

  if (officeModalMode.value === 'edit' && editingOfficeId.value) {
    const parsed = updateOfficeSchema.safeParse(payload);
    if (!parsed.success) {
      officeFormError.value =
        parsed.error.issues[0]?.message ?? 'Periksa nama kantor, koordinat, radius, dan jam kerja.';
      return;
    }
    updateOfficeMut.mutate({ id: editingOfficeId.value, body: parsed.data });
    return;
  }

  const parsed = createOfficeSchema.safeParse(payload);
  if (!parsed.success) {
    officeFormError.value =
      parsed.error.issues[0]?.message ?? 'Periksa nama kantor, koordinat, radius, dan jam kerja.';
    return;
  }
  createOfficeMut.mutate(parsed.data);
}
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses Modul Absensi Ditolak"
    description="Role Anda tidak memiliki izin attendance:view."
  />

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="min-w-0">
        <h2 class="font-display text-lg font-bold text-text-primary">
          Absensi &amp; Geofencing Karyawan
        </h2>
        <p class="text-xs text-text-secondary">
          Clock-in berbasis radius GPS + selfie Object Storage / QR kantor, shift, cuti, dan lembur
        </p>
      </div>

      <button
        v-if="canCreate"
        type="button"
        class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9"
        @click="openLeaveDrawer"
      >
        <CalendarPlus class="h-3.5 w-3.5" aria-hidden="true" />
        Ajukan Cuti / Sakit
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
      <span class="min-w-0">{{ feedback.text }}</span>
      <button
        type="button"
        class="min-h-11 shrink-0 px-1 underline sm:min-h-0"
        @click="feedback = null"
      >
        Tutup
      </button>
    </div>

    <section
      v-if="canCreate && selectedOffice"
      class="space-y-4 rounded-xl border border-border bg-surface p-5"
    >
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border pb-3">
        <div class="flex flex-wrap items-center gap-3">
          <div class="flex items-center gap-2">
            <Clock class="h-4 w-4 text-accent" aria-hidden="true" />
            <h3 class="font-display text-sm font-bold text-text-primary">Presensi Hari Ini</h3>
          </div>
          <div
            aria-label="Jam waktu nyata"
            class="flex flex-wrap items-baseline gap-x-2.5 gap-y-0.5 rounded-lg border border-border bg-surface-subtle px-3 py-2"
          >
            <span
              class="font-mono text-2xl font-bold tracking-tight text-text-primary tabular-nums sm:text-[28px]"
            >
              {{ formattedClockDots }}
            </span>
            <span class="text-[11px] font-semibold uppercase tracking-wider text-accent">WIB</span>
            <span class="text-xs font-medium text-text-secondary">{{ formattedClockDate }}</span>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <StatusBadge
            :tone="hasClockedOut ? 'success' : hasClockedIn ? 'accent' : 'warning'"
            :label="
              hasClockedOut ? 'Absensi Selesai' : hasClockedIn ? 'Sudah Masuk' : 'Belum Clock-In'
            "
          />
          <StatusBadge
            v-if="estimatedDistance !== null"
            :tone="estimatedDistance <= selectedOffice.radius_meters ? 'success' : 'danger'"
            :label="`Jarak ${formatDistanceId(estimatedDistance)} / maks ${selectedOffice.radius_meters}m`"
          />
          <StatusBadge
            v-if="canCreate && !faceStatusQuery.isLoading.value && faceStatusQuery.data.value"
            :tone="faceStatusQuery.data.value.enrolled ? 'accent' : 'warning'"
            :label="faceStatusQuery.data.value.enrolled ? 'Wajah Terdaftar' : 'Belum Daftar Wajah'"
          />
        </div>
      </div>

      <div class="flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
        <div class="min-w-0 flex-1 space-y-3">
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div class="space-y-1">
              <label for="att-office" class="block text-xs font-semibold">Lokasi Kantor</label>
              <select
                id="att-office"
                :value="selectedOffice.id"
                class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
                @change="(e) => (officeId = (e.target as HTMLSelectElement).value)"
              >
                <option v-for="o in offices" :key="o.id" :value="o.id">
                  {{ o.name }} ({{ o.work_start_time }} - {{ o.work_end_time }})
                </option>
              </select>
            </div>

            <div class="flex flex-wrap items-end gap-2">
              <div class="rounded-md border border-border bg-surface-subtle px-3 py-1.5 text-xs">
                <span class="text-text-secondary">Shift: </span>
                <span class="font-semibold text-text-primary tabular-nums">
                  {{ selectedOffice.work_start_time }} - {{ selectedOffice.work_end_time }} WIB
                </span>
              </div>
              <div class="rounded-md border border-border bg-surface-subtle px-3 py-1.5 text-xs">
                <span class="text-text-secondary">Radius: </span>
                <span class="font-semibold text-text-primary tabular-nums">
                  {{ selectedOffice.radius_meters }}m
                </span>
              </div>
            </div>
          </div>

          <div class="flex flex-wrap items-center gap-2 text-xs">
            <span
              class="inline-flex items-center gap-1.5 rounded-full border border-border bg-surface-subtle px-2.5 py-1 text-text-primary"
            >
              <MapPin class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              {{
                latInput && lngInput
                  ? `GPS siap (${Number(latInput).toFixed(4)}, ${Number(lngInput).toFixed(4)}${gpsAccuracy !== null ? ` · akurasi ${Math.round(gpsAccuracy)}m` : ''})`
                  : 'GPS otomatis dibaca saat presensi'
              }}
            </span>
            <span
              class="inline-flex items-center gap-1.5 rounded-full border border-border bg-surface-subtle px-2.5 py-1 text-text-primary"
            >
              <Laptop class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              {{ browserPreviewDevice.brand }} · {{ browserPreviewDevice.os_version }} ({{
                browserPreviewDevice.model
              }})
            </span>
            <span
              class="inline-flex items-center gap-1.5 rounded-full border border-border bg-surface-subtle px-2.5 py-1 text-text-secondary"
            >
              <ShieldCheck class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              IP dicatat otomatis oleh server
            </span>
          </div>

          <p v-if="todayRecord" class="text-xs text-text-secondary tabular-nums">
            Catatan hari ini: Masuk
            <strong class="text-text-primary">
              {{ todayRecord.clock_in_at ? formatDateTimeId(todayRecord.clock_in_at) : '-' }}
            </strong>
            · Pulang
            <strong class="text-text-primary">
              {{ todayRecord.clock_out_at ? formatDateTimeId(todayRecord.clock_out_at) : 'Belum' }}
            </strong>
          </p>
        </div>

        <div class="flex shrink-0 flex-wrap items-center gap-2">
          <button
            v-if="!hasClockedIn"
            type="button"
            :disabled="Boolean(busyStage) || clockInMut.isPending.value"
            class="inline-flex h-11 items-center justify-center gap-2 rounded-lg bg-accent px-5 text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50"
            @click="() => void handleOneClickClockIn()"
          >
            <ScanFace class="h-4 w-4" aria-hidden="true" />
            {{ busyStage || (clockInMut.isPending.value ? 'Memproses...' : 'Absen Masuk (1-Klik)') }}
          </button>

          <button
            v-else-if="!hasClockedOut"
            type="button"
            :disabled="Boolean(busyStage) || clockOutMut.isPending.value"
            class="inline-flex h-11 items-center justify-center gap-2 rounded-lg border border-border-strong bg-accent-soft px-5 text-sm font-semibold text-[#115E59] hover:border-accent disabled:opacity-50 dark:text-[#34D399]"
            @click="() => void handleOneClickClockOut()"
          >
            <LogOut class="h-4 w-4" aria-hidden="true" />
            {{
              busyStage || (clockOutMut.isPending.value ? 'Memproses...' : 'Absen Pulang (1-Klik)')
            }}
          </button>

          <div
            v-else
            class="inline-flex h-11 items-center justify-center gap-2 rounded-lg border border-border bg-surface-subtle px-4 text-xs font-semibold text-text-secondary"
          >
            <Check class="h-4 w-4 text-accent" aria-hidden="true" />
            Presensi Hari Ini Selesai
          </div>

          <button
            v-if="canCreate && faceStatusQuery.data.value && !faceStatusQuery.data.value.enrolled"
            type="button"
            :disabled="
              Boolean(busyStage) || clockInMut.isPending.value || clockOutMut.isPending.value
            "
            class="inline-flex h-11 items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
            @click="handleStartEnrollFace(false)"
          >
            <ScanFace class="h-4 w-4 text-accent" aria-hidden="true" />
            Daftar Wajah
          </button>

          <button
            v-else-if="canCreate && faceStatusQuery.data.value?.enrolled"
            type="button"
            :disabled="
              Boolean(busyStage) || clockInMut.isPending.value || clockOutMut.isPending.value
            "
            class="inline-flex h-11 items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50"
            @click="handleStartEnrollFace(true)"
          >
            <ScanFace class="h-4 w-4 text-accent" aria-hidden="true" />
            Perbarui Wajah
          </button>

          <button
            type="button"
            :aria-expanded="showManualOptions"
            class="inline-flex h-11 items-center justify-center gap-1.5 rounded-lg border border-border-strong bg-surface px-3.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
            @click="showManualOptions = !showManualOptions"
          >
            <ChevronUp v-if="showManualOptions" class="h-3.5 w-3.5" aria-hidden="true" />
            <ChevronDown v-else class="h-3.5 w-3.5" aria-hidden="true" />
            {{ showManualOptions ? 'Tutup Opsi QR & Wajah' : isHrOrOwner ? 'Opsi Manual / QR' : 'Opsi QR & Wajah' }}
          </button>
        </div>
      </div>

      <div v-if="showManualOptions" class="space-y-3 border-t border-border pt-4">
        <div :class="['grid grid-cols-1 gap-3', isHrOrOwner ? 'sm:grid-cols-3' : 'sm:grid-cols-1']">
          <div v-if="isHrOrOwner" class="space-y-1">
            <label for="att-lat" class="block text-xs font-semibold">Latitude Manual</label>
            <input
              id="att-lat"
              v-model="latInput"
              type="number"
              step="any"
              :placeholder="String(selectedOffice.latitude)"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>

          <div v-if="isHrOrOwner" class="space-y-1">
            <label for="att-lng" class="block text-xs font-semibold">Longitude Manual</label>
            <input
              id="att-lng"
              v-model="lngInput"
              type="number"
              step="any"
              :placeholder="String(selectedOffice.longitude)"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>

          <div class="space-y-1">
            <label for="att-qr" class="block text-xs font-semibold">Token QR Kantor</label>
            <input
              id="att-qr"
              v-model="qrToken"
              placeholder="Contoh: OFFICE-TEGAL-QR"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            :disabled="Boolean(busyStage)"
            class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent sm:h-9"
            @click="() => void captureBrowserGps()"
          >
            <Crosshair class="h-3.5 w-3.5" aria-hidden="true" />
            Ambil GPS Browser
          </button>

          <button
            v-if="faceStatusQuery.data.value?.enrolled && !confirmDeleteFace"
            type="button"
            class="inline-flex h-11 items-center gap-1.5 rounded-md border border-[#FCA5A5] bg-danger-soft px-3 text-xs font-semibold text-[#991B1B] hover:opacity-90 dark:border-[#991B1B] dark:text-[#FCA5A5] sm:h-9"
            @click="confirmDeleteFace = true"
          >
            <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
            Hapus Data Wajah
          </button>
        </div>

        <div
          v-if="confirmDeleteFace"
          class="space-y-2 rounded-md border border-danger/40 bg-danger-soft p-3 text-xs"
        >
          <p class="font-semibold text-text-primary">Hapus data wajah terdaftar sekarang?</p>
          <p class="text-text-secondary">
            Anda harus mendaftar ulang sebelum dapat absensi dengan scan wajah.
          </p>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              :disabled="deleteFaceMut.isPending.value"
              class="inline-flex h-11 items-center justify-center rounded-md bg-danger px-3 font-semibold text-white hover:opacity-90 disabled:opacity-50 sm:h-8"
              @click="deleteFaceMut.mutate()"
            >
              {{ deleteFaceMut.isPending.value ? 'Menghapus...' : 'Ya, Hapus' }}
            </button>
            <button
              type="button"
              :disabled="deleteFaceMut.isPending.value"
              class="inline-flex h-11 items-center justify-center rounded-md border border-border-strong bg-surface px-3 font-semibold text-text-primary hover:bg-surface-subtle sm:h-8"
              @click="confirmDeleteFace = false"
            >
              Batal
            </button>
          </div>
        </div>
      </div>
    </section>

    <div
      role="tablist"
      aria-label="Submodul absensi"
      class="flex flex-wrap gap-1 border-b border-border pb-2"
    >
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'records'"
        :class="[
          'min-h-11 rounded-md px-3 py-1.5 text-xs font-semibold sm:min-h-0',
          tab === 'records'
            ? 'bg-accent text-on-accent'
            : 'bg-surface-subtle text-text-primary hover:bg-surface',
        ]"
        @click="tab = 'records'"
      >
        Riwayat Presensi
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'offices'"
        :class="[
          'min-h-11 rounded-md px-3 py-1.5 text-xs font-semibold sm:min-h-0',
          tab === 'offices'
            ? 'bg-accent text-on-accent'
            : 'bg-surface-subtle text-text-primary hover:bg-surface',
        ]"
        @click="tab = 'offices'"
      >
        Lokasi Geofence Kantor
      </button>
    </div>

    <template v-if="tab === 'records'">
      <TableSkeleton
        v-if="recordsQuery.isLoading.value"
        :columns="6"
        :rows="6"
        label="Memuat riwayat kehadiran..."
      />
      <ErrorState
        v-else-if="recordsQuery.isError.value"
        :message="(recordsQuery.error.value as Error).message"
        @retry="() => void recordsQuery.refetch()"
      />
      <DataTable
        v-else
        :data="filteredRecords"
        :columns="columns"
        search-placeholder="Cari nama karyawan atau tanggal..."
        filter-label="Status"
        :filter-value="statusFilter"
        :filter-options="RECORD_FILTER_OPTIONS"
        :export-config="recordExportConfig"
        @filter-change="(val) => (statusFilter = val as RecordStatusFilter)"
      >
        <template #empty>
          <EmptyState
            title="Belum ada catatan kehadiran"
            description="Lakukan clock-in dari panel di atas atau aplikasi Android MyEkalliptus untuk mencatat kehadiran harian."
          />
        </template>
      </DataTable>
    </template>

    <div v-else-if="tab === 'offices'" class="space-y-3">
      <div v-if="isHrOrOwner" class="flex justify-end">
        <button
          type="button"
          class="inline-flex h-11 items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
          @click="openCreateOffice"
        >
          <Plus class="h-3.5 w-3.5" aria-hidden="true" />
          Tambah Lokasi Kantor
        </button>
      </div>

      <TableSkeleton
        v-if="officesQuery.isLoading.value"
        :columns="3"
        :rows="4"
        :show-toolbar="false"
        label="Memuat daftar lokasi kantor..."
      />
      <ErrorState
        v-else-if="officesQuery.isError.value"
        :message="(officesQuery.error.value as Error).message"
        @retry="() => void officesQuery.refetch()"
      />
      <EmptyState
        v-else-if="offices.length === 0"
        title="Belum ada lokasi kantor terdaftar"
        description="Tambahkan titik geofence kantor agar karyawan dapat melakukan absensi masuk dan pulang."
        :action-label="isHrOrOwner ? 'Tambah Lokasi Kantor' : undefined"
        @action="openCreateOffice"
      />
      <div v-else class="grid grid-cols-1 gap-3 md:grid-cols-2">
        <div
          v-for="o in offices"
          :key="o.id"
          class="space-y-2 rounded-lg border border-border bg-surface p-4"
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h4 class="flex items-center gap-1.5 font-semibold text-text-primary">
              <MapPin class="h-4 w-4 text-accent" aria-hidden="true" />
              <span>{{ o.name }}</span>
            </h4>
            <StatusBadge tone="accent" :label="`Radius ${o.radius_meters}m`" />
          </div>
          <p class="text-xs text-text-secondary tabular-nums">
            Koordinat: {{ o.latitude }}, {{ o.longitude }}
          </p>
          <p class="text-xs text-text-secondary">
            Jam Kerja: {{ o.work_start_time }} - {{ o.work_end_time }} WIB
          </p>
          <div v-if="isOwner" class="pt-1">
            <button
              type="button"
              class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:h-8"
              @click="openEditOffice(o)"
            >
              <Pencil class="h-3.5 w-3.5" aria-hidden="true" />
              Ubah Posisi (Maps)
            </button>
          </div>
        </div>
      </div>
    </div>

    <SlideOver
      :open="leaveDrawerOpen"
      title="Ajukan Cuti atau Izin Sakit"
      @close="leaveDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitLeaveRequest">
        <p
          v-if="leaveFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ leaveFormError }}
        </p>
        <div class="space-y-1">
          <label for="lv-date" class="block text-xs font-semibold">Tanggal</label>
          <input
            id="lv-date"
            v-model="leaveDate"
            type="date"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="space-y-1">
          <label for="lv-status" class="block text-xs font-semibold">Jenis Izin</label>
          <select
            id="lv-status"
            v-model="leaveStatus"
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm sm:h-9"
          >
            <option value="leave">Cuti / Izin Pribadi</option>
            <option value="sick">Izin Sakit</option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="lv-note" class="block text-xs font-semibold">Alasan / Keterangan</label>
          <textarea
            id="lv-note"
            v-model="leaveNote"
            rows="3"
            required
            minlength="3"
            class="w-full rounded-md border border-border-strong bg-surface p-2.5 text-sm"
          />
        </div>
        <button
          type="submit"
          :disabled="leaveMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{ leaveMut.isPending.value ? 'Mengirim...' : 'Kirim Pengajuan' }}
        </button>
      </form>
    </SlideOver>

    <SlideOver
      :open="officeModalMode !== 'closed'"
      :title="
        officeModalMode === 'edit'
          ? 'Ubah Lokasi Geofence Kantor (Maps)'
          : 'Tambah Lokasi Geofence Kantor'
      "
      @close="officeModalMode = 'closed'"
    >
      <form class="space-y-4" @submit.prevent="submitOfficeForm">
        <p
          v-if="officeFormError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ officeFormError }}
        </p>
        <OfficeMapPicker
          :latitude="officeMapLat"
          :longitude="officeMapLng"
          :radius-meters="officeMapRadius"
          @pick="handleOfficeMapPick"
        />
        <button
          type="button"
          class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:h-8"
          @click="captureOfficeBrowserGps"
        >
          <Crosshair class="h-3.5 w-3.5" aria-hidden="true" />
          Pakai GPS Browser
        </button>
        <div class="space-y-1">
          <label for="off-name" class="block text-xs font-semibold">Nama Kantor</label>
          <input
            id="off-name"
            v-model="offName"
            required
            class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm sm:h-9"
          />
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1">
            <label for="off-lat" class="block text-xs font-semibold">Latitude</label>
            <input
              id="off-lat"
              v-model="offLat"
              type="number"
              step="any"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="off-lng" class="block text-xs font-semibold">Longitude</label>
            <input
              id="off-lng"
              v-model="offLng"
              type="number"
              step="any"
              required
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm tabular-nums sm:h-9"
            />
          </div>
        </div>
        <div class="grid grid-cols-1 gap-2 sm:grid-cols-3">
          <div class="space-y-1">
            <label for="off-rad" class="block text-xs font-semibold">Radius (m)</label>
            <input
              id="off-rad"
              v-model="offRadius"
              type="number"
              min="20"
              max="5000"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2 text-sm tabular-nums sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="off-start" class="block text-xs font-semibold">Masuk</label>
            <input
              id="off-start"
              v-model="offStart"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2 text-sm tabular-nums sm:h-9"
            />
          </div>
          <div class="space-y-1">
            <label for="off-end" class="block text-xs font-semibold">Pulang</label>
            <input
              id="off-end"
              v-model="offEnd"
              class="h-11 w-full rounded-md border border-border-strong bg-surface px-2 text-sm tabular-nums sm:h-9"
            />
          </div>
        </div>
        <button
          type="submit"
          :disabled="createOfficeMut.isPending.value || updateOfficeMut.isPending.value"
          class="h-11 w-full rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-10"
        >
          {{
            createOfficeMut.isPending.value || updateOfficeMut.isPending.value
              ? 'Menyimpan...'
              : officeModalMode === 'edit'
                ? 'Simpan Perubahan Lokasi'
                : 'Simpan Kantor'
          }}
        </button>
      </form>
    </SlideOver>

    <FaceVerificationModal
      :open="verifyModalMode !== 'closed'"
      :mode="verifyModalMode === 'closed' ? 'clock_in' : verifyModalMode"
      :employee-name="me.employee.full_name"
      :face-status="faceStatusQuery.data.value"
      :face-status-loading="
        faceStatusQuery.isLoading.value ||
        (faceStatusQuery.isFetching.value && !faceStatusQuery.data.value)
      "
      :replace="verifyModalReplace"
      :allow-qr-fallback="verifyModalMode !== 'enroll'"
      :busy="Boolean(busyStage) || clockInMut.isPending.value || clockOutMut.isPending.value"
      :busy-text="busyStage"
      :external-error="verifyModalError"
      :on-verified-face="handleVerifiedFaceSubmit"
      :on-submit-qr="handleModalQrSubmit"
      :on-retry-face-status="handleRetryFaceStatus"
      @close="closeVerifyModal"
      @enrolled="handleFaceEnrolled"
    />
  </div>
</template>
