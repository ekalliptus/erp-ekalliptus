<script setup lang="ts">
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import {
  AlertTriangle,
  ArrowRight,
  BadgeCheck,
  Banknote,
  Building2,
  Camera,
  CheckCircle2,
  Clock,
  Download,
  Eye,
  EyeOff,
  FileSpreadsheet,
  History,
  KeyRound,
  MapPin,
  RefreshCw,
  ScanFace,
  ShieldCheck,
  Trash2,
  UserCheck,
  Users,
  Wallet,
  Warehouse,
} from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import { RouterLink } from 'vue-router';
import {
  AppChangelogModal,
  AppUpdateModal,
  DownloadAppButton,
} from '../components/AppVersionWidgets.ts';
import FaceVerificationModal from '../components/FaceVerificationModal.vue';
import ResetAllDataControl from '../components/ResetAllDataControl.vue';
import { ModulePageSkeleton } from '../components/Skeleton.ts';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  erpApi,
  uploadFileViaPresign,
  type AppVersionCheckResponse,
  type MeResponse,
  type ProfileSummaryResponse,
  type SystemResetResultResponse,
} from '../lib/api.ts';
import {
  applyWebUpdate,
  WEB_APP_BUILD_NUMBER,
  WEB_APP_VERSION,
} from '../lib/appVersion.ts';
import { updateUserPassword } from '../lib/auth.ts';
import {
  formatDateId,
  formatDateTimeId,
  formatPlatformLabel,
  formatRupiah,
} from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

const MODULE_LABELS: Array<{
  key: 'finance' | 'inventory' | 'attendance' | 'payroll' | 'rbac' | 'audit';
  label: string;
}> = [
  { key: 'finance', label: 'Keuangan' },
  { key: 'inventory', label: 'Inventaris' },
  { key: 'attendance', label: 'Absensi' },
  { key: 'payroll', label: 'Payroll' },
  { key: 'rbac', label: 'RBAC & Tim' },
  { key: 'audit', label: 'Audit Trail' },
];

const ACTION_LABELS: Array<{
  key: 'view' | 'create' | 'update' | 'delete' | 'approve' | 'export';
  label: string;
}> = [
  { key: 'view', label: 'Lihat' },
  { key: 'create', label: 'Tambah' },
  { key: 'update', label: 'Ubah' },
  { key: 'delete', label: 'Hapus' },
  { key: 'approve', label: 'Setujui' },
  { key: 'export', label: 'Ekspor' },
];

const ROLE_SUBTITLES: Record<string, string> = {
  owner: 'Kendali Eksekutif & Tata Kelola',
  finance: 'Otorisasi Kas & Pelaporan',
  warehouse: 'Operasional Gudang & Logistik',
  hr: 'SDM, Kehadiran & Payroll',
  staff: 'Kartu Kerja & Kehadiran Pribadi',
};

function initialsForName(name: string): string {
  const cleaned = name.replace(/[^a-zA-Z0-9\s]/g, ' ').trim();
  const parts = cleaned.split(/\s+/).filter(Boolean);
  if (parts.length === 0) return 'EK';
  if (parts.length === 1) return parts[0]!.slice(0, 2).toUpperCase();
  return `${parts[0]![0]}${parts[1]![0]}`.toUpperCase();
}

function getHeroMetrics(data: ProfileSummaryResponse): Array<{ label: string; value: string }> {
  const ws = data.role_workspace;
  if (ws.kind === 'owner') {
    const m = ws.executive_metrics;
    const approvals = m.pending_finance_tx + m.pending_attendance_approvals + m.draft_payroll_runs;
    return [
      { label: 'Total Kas', value: formatRupiah(m.total_cash_balance) },
      { label: 'Tim Aktif', value: `${m.active_employees_count} org` },
      { label: 'Approval', value: `${approvals} item` },
    ];
  }
  if (ws.kind === 'finance') {
    const m = ws.finance_metrics;
    return [
      { label: 'Total Kas', value: formatRupiah(m.total_cash_balance) },
      { label: 'Tx Pending', value: `${m.pending_transactions_count}` },
      { label: 'Payroll Siap', value: `${m.approved_payroll_to_pay} run` },
    ];
  }
  if (ws.kind === 'warehouse') {
    const m = ws.warehouse_metrics;
    return [
      { label: 'SKU Aktif', value: `${m.active_items_count} item` },
      { label: 'Stok Kritis', value: `${m.low_stock_alerts} item` },
      { label: 'PO Aktif', value: `${m.open_purchase_orders}` },
    ];
  }
  if (ws.kind === 'hr') {
    const m = ws.hr_metrics;
    return [
      { label: 'Tim Aktif', value: `${m.active_employees_count} org` },
      { label: 'Hadir Hari Ini', value: `${m.present_today_count} org` },
      { label: 'Izin Pending', value: `${m.pending_attendance_approvals}` },
    ];
  }
  return [
    {
      label: `Hadir ${data.personal_attendance.days_window}h`,
      value: `${data.personal_attendance.present_days} hr`,
    },
    { label: 'Terlambat', value: `${data.personal_attendance.late_days} hr` },
    { label: 'Lembur', value: `${data.personal_attendance.total_overtime_minutes} mnt` },
  ];
}

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? null : useCurrentMe();
const me = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const fileInputRef = ref<HTMLInputElement | null>(null);
const nameId = useId();
const usernameId = useId();
const phoneId = useId();
const newPasswordId = useId();
const confirmPasswordId = useId();

const summaryQuery = useQuery({
  queryKey: ['profile-summary'],
  queryFn: erpApi.profile.summary,
});

const versionQuery = useQuery({
  queryKey: ['app', 'version', 'web'],
  queryFn: () => erpApi.app.checkVersion('web', WEB_APP_VERSION, WEB_APP_BUILD_NUMBER),
  staleTime: 5 * 60_000,
  retry: false,
});

const fullName = ref(me.value.employee.full_name);
const username = ref(me.value.employee.username ?? '');
const phone = ref(me.value.employee.phone ?? '');
const showSalary = ref(false);
const formMsg = ref<{ kind: 'ok' | 'err'; text: string } | null>(null);
const changelogOpen = ref(false);
const manualUpdateResult = ref<AppVersionCheckResponse | null>(null);
const checkingUpdate = ref(false);
const versionFeedback = ref<string | null>(null);
const faceModalOpen = ref(false);
const confirmDeleteFace = ref(false);
const faceMsg = ref<{ kind: 'ok' | 'err'; text: string } | null>(null);
const resetMsg = ref<string | null>(null);
const newPassword = ref('');
const confirmPassword = ref('');
const passwordPending = ref(false);
const passwordMsg = ref<{ kind: 'ok' | 'err'; text: string } | null>(null);

watch(
  () => summaryQuery.data.value,
  (summary) => {
    const emp = summary?.employee;
    if (!emp) return;
    fullName.value = emp.full_name;
    username.value = emp.username ?? '';
    phone.value = emp.phone ?? '';
  },
  { immediate: true },
);

const updateMut = useMutation({
  mutationFn: erpApi.profile.updateProfile,
  onSuccess: async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
      queryClient.invalidateQueries({ queryKey: ['me'] }),
    ]);
    formMsg.value = { kind: 'ok', text: 'Profil akun berhasil disimpan.' };
  },
  onError: (err) => {
    formMsg.value = {
      kind: 'err',
      text: err instanceof Error ? err.message : 'Gagal menyimpan profil.',
    };
  },
});

const avatarMut = useMutation({
  mutationFn: async (file: File) => {
    const objectKey = await uploadFileViaPresign('avatar', file);
    return erpApi.profile.updateProfile({ avatar_object_key: objectKey });
  },
  onSuccess: async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
      queryClient.invalidateQueries({ queryKey: ['me'] }),
    ]);
    formMsg.value = { kind: 'ok', text: 'Foto profil diperbarui.' };
  },
  onError: (err) => {
    formMsg.value = {
      kind: 'err',
      text: err instanceof Error ? err.message : 'Gagal mengunggah foto profil.',
    };
  },
});

const removeAvatarMut = useMutation({
  mutationFn: () => erpApi.profile.updateProfile({ avatar_object_key: null }),
  onSuccess: async () => {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
      queryClient.invalidateQueries({ queryKey: ['me'] }),
    ]);
    formMsg.value = { kind: 'ok', text: 'Foto profil dihapus.' };
  },
});

const deleteFaceMut = useMutation({
  mutationFn: () => erpApi.attendance.deleteMyFace(),
  onSuccess: async () => {
    confirmDeleteFace.value = false;
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
      queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] }),
    ]);
    faceMsg.value = { kind: 'ok', text: 'Data wajah terdaftar telah dihapus.' };
  },
  onError: (err) => {
    confirmDeleteFace.value = false;
    faceMsg.value = {
      kind: 'err',
      text: err instanceof Error ? err.message : 'Gagal menghapus data wajah.',
    };
  },
});

const data = computed(() => summaryQuery.data.value ?? null);
const emp = computed(() => data.value?.employee ?? null);
const ws = computed(() => data.value?.role_workspace ?? null);
const heroMetrics = computed(() => (data.value ? getHeroMetrics(data.value) : []));
const roleSubtitle = computed(() =>
  data.value ? (ROLE_SUBTITLES[data.value.role.code] ?? 'Anggota Tim Ekalliptus') : '',
);
const summaryErrorMessage = computed(() =>
  summaryQuery.error.value instanceof Error
    ? summaryQuery.error.value.message
    : 'Gagal memuat ringkasan profil.',
);

const face = computed(
  () =>
    data.value?.face_enrollment ?? {
      enrolled: false,
      enrolled_at: null,
      models: [],
      has_reference_photo: false,
      reference_photo_url: null,
      sample_count: 0,
      poses: [],
      is_multi_pose: false,
    },
);

const facePlatformLabels = computed(() =>
  face.value.models.map((m) => (m === 'mobile_facenet_192d' ? 'Android' : 'Web')),
);

const rbacModules = computed(() => {
  const perms = data.value?.permissions ?? [];
  return MODULE_LABELS.map((mod) => ({
    key: mod.key,
    label: mod.label,
    granted: ACTION_LABELS.filter((act) => perms.includes(`${mod.key}:${act.key}`)),
  }));
});

async function handleChangePassword() {
  passwordMsg.value = null;
  if (newPassword.value.length < 8) {
    passwordMsg.value = { kind: 'err', text: 'Kata sandi baru minimal 8 karakter.' };
    return;
  }
  if (newPassword.value !== confirmPassword.value) {
    passwordMsg.value = { kind: 'err', text: 'Konfirmasi kata sandi tidak cocok.' };
    return;
  }
  passwordPending.value = true;
  try {
    const { error } = await updateUserPassword(newPassword.value);
    if (error) {
      passwordMsg.value = { kind: 'err', text: error };
      return;
    }
    newPassword.value = '';
    confirmPassword.value = '';
    passwordMsg.value = { kind: 'ok', text: 'Kata sandi akun berhasil diperbarui.' };
  } finally {
    passwordPending.value = false;
  }
}

async function handleManualCheckUpdate() {
  if (checkingUpdate.value) return;
  checkingUpdate.value = true;
  versionFeedback.value = null;
  try {
    const fresh = await erpApi.app.checkVersion('web', WEB_APP_VERSION, WEB_APP_BUILD_NUMBER);
    queryClient.setQueryData(['app', 'version', 'web'], fresh);
    if (fresh.has_update && fresh.latest) {
      changelogOpen.value = false;
      manualUpdateResult.value = fresh;
    } else {
      versionFeedback.value = `Aplikasi sudah menggunakan versi terbaru (v${fresh.current_version}).`;
    }
  } catch (err) {
    versionFeedback.value = err instanceof Error ? err.message : 'Gagal memeriksa pembaruan.';
  } finally {
    checkingUpdate.value = false;
  }
}

function handleSaveProfile() {
  formMsg.value = null;
  const trimmedName = fullName.value.trim();
  const trimmedUsername = username.value.trim().toLowerCase();
  const trimmedPhone = phone.value.trim();

  if (trimmedName.length < 2) {
    formMsg.value = { kind: 'err', text: 'Nama lengkap minimal 2 karakter.' };
    return;
  }
  if (trimmedUsername && !/^[a-z0-9_.]{3,24}$/.test(trimmedUsername)) {
    formMsg.value = {
      kind: 'err',
      text: 'Username harus 3-24 karakter: huruf kecil, angka, titik, atau garis bawah.',
    };
    return;
  }

  updateMut.mutate({
    full_name: trimmedName,
    username: trimmedUsername || null,
    phone: trimmedPhone || null,
  });
}

function handleAvatarFile(e: Event) {
  const input = e.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  if (!file.type.startsWith('image/')) {
    formMsg.value = { kind: 'err', text: 'Pilih file gambar PNG, JPG, atau WEBP.' };
    return;
  }
  avatarMut.mutate(file);
}

async function handleOpenSlipPdf(itemId: string) {
  try {
    const res = await erpApi.payroll.slipUrl(itemId);
    if (res.download_url) {
      window.open(res.download_url, '_blank', 'noopener,noreferrer');
    }
  } catch (err) {
    formMsg.value = {
      kind: 'err',
      text: err instanceof Error ? err.message : 'Gagal membuka slip gaji PDF.',
    };
  }
}

function handleResetCompleted(res: SystemResetResultResponse) {
  resetMsg.value = `Reset data operasional selesai: ${res.total_deleted} baris transaksi dihapus, ${res.accounts_zeroed} akun kas dikembalikan ke Rp 0, dan ${res.storage_objects_deleted} file lampiran dibersihkan.`;
}

function handleFaceEnrolled() {
  faceMsg.value = {
    kind: 'ok',
    text: data.value?.face_enrollment?.enrolled
      ? 'Data wajah berhasil diperbarui.'
      : 'Data wajah berhasil didaftarkan.',
  };
  void Promise.all([
    queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
    queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] }),
  ]);
}
</script>

<template>
  <ModulePageSkeleton
    v-if="summaryQuery.isLoading.value"
    variant="profile"
    label="Memuat profil & ruang kerja role..."
  />

  <ErrorState
    v-else-if="summaryQuery.isError.value || !data || !emp || !ws"
    :message="summaryErrorMessage"
    @retry="() => void summaryQuery.refetch()"
  />

  <div v-else class="space-y-6">
    <section
      class="rounded-xl border border-accent/30 bg-gradient-to-br from-[#0F766E] to-[#0B4F4A] p-5 text-white dark:from-[#0F2F2B] dark:to-[#064E3B] sm:p-6"
    >
      <div class="flex flex-col gap-5 lg:flex-row lg:items-center lg:justify-between">
        <div class="flex flex-wrap items-center gap-4">
          <div class="relative">
            <img
              v-if="emp.avatar_url"
              :src="emp.avatar_url"
              :alt="`Foto profil ${emp.full_name}`"
              width="72"
              height="72"
              class="h-[72px] w-[72px] rounded-full border-2 border-[#34D399]/60 object-cover"
            />
            <div
              v-else
              class="flex h-[72px] w-[72px] items-center justify-center rounded-full border-2 border-[#34D399]/60 bg-[#042F2E] font-display text-xl font-bold text-white"
            >
              {{ initialsForName(emp.full_name) }}
            </div>
            <input
              ref="fileInputRef"
              type="file"
              accept="image/png,image/jpeg,image/webp"
              class="sr-only"
              @change="handleAvatarFile"
            />
            <button
              type="button"
              aria-label="Unggah foto profil baru"
              :disabled="avatarMut.isPending.value"
              class="absolute -bottom-1 -right-1 inline-flex h-8 w-8 items-center justify-center rounded-full border border-border bg-white text-[#0B4F4A] shadow-sm hover:bg-[#EFF2EE] disabled:opacity-60"
              @click="fileInputRef?.click()"
            >
              <Camera class="h-4 w-4" aria-hidden="true" />
            </button>
          </div>

          <div class="min-w-0 space-y-1.5">
            <div class="flex flex-wrap items-center gap-2">
              <h2 class="font-display text-xl font-bold text-white sm:text-2xl">
                {{ emp.full_name }}
              </h2>
              <span
                class="inline-flex items-center gap-1 rounded-full border border-[#34D399]/50 bg-[#042F2E]/70 px-2.5 py-0.5 text-xs font-semibold text-white"
              >
                <BadgeCheck class="h-3.5 w-3.5 text-[#34D399]" aria-hidden="true" />
                {{ data.role.name }}
              </span>
            </div>
            <p class="text-sm font-medium text-[#CCFBF1]">{{ roleSubtitle }}</p>
            <div class="flex flex-wrap items-center gap-2 text-xs text-[#CCFBF1]">
              <span class="font-mono font-semibold text-white">{{ emp.employee_code }}</span>
              <span>·</span>
              <span>{{ emp.username ? `@${emp.username}` : 'Username belum diatur' }}</span>
              <span>·</span>
              <span class="break-all">{{ emp.email }}</span>
              <button
                v-if="emp.avatar_object_key"
                type="button"
                :disabled="removeAvatarMut.isPending.value"
                class="inline-flex items-center gap-1 rounded px-2 py-0.5 text-xs font-medium text-[#FECACA] hover:bg-black/20"
                @click="removeAvatarMut.mutate()"
              >
                <Trash2 class="h-3 w-3" aria-hidden="true" />
                Hapus Foto
              </button>
            </div>
          </div>
        </div>

        <div
          class="grid grid-cols-3 gap-3 rounded-lg border border-white/15 bg-[#042F2E]/45 p-3 lg:min-w-[340px]"
        >
          <div v-for="metric in heroMetrics" :key="metric.label" class="min-w-0">
            <p class="truncate text-[11px] font-medium text-[#CCFBF1]">{{ metric.label }}</p>
            <p class="mt-1 truncate font-mono text-sm font-bold text-white tabular-nums sm:text-base">
              {{ metric.value }}
            </p>
          </div>
        </div>
      </div>
    </section>

    <section class="space-y-4" :aria-label="`Ruang kerja role ${data.role.name}`">
      <div v-if="ws.kind === 'owner'" class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="font-display text-base font-bold text-text-primary">
            Pusat Kontrol Owner &amp; Tata Kelola Organisasi
          </h3>
          <div class="flex flex-wrap gap-2">
            <RouterLink
              to="/attendance"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-0"
            >
              <MapPin class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              Ubah Lokasi Kantor (Maps)
            </RouterLink>
            <RouterLink
              to="/rbac"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
            >
              <ShieldCheck class="h-3.5 w-3.5" aria-hidden="true" />
              Kelola Tim &amp; RBAC
            </RouterLink>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Transaksi Kas Pending</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.executive_metrics.pending_finance_tx }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Akun Belum Klaim</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.executive_metrics.unclaimed_employees_count }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Kantor &amp; Gudang</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.executive_metrics.office_locations_count }} /
              {{ ws.executive_metrics.warehouses_count }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Aktivitas Audit 24 Jam</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.executive_metrics.audit_events_24h }}
            </p>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
            <h4 class="font-display text-sm font-bold text-text-primary">
              Distribusi Karyawan per Role
            </h4>
            <div class="flex flex-wrap gap-2">
              <span
                v-for="r in ws.role_distribution"
                :key="r.role_code"
                class="inline-flex items-center gap-2 rounded-full border border-border bg-surface-subtle px-3 py-1 text-xs font-semibold text-text-primary"
              >
                <span>{{ r.role_name }}</span>
                <span class="font-mono text-accent tabular-nums">{{ r.employee_count }}</span>
              </span>
            </div>
          </div>

          <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
            <div class="flex items-center justify-between gap-2">
              <h4 class="font-display text-sm font-bold text-text-primary">
                Titik Geofence Kantor
              </h4>
              <RouterLink
                to="/attendance"
                class="inline-flex items-center gap-1 text-xs font-semibold text-accent hover:underline"
              >
                Buka Peta <ArrowRight class="h-3.5 w-3.5" aria-hidden="true" />
              </RouterLink>
            </div>
            <p v-if="ws.offices.length === 0" class="text-xs text-text-secondary">
              Belum ada lokasi kantor.
            </p>
            <ul v-else class="space-y-2">
              <li
                v-for="off in ws.offices"
                :key="off.id"
                class="flex items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
              >
                <span class="font-semibold text-text-primary">{{ off.name }}</span>
                <span class="font-mono text-text-secondary tabular-nums">
                  {{ off.work_start_time }}-{{ off.work_end_time }} · {{ off.radius_meters }} m
                </span>
              </li>
            </ul>
          </div>
        </div>

        <div
          v-if="resetMsg"
          role="status"
          data-testid="owner-reset-status"
          class="flex items-center gap-2 rounded-md border border-[#BBF7D0] bg-success-soft px-3.5 py-2.5 text-xs font-medium text-[#14532D] dark:border-[#14532D] dark:text-[#86EFAC]"
        >
          <CheckCircle2 class="h-4 w-4 shrink-0" aria-hidden="true" />
          <span>{{ resetMsg }}</span>
        </div>

        <ResetAllDataControl
          :me="me"
          variant="card"
          @completed="handleResetCompleted"
        />
      </div>

      <div v-if="ws.kind === 'finance'" class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="font-display text-base font-bold text-text-primary">
            Likuiditas, Kewajiban &amp; Rekening Aktif
          </h3>
          <div class="flex flex-wrap gap-2">
            <RouterLink
              to="/finance"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
            >
              <Wallet class="h-3.5 w-3.5" aria-hidden="true" />
              Buka Modul Keuangan
            </RouterLink>
            <RouterLink
              to="/payroll"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-0"
            >
              <Banknote class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              Cairkan Payroll
            </RouterLink>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Kas Masuk (30 Hari)</p>
            <p class="mt-1 font-mono text-lg font-bold text-success tabular-nums">
              {{ formatRupiah(ws.finance_metrics.month_income) }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Kas Keluar (30 Hari)</p>
            <p class="mt-1 font-mono text-lg font-bold text-danger tabular-nums">
              {{ formatRupiah(ws.finance_metrics.month_expense) }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Piutang Terbuka</p>
            <p class="mt-1 font-mono text-lg font-bold text-text-primary tabular-nums">
              {{ formatRupiah(ws.finance_metrics.open_receivable_total) }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Hutang Terbuka</p>
            <p class="mt-1 font-mono text-lg font-bold text-text-primary tabular-nums">
              {{ formatRupiah(ws.finance_metrics.open_payable_total) }}
            </p>
          </div>
        </div>

        <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
          <h4 class="font-display text-sm font-bold text-text-primary">
            Saldo Rekening Kas &amp; Bank ({{ ws.finance_metrics.active_accounts_count }})
          </h4>
          <EmptyState
            v-if="ws.accounts_preview.length === 0"
            title="Belum ada rekening kas"
            description="Buat rekening kas atau bank dari halaman Keuangan."
          />
          <div v-else class="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-4">
            <div
              v-for="acc in ws.accounts_preview"
              :key="acc.id"
              class="rounded-md border border-border bg-surface-subtle p-3"
            >
              <p class="text-xs font-semibold text-text-primary">{{ acc.name }}</p>
              <p class="text-[11px] uppercase text-text-secondary">{{ acc.type }}</p>
              <p class="mt-2 font-mono text-sm font-bold text-text-primary tabular-nums">
                {{ formatRupiah(acc.balance) }}
              </p>
            </div>
          </div>
        </div>
      </div>

      <div v-if="ws.kind === 'warehouse'" class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="font-display text-base font-bold text-text-primary">
            Operasional Gudang &amp; Prioritas Restock
          </h3>
          <RouterLink
            to="/inventory"
            class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
          >
            <Warehouse class="h-3.5 w-3.5" aria-hidden="true" />
            Kelola Stok &amp; PO
          </RouterLink>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Gudang Terdaftar</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.warehouse_metrics.warehouses_count }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">SKU Katalog Aktif</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.warehouse_metrics.active_items_count }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">PO Berjalan</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.warehouse_metrics.open_purchase_orders }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Mutasi Saya (30h)</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.warehouse_metrics.my_movements_30d }}
            </p>
          </div>
        </div>

        <div class="space-y-3 rounded-lg border border-border bg-surface p-4">
          <h4 class="font-display text-sm font-bold text-text-primary">
            Item Menyentuh Batas Minimum
          </h4>
          <p v-if="ws.low_stock_preview.length === 0" class="text-xs text-text-secondary">
            Semua stok gudang aman di atas batas minimum.
          </p>
          <div v-else class="space-y-2">
            <div
              v-for="item in ws.low_stock_preview"
              :key="`${item.item_id}-${item.warehouse_name}`"
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
            >
              <div class="flex items-center gap-2">
                <AlertTriangle class="h-4 w-4 text-warning" aria-hidden="true" />
                <span class="font-semibold text-text-primary">
                  {{ item.name }} ({{ item.sku }})
                </span>
                <span class="text-text-secondary">{{ item.warehouse_name }}</span>
              </div>
              <StatusBadge
                tone="warning"
                :label="`Sisa ${item.qty} / Min ${item.min_stock} ${item.unit}`"
              />
            </div>
          </div>
        </div>
      </div>

      <div v-if="ws.kind === 'hr'" class="space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <h3 class="font-display text-base font-bold text-text-primary">
            SDM, Verifikasi Kehadiran &amp; Aktivasi Karyawan
          </h3>
          <div class="flex flex-wrap gap-2">
            <RouterLink
              to="/attendance"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
            >
              <UserCheck class="h-3.5 w-3.5" aria-hidden="true" />
              Tinjau Izin &amp; Absensi
            </RouterLink>
            <RouterLink
              to="/rbac"
              class="inline-flex min-h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-0"
            >
              <Users class="h-3.5 w-3.5 text-accent" aria-hidden="true" />
              Direktori Karyawan
            </RouterLink>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Hadir Hari Ini</p>
            <p class="mt-1 font-mono text-xl font-bold text-success tabular-nums">
              {{ ws.hr_metrics.present_today_count }} org
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Izin Menunggu Approval</p>
            <p class="mt-1 font-mono text-xl font-bold text-warning tabular-nums">
              {{ ws.hr_metrics.pending_attendance_approvals }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Draft Payroll Run</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ ws.hr_metrics.draft_payroll_runs }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-4">
            <p class="text-xs text-text-secondary">Belum Aktivasi Akun</p>
            <p class="mt-1 font-mono text-xl font-bold text-info tabular-nums">
              {{ ws.hr_metrics.unclaimed_employees_count }}
            </p>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <div class="space-y-2.5 rounded-lg border border-border bg-surface p-4">
            <h4 class="font-display text-sm font-bold text-text-primary">
              Antrean Pengajuan Izin / Sakit
            </h4>
            <p v-if="ws.pending_leaves_preview.length === 0" class="text-xs text-text-secondary">
              Tidak ada pengajuan pending.
            </p>
            <template v-else>
              <div
                v-for="row in ws.pending_leaves_preview"
                :key="row.id"
                class="flex items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
              >
                <div class="min-w-0">
                  <p class="truncate font-semibold text-text-primary">
                    {{ row.employee_name }} ({{ row.employee_code }})
                  </p>
                  <p class="truncate text-text-secondary">
                    {{ formatDateId(row.attendance_date) }} · {{ row.note ?? 'Pengajuan izin' }}
                  </p>
                </div>
                <StatusBadge tone="warning" :label="row.status.toUpperCase()" />
              </div>
            </template>
          </div>

          <div class="space-y-2.5 rounded-lg border border-border bg-surface p-4">
            <h4 class="font-display text-sm font-bold text-text-primary">
              Karyawan Belum Aktivasi Akun
            </h4>
            <p
              v-if="ws.unclaimed_employees_preview.length === 0"
              class="text-xs text-text-secondary"
            >
              Semua karyawan aktif telah menautkan akun.
            </p>
            <template v-else>
              <div
                v-for="e in ws.unclaimed_employees_preview"
                :key="e.id"
                class="flex items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
              >
                <div class="min-w-0">
                  <p class="truncate font-semibold text-text-primary">
                    {{ e.full_name }} ({{ e.employee_code }})
                  </p>
                  <p class="truncate text-text-secondary">{{ e.email }}</p>
                </div>
                <StatusBadge tone="info" :label="e.role_name" />
              </div>
            </template>
          </div>
        </div>
      </div>

      <div v-if="ws.kind === 'staff'" class="space-y-3 rounded-lg border border-border bg-surface p-5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <Building2 class="h-4 w-4 text-accent" aria-hidden="true" />
            <h3 class="font-display text-base font-bold text-text-primary">
              Jadwal Shift &amp; Lokasi Kerja Terdaftar
            </h3>
          </div>
          <RouterLink
            to="/attendance"
            class="inline-flex min-h-11 items-center gap-1.5 rounded-md bg-accent px-3 py-1.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
          >
            <Clock class="h-3.5 w-3.5" aria-hidden="true" />
            Buka Halaman Absensi
          </RouterLink>
        </div>
        <p v-if="ws.offices.length === 0" class="text-xs text-text-secondary">
          Belum ada jadwal lokasi kantor.
        </p>
        <div v-else class="grid grid-cols-1 gap-2 sm:grid-cols-2">
          <div
            v-for="off in ws.offices"
            :key="off.id"
            class="flex items-center justify-between rounded-md border border-border bg-surface-subtle px-3 py-2.5 text-xs"
          >
            <div>
              <p class="font-semibold text-text-primary">{{ off.name }}</p>
              <p class="text-text-secondary">
                Jam kerja {{ off.work_start_time }} - {{ off.work_end_time }}
              </p>
            </div>
            <StatusBadge tone="accent" :label="`Radius ${off.radius_meters} m`" />
          </div>
        </div>
      </div>
    </section>

    <div class="grid grid-cols-1 gap-6 xl:grid-cols-12">
      <div class="min-w-0 space-y-6 xl:col-span-5">
        <section class="space-y-4 rounded-lg border border-border bg-surface p-5">
          <h3 class="font-display text-base font-bold text-text-primary">
            Identitas &amp; Kontak Akun
          </h3>
          <form class="space-y-3" @submit.prevent="handleSaveProfile">
            <div>
              <label :for="nameId" class="mb-1 block text-xs font-medium text-text-secondary">
                Nama Lengkap
              </label>
              <input
                :id="nameId"
                v-model="fullName"
                type="text"
                class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-sm text-text-primary"
              />
            </div>
            <div>
              <label :for="usernameId" class="mb-1 block text-xs font-medium text-text-secondary">
                Username Login (opsional)
              </label>
              <input
                :id="usernameId"
                v-model="username"
                type="text"
                placeholder="contoh: alul.studio"
                class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-sm text-text-primary"
              />
            </div>
            <div>
              <label :for="phoneId" class="mb-1 block text-xs font-medium text-text-secondary">
                Nomor Telepon
              </label>
              <input
                :id="phoneId"
                v-model="phone"
                type="tel"
                placeholder="08xxxxxxxxxx"
                class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-sm text-text-primary"
              />
            </div>

            <p
              v-if="formMsg"
              role="status"
              class="flex items-center gap-1.5 text-xs font-medium"
              :class="formMsg.kind === 'ok' ? 'text-success' : 'text-danger'"
            >
              <CheckCircle2 v-if="formMsg.kind === 'ok'" class="h-4 w-4 shrink-0" aria-hidden="true" />
              {{ formMsg.text }}
            </p>

            <button
              type="submit"
              :disabled="updateMut.isPending.value"
              class="inline-flex h-11 w-full items-center justify-center rounded-md bg-accent px-4 text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-60 sm:h-10"
            >
              {{ updateMut.isPending.value ? 'Menyimpan...' : 'Simpan Perubahan Profil' }}
            </button>
          </form>

          <div class="space-y-1 border-t border-border pt-3 text-xs text-text-secondary">
            <p>Bergabung sejak: {{ formatDateId(emp.created_at) }}</p>
            <p>
              Perangkat push aktif: {{ data.security.device_platforms.flutter }} Android ·
              {{ data.security.device_platforms.web }} Web
            </p>
          </div>
        </section>

        <section class="space-y-4 rounded-lg border border-border bg-surface p-5">
          <div class="flex items-center gap-2">
            <KeyRound class="h-4 w-4 text-accent" aria-hidden="true" />
            <h3 class="font-display text-base font-bold text-text-primary">
              Ubah Kata Sandi
            </h3>
          </div>
          <form class="space-y-3" @submit.prevent="() => void handleChangePassword()">
            <div>
              <label :for="newPasswordId" class="mb-1 block text-xs font-medium text-text-secondary">
                Kata Sandi Baru
              </label>
              <input
                :id="newPasswordId"
                v-model="newPassword"
                type="password"
                autocomplete="new-password"
                placeholder="Minimal 8 karakter"
                class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-sm text-text-primary"
              />
            </div>
            <div>
              <label :for="confirmPasswordId" class="mb-1 block text-xs font-medium text-text-secondary">
                Ulangi Kata Sandi Baru
              </label>
              <input
                :id="confirmPasswordId"
                v-model="confirmPassword"
                type="password"
                autocomplete="new-password"
                placeholder="Ketik ulang kata sandi baru"
                class="w-full rounded-md border border-border bg-canvas px-3 py-2 text-sm text-text-primary"
              />
            </div>

            <p
              v-if="passwordMsg"
              role="status"
              class="flex items-center gap-1.5 text-xs font-medium"
              :class="passwordMsg.kind === 'ok' ? 'text-success' : 'text-danger'"
            >
              <CheckCircle2 v-if="passwordMsg.kind === 'ok'" class="h-4 w-4 shrink-0" aria-hidden="true" />
              {{ passwordMsg.text }}
            </p>

            <button
              type="submit"
              :disabled="passwordPending"
              class="inline-flex h-11 w-full items-center justify-center rounded-md border border-border-strong bg-surface-subtle px-4 text-sm font-semibold text-text-primary hover:border-accent disabled:opacity-60 sm:h-10"
            >
              {{ passwordPending ? 'Memperbarui...' : 'Perbarui Kata Sandi' }}
            </button>
          </form>
        </section>

        <section class="space-y-3 rounded-lg border border-border bg-surface p-5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <ScanFace class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-base font-bold text-text-primary">
                Data Wajah (Absensi)
              </h3>
            </div>
            <StatusBadge
              :tone="!face.enrolled ? 'neutral' : face.is_multi_pose ? 'success' : 'warning'"
              :label="
                !face.enrolled
                  ? 'Belum Terdaftar'
                  : face.is_multi_pose
                    ? `Terdaftar · ${face.sample_count ?? 4} Sudut`
                    : 'Perlu Pembaruan'
              "
            />
          </div>

          <div class="flex items-center gap-3 rounded-md border border-border bg-surface-subtle p-3">
            <img
              v-if="face.reference_photo_url"
              :src="face.reference_photo_url"
              :alt="`Foto acuan wajah ${emp.full_name}`"
              width="52"
              height="52"
              class="h-[52px] w-[52px] shrink-0 rounded-md border border-border object-cover"
            />
            <div
              v-else
              class="flex h-[52px] w-[52px] shrink-0 items-center justify-center rounded-md border border-border bg-surface text-accent"
            >
              <ScanFace class="h-6 w-6" aria-hidden="true" />
            </div>
            <div class="min-w-0 text-xs">
              <p class="font-semibold text-text-primary">
                {{ face.enrolled ? 'Wajah Acuan Aktif' : 'Belum Ada Data Wajah' }}
              </p>
              <p class="mt-0.5 text-text-secondary">
                {{
                  face.enrolled
                    ? `Terdaftar ${face.enrolled_at ? formatDateTimeId(face.enrolled_at) : ''}${
                        facePlatformLabels.length > 0 ? ` · ${facePlatformLabels.join(', ')}` : ''
                      }`
                    : 'Daftarkan wajah 4 tahap untuk mengaktifkan absensi scan wajah.'
                }}
              </p>
            </div>
          </div>

          <p
            v-if="face.enrolled && !face.is_multi_pose"
            class="rounded-md border border-warning/40 bg-warning-soft px-3 py-2 text-xs text-text-primary"
          >
            Data wajah lama masih menggunakan 1 sampel. Disarankan perbarui dengan scan 4 sudut agar
            absensi lebih stabil.
          </p>

          <p
            v-if="faceMsg"
            role="status"
            class="flex items-center gap-1.5 text-xs font-medium"
            :class="faceMsg.kind === 'ok' ? 'text-success' : 'text-danger'"
          >
            <CheckCircle2 v-if="faceMsg.kind === 'ok'" class="h-4 w-4 shrink-0" aria-hidden="true" />
            {{ faceMsg.text }}
          </p>

          <div
            v-if="confirmDeleteFace"
            class="space-y-2 rounded-md border border-danger/40 bg-danger-soft p-3 text-xs"
          >
            <p class="font-semibold text-text-primary">
              Hapus data wajah terdaftar sekarang?
            </p>
            <p class="text-text-secondary">
              Anda harus mendaftar ulang sebelum dapat absensi dengan scan wajah.
            </p>
            <div class="flex items-center gap-2">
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

          <div v-else class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
              @click="
                faceMsg = null;
                faceModalOpen = true;
              "
            >
              <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
              {{ face.enrolled ? 'Perbarui Data Wajah' : 'Daftarkan Wajah (4 Tahap)' }}
            </button>
            <button
              v-if="face.enrolled"
              type="button"
              class="inline-flex h-11 items-center justify-center gap-1.5 rounded-md border border-[#FCA5A5] bg-surface px-3 text-xs font-semibold text-[#991B1B] hover:bg-danger-soft dark:border-[#7F1D1D] dark:text-[#FCA5A5] sm:h-9"
              @click="
                faceMsg = null;
                confirmDeleteFace = true;
              "
            >
              <Trash2 class="h-3.5 w-3.5" aria-hidden="true" />
              Hapus
            </button>
          </div>
        </section>

        <section class="space-y-3 rounded-lg border border-border bg-surface p-5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <History class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-base font-bold text-text-primary">
                Versi Aplikasi &amp; Pembaruan
              </h3>
            </div>
            <StatusBadge
              v-if="versionQuery.data.value?.has_update && versionQuery.data.value.latest"
              tone="warning"
              :label="`Update v${versionQuery.data.value.latest.version}`"
            />
            <StatusBadge v-else tone="success" label="Versi Terbaru" />
          </div>

          <div class="space-y-1 rounded-md border border-border bg-surface-subtle px-3 py-2.5 text-xs">
            <p class="font-mono font-bold text-text-primary">
              MyEkalliptus Web · v{{ WEB_APP_VERSION }} (Build {{ WEB_APP_BUILD_NUMBER }})
            </p>
            <p class="text-text-secondary">
              {{
                versionQuery.data.value?.has_update && versionQuery.data.value.latest
                  ? `Pembaruan v${versionQuery.data.value.latest.version} tersedia: ${versionQuery.data.value.latest.title}`
                  : 'Lihat riwayat pembaruan atau periksa rilis terbaru secara manual.'
              }}
            </p>
          </div>

          <p v-if="versionFeedback" role="status" class="text-xs font-medium text-accent">
            {{ versionFeedback }}
          </p>

          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9"
              @click="changelogOpen = true"
            >
              <History class="h-3.5 w-3.5" aria-hidden="true" />
              Lihat Changelog
            </button>
            <button
              type="button"
              :disabled="checkingUpdate"
              class="inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-9"
              @click="() => void handleManualCheckUpdate()"
            >
              <RefreshCw
                class="h-3.5 w-3.5"
                :class="{ 'animate-spin': checkingUpdate }"
                aria-hidden="true"
              />
              {{ checkingUpdate ? 'Memeriksa...' : 'Cek Update' }}
            </button>
          </div>

          <DownloadAppButton variant="card" class-name="w-full justify-center" />
        </section>

        <section class="space-y-4 rounded-lg border border-border bg-surface p-5">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <FileSpreadsheet class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-base font-bold text-text-primary">
                Kompensasi &amp; Slip Gaji Pribadi
              </h3>
            </div>
            <button
              type="button"
              :aria-label="showSalary ? 'Sembunyikan nominal gaji' : 'Tampilkan nominal gaji'"
              class="inline-flex min-h-11 items-center gap-1 rounded-md border border-border-strong bg-surface-subtle px-2.5 py-1 text-xs font-semibold text-text-primary hover:border-accent sm:min-h-0"
              @click="showSalary = !showSalary"
            >
              <template v-if="showSalary">
                <EyeOff class="h-3.5 w-3.5" aria-hidden="true" /> Sembunyikan
              </template>
              <template v-else>
                <Eye class="h-3.5 w-3.5" aria-hidden="true" /> Tampilkan
              </template>
            </button>
          </div>

          <div class="rounded-md border border-border bg-surface-subtle p-3">
            <p class="text-xs text-text-secondary">Gaji Pokok Terdaftar</p>
            <p class="mt-1 font-mono text-lg font-bold text-text-primary tabular-nums">
              {{ showSalary ? formatRupiah(emp.base_salary) : 'Rp •••••••' }}
            </p>
          </div>

          <p v-if="data.personal_payroll.length === 0" class="text-xs text-text-secondary">
            Belum ada slip gaji yang diterbitkan untuk akun Anda.
          </p>
          <div v-else class="space-y-2">
            <div
              v-for="slip in data.personal_payroll"
              :key="slip.item_id"
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2.5 text-xs"
            >
              <div>
                <p class="font-semibold text-text-primary">
                  {{ formatDateId(slip.period_start) }} - {{ formatDateId(slip.period_end) }}
                </p>
                <p class="text-text-secondary">
                  Bersih: {{ showSalary ? formatRupiah(slip.net_salary) : 'Rp •••••••' }} ·
                  {{ slip.run_status.toUpperCase() }}
                </p>
              </div>
              <button
                type="button"
                class="inline-flex min-h-11 items-center gap-1 rounded-md border border-border-strong bg-surface px-2.5 py-1 font-semibold text-text-primary hover:border-accent sm:min-h-0"
                @click="() => void handleOpenSlipPdf(slip.item_id)"
              >
                <Download class="h-3.5 w-3.5" aria-hidden="true" />
                Slip PDF
              </button>
            </div>
          </div>
        </section>
      </div>

      <div class="min-w-0 space-y-6 xl:col-span-7">
        <section class="space-y-4 rounded-lg border border-border bg-surface p-5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <h3 class="font-display text-base font-bold text-text-primary">
              Rekap Kehadiran Pribadi ({{ data.personal_attendance.days_window }} Hari Terakhir)
            </h3>
            <RouterLink to="/attendance" class="text-xs font-semibold text-accent hover:underline">
              Buka Riwayat Absensi
            </RouterLink>
          </div>

          <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <div class="rounded-md border border-border bg-surface-subtle p-3">
              <p class="text-xs text-text-secondary">Hadir</p>
              <p class="mt-1 font-mono text-base font-bold text-text-primary tabular-nums">
                {{ data.personal_attendance.present_days }} hr
              </p>
            </div>
            <div class="rounded-md border border-border bg-surface-subtle p-3">
              <p class="text-xs text-text-secondary">Terlambat</p>
              <p class="mt-1 font-mono text-base font-bold text-warning tabular-nums">
                {{ data.personal_attendance.late_days }} hr
              </p>
            </div>
            <div class="rounded-md border border-border bg-surface-subtle p-3">
              <p class="text-xs text-text-secondary">Izin / Sakit</p>
              <p class="mt-1 font-mono text-base font-bold text-info tabular-nums">
                {{ data.personal_attendance.leave_days + data.personal_attendance.sick_days }} hr
              </p>
            </div>
            <div class="rounded-md border border-border bg-surface-subtle p-3">
              <p class="text-xs text-text-secondary">Lembur</p>
              <p class="mt-1 font-mono text-base font-bold text-success tabular-nums">
                {{ data.personal_attendance.total_overtime_minutes }} mnt
              </p>
            </div>
          </div>

          <p
            v-if="data.personal_attendance.recent_records.length === 0"
            class="text-xs text-text-secondary"
          >
            Belum ada catatan absensi pribadi dalam 30 hari terakhir.
          </p>
          <div v-else class="space-y-2">
            <div
              v-for="rec in data.personal_attendance.recent_records"
              :key="rec.id"
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
            >
              <div>
                <p class="font-semibold text-text-primary">
                  {{ formatDateId(rec.attendance_date) }} · {{ rec.office_name ?? 'Lokasi Kantor' }}
                </p>
                <p class="text-text-secondary">
                  Masuk {{ formatDateTimeId(rec.clock_in_at) }} · Pulang
                  {{ formatDateTimeId(rec.clock_out_at) }}
                </p>
              </div>
              <StatusBadge
                :tone="rec.status === 'present' ? 'success' : rec.status === 'late' ? 'warning' : 'info'"
                :label="rec.status.toUpperCase()"
              />
            </div>
          </div>
        </section>

        <section class="space-y-4 rounded-lg border border-border bg-surface p-5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <KeyRound class="h-4 w-4 text-accent" aria-hidden="true" />
              <h3 class="font-display text-base font-bold text-text-primary">
                Matriks Hak Akses Role ({{ data.permissions.length }} / 36 Izin)
              </h3>
            </div>
            <RouterLink
              v-if="data.role.code === 'owner'"
              to="/rbac"
              class="text-xs font-semibold text-accent hover:underline"
            >
              Ubah Izin Role
            </RouterLink>
          </div>
          <p v-if="data.role.description" class="text-xs text-text-secondary">
            {{ data.role.description }}
          </p>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div
              v-for="mod in rbacModules"
              :key="mod.key"
              class="space-y-2 rounded-md border border-border bg-surface-subtle p-3"
            >
              <div class="flex items-center justify-between">
                <span class="text-xs font-bold text-text-primary">{{ mod.label }}</span>
                <span class="text-[11px] text-text-secondary">
                  {{ mod.granted.length === 0 ? 'Tidak ada akses' : `${mod.granted.length} izin` }}
                </span>
              </div>
              <div v-if="mod.granted.length > 0" class="flex flex-wrap gap-1.5">
                <span
                  v-for="g in mod.granted"
                  :key="g.key"
                  class="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-[#115E59] dark:text-[#34D399]"
                >
                  {{ g.label }}
                </span>
              </div>
            </div>
          </div>
        </section>

        <section class="space-y-3 rounded-lg border border-border bg-surface p-5">
          <h3 class="font-display text-base font-bold text-text-primary">
            Riwayat Aktivitas Pribadi
          </h3>
          <p v-if="data.security.recent_audit_actions.length === 0" class="text-xs text-text-secondary">
            Belum ada aktivitas audit pribadi yang tercatat.
          </p>
          <div v-else class="space-y-2">
            <div
              v-for="act in data.security.recent_audit_actions"
              :key="act.id"
              class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-subtle px-3 py-2 text-xs"
            >
              <div>
                <p class="font-semibold text-text-primary">
                  {{ act.module.toUpperCase() }} · {{ act.action }}
                </p>
                <p class="text-text-secondary">{{ formatDateTimeId(act.created_at) }}</p>
              </div>
              <StatusBadge
                :tone="act.platform === 'flutter' ? 'info' : 'accent'"
                :label="formatPlatformLabel(act.platform)"
              />
            </div>
          </div>
        </section>
      </div>
    </div>

    <AppChangelogModal
      :open="changelogOpen"
      :result="versionQuery.data.value ?? null"
      :is-owner="data.role.code === 'owner'"
      :checking="checkingUpdate"
      @close="changelogOpen = false"
      @check-update="() => void handleManualCheckUpdate()"
      @published="() => void queryClient.invalidateQueries({ queryKey: ['app', 'version'] })"
    />

    <AppUpdateModal
      :open="Boolean(manualUpdateResult)"
      :result="manualUpdateResult"
      @later="manualUpdateResult = null"
      @update="(url) => void applyWebUpdate(url)"
    />

    <FaceVerificationModal
      :open="faceModalOpen"
      mode="enroll"
      :replace="Boolean(data.face_enrollment?.enrolled)"
      :employee-name="emp.full_name"
      :face-status="data.face_enrollment ?? null"
      :allow-qr-fallback="false"
      :on-verified-face="() => {}"
      @close="faceModalOpen = false"
      @enrolled="handleFaceEnrolled"
    />
  </div>
</template>
