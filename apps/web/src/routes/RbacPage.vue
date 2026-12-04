<script setup lang="ts">
import { ERP_ACTIONS, ERP_MODULES, hasPermission } from '@ekalliptus/contracts';
import { useMutation, useQuery, useQueryClient } from '@tanstack/vue-query';
import type { ColumnDef } from '@tanstack/vue-table';
import {
  Check,
  Copy,
  KeyRound,
  Link2Off,
  Pencil,
  ScanFace,
  Shield,
  Trash2,
  UserCheck,
  UserPlus,
  UserX,
  X,
} from 'lucide-vue-next';
import { computed, h, nextTick, ref, useId, watch } from 'vue';
import DataTable from '../components/DataTable.vue';
import ResetAllDataControl from '../components/ResetAllDataControl.vue';
import { TableSkeleton } from '../components/Skeleton.ts';
import SlideOver from '../components/SlideOver.vue';
import { EmptyState, ErrorState } from '../components/StateViews.ts';
import { StatusBadge } from '../components/statusBadge.ts';
import {
  ApiError,
  erpApi,
  type EmployeeRow,
  type MeResponse,
  type SystemResetResultResponse,
} from '../lib/api.ts';
import { formatRupiah } from '../lib/format.ts';
import { useCurrentMe } from '../lib/me.ts';

type RbacTab = 'employees' | 'matrix';
type StatusFilter = 'all' | 'active' | 'pending' | 'inactive';

const USERNAME_PATTERN = /^[a-z0-9_.]{3,24}$/;

function suggestNextEmployeeCode(rows: EmployeeRow[]): string {
  let maxNum = 0;
  for (const row of rows) {
    const m = /^EK-(\d+)$/i.exec(row.employee_code.trim());
    if (m) {
      const n = Number(m[1]);
      if (Number.isFinite(n) && n > maxNum) maxNum = n;
    }
  }
  return `EK-${String(maxNum + 1).padStart(3, '0')}`;
}

const props = defineProps<{
  me?: MeResponse;
}>();

const fallbackMe = props.me ? undefined : useCurrentMe();
const currentMe = computed(() => props.me ?? fallbackMe!.value);

const queryClient = useQueryClient();
const modalTitleId = useId();
const modalDialogRef = ref<HTMLDivElement | null>(null);
const modalBodyRef = ref<HTMLDivElement | null>(null);

const canView = computed(() => hasPermission(currentMe.value.permissions, 'rbac', 'view'));
const canCreate = computed(() => hasPermission(currentMe.value.permissions, 'rbac', 'create'));
const canUpdate = computed(() => hasPermission(currentMe.value.permissions, 'rbac', 'update'));
const canDelete = computed(() => hasPermission(currentMe.value.permissions, 'rbac', 'delete'));
const isOwner = computed(() => currentMe.value.role === 'owner');

const tab = ref<RbacTab>('employees');
const statusFilter = ref<StatusFilter>('all');
const feedback = ref<{ kind: 'success' | 'error'; text: string } | null>(null);
const formError = ref<string | null>(null);

// Employee SlideOvers
const empDrawerOpen = ref(false);
const editEmp = ref<EmployeeRow | null>(null);

const empCode = ref('');
const empName = ref('');
const empEmail = ref('');
const empUsername = ref('');
const empPhone = ref('');
const empRoleId = ref('');
const empSalary = ref('5000000');
const empActive = ref(true);
const issueClaimOnCreate = ref(true);

// Action modals
const claimDialog = ref<{
  name: string;
  email: string;
  code: string;
  note?: string;
} | null>(null);
const copiedCode = ref(false);

const unlinkTarget = ref<EmployeeRow | null>(null);
const statusTarget = ref<EmployeeRow | null>(null);
const resetFaceTarget = ref<EmployeeRow | null>(null);
const deleteTarget = ref<EmployeeRow | null>(null);
const deleteBlockedInfo = ref<{
  message: string;
  references: Record<string, number>;
} | null>(null);

// Permission matrix state
const selectedRoleId = ref('');
const draftPermIds = ref<Set<string>>(new Set());

const rolesQuery = useQuery({
  queryKey: ['rbac', 'roles'],
  queryFn: erpApi.rbac.roles,
  enabled: canView,
});

const permissionsQuery = useQuery({
  queryKey: ['rbac', 'permissions'],
  queryFn: erpApi.rbac.permissions,
  enabled: canView,
});

const employeesQuery = useQuery({
  queryKey: ['rbac', 'employees'],
  queryFn: erpApi.rbac.employees,
  enabled: canView,
});

const roles = computed(() => rolesQuery.data.value?.roles ?? []);
const permissions = computed(() => permissionsQuery.data.value?.permissions ?? []);
const employees = computed(() => employeesQuery.data.value?.employees ?? []);

const assignableRoles = computed(() =>
  roles.value.filter((r) => isOwner.value || r.code !== 'owner'),
);

const activeRole = computed(
  () => roles.value.find((r) => r.id === selectedRoleId.value) ?? roles.value[0] ?? null,
);

watch(
  activeRole,
  (role) => {
    if (role) {
      draftPermIds.value = new Set(role.permissions.map((p) => p.id));
    }
  },
  { immediate: true },
);

const ownerRequiredPermIds = computed(
  () =>
    new Set(
      permissions.value
        .filter((p) => p.module === 'rbac' && (p.action === 'view' || p.action === 'update'))
        .map((p) => p.id),
    ),
);

const filteredEmployees = computed(() => {
  if (statusFilter.value === 'all') return employees.value;
  if (statusFilter.value === 'active') return employees.value.filter((e) => e.is_active);
  if (statusFilter.value === 'pending') {
    return employees.value.filter((e) => e.is_active && !e.auth_user_id);
  }
  return employees.value.filter((e) => !e.is_active);
});

const stats = computed(() => {
  const active = employees.value.filter((e) => e.is_active).length;
  const pending = employees.value.filter((e) => e.is_active && !e.auth_user_id).length;
  const inactive = employees.value.filter((e) => !e.is_active).length;
  return { total: employees.value.length, active, pending, inactive };
});

const invalidateRbac = async () => {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: ['rbac'] }),
    queryClient.invalidateQueries({ queryKey: ['me'] }),
    queryClient.invalidateQueries({ queryKey: ['profile-summary'] }),
  ]);
};

const createEmpMut = useMutation({
  mutationFn: erpApi.rbac.createEmployee,
  onSuccess: async (res) => {
    await invalidateRbac();
    empDrawerOpen.value = false;
    formError.value = null;
    empCode.value = '';
    empName.value = '';
    empEmail.value = '';
    empUsername.value = '';
    empPhone.value = '';
    if (res.claim_code) {
      copiedCode.value = false;
      claimDialog.value = {
        name: res.employee.full_name,
        email: res.employee.email,
        code: res.claim_code,
        note: `Karyawan baru berhasil ditambahkan. Berikan kode satu kali ini kepada ${res.employee.email} untuk mengaktifkan akunnya.`,
      };
    }
    feedback.value = { kind: 'success', text: 'Karyawan baru berhasil ditambahkan ke sistem.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    formError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const updateEmpMut = useMutation({
  mutationFn: (vars: {
    id: string;
    body: {
      employee_code?: string;
      email?: string;
      full_name?: string;
      username?: string | null;
      phone?: string | null;
      role_id?: string;
      base_salary?: number;
      is_active?: boolean;
    };
  }) => erpApi.rbac.updateEmployee(vars.id, vars.body),
  onSuccess: async () => {
    await invalidateRbac();
    editEmp.value = null;
    statusTarget.value = null;
    formError.value = null;
    feedback.value = { kind: 'success', text: 'Data & status karyawan berhasil diperbarui.' };
  },
  onError: (err) => {
    const msg = (err as Error).message;
    formError.value = msg;
    feedback.value = { kind: 'error', text: msg };
  },
});

const claimCodeMut = useMutation({
  mutationFn: erpApi.rbac.generateClaimCode,
  onSuccess: async (res) => {
    await invalidateRbac();
    copiedCode.value = false;
    claimDialog.value = {
      name: res.full_name,
      email: res.email,
      code: res.code,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const unlinkAuthMut = useMutation({
  mutationFn: (empId: string) => erpApi.rbac.unlinkAuth(empId, true),
  onSuccess: async (res) => {
    const targetName = unlinkTarget.value?.full_name ?? res.employee.full_name;
    const targetEmail = unlinkTarget.value?.email ?? res.employee.email;
    await invalidateRbac();
    unlinkTarget.value = null;
    if (res.claim_code) {
      copiedCode.value = false;
      claimDialog.value = {
        name: targetName,
        email: targetEmail,
        code: res.claim_code,
        note: `Tautan akun login lama untuk ${targetName} telah diputus. Gunakan kode aktivasi baru ini untuk menautkan akun baru.`,
      };
    }
    feedback.value = { kind: 'success', text: `Tautan login ${targetName} berhasil diputus.` };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const resetFaceMut = useMutation({
  mutationFn: erpApi.rbac.resetEmployeeFace,
  onSuccess: async () => {
    const targetName = resetFaceTarget.value?.full_name ?? 'Karyawan';
    await invalidateRbac();
    await queryClient.invalidateQueries({ queryKey: ['attendance', 'face-status'] });
    resetFaceTarget.value = null;
    feedback.value = {
      kind: 'success',
      text: `Data wajah ${targetName} berhasil direset. Karyawan dapat mendaftarkan ulang wajah pada absensi berikutnya.`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const deleteEmpMut = useMutation({
  mutationFn: erpApi.rbac.deleteEmployee,
  onSuccess: async () => {
    const deletedName = deleteTarget.value?.full_name ?? 'Karyawan';
    await invalidateRbac();
    deleteTarget.value = null;
    deleteBlockedInfo.value = null;
    feedback.value = { kind: 'success', text: `${deletedName} berhasil dihapus permanen.` };
  },
  onError: (err) => {
    if (
      err instanceof ApiError &&
      err.status === 409 &&
      typeof err.details === 'object' &&
      err.details !== null &&
      (err.details as { can_deactivate?: boolean }).can_deactivate === true
    ) {
      const refs = (err.details as { references?: Record<string, number> }).references ?? {};
      deleteBlockedInfo.value = {
        message: err.message,
        references: refs,
      };
      return;
    }
    deleteTarget.value = null;
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const savePermsMut = useMutation({
  mutationFn: (vars: { roleId: string; permissionIds: string[] }) =>
    erpApi.rbac.updateRolePermissions(vars.roleId, vars.permissionIds),
  onSuccess: async (res) => {
    await invalidateRbac();
    feedback.value = {
      kind: 'success',
      text: `Matriks izin role disimpan (${res.count} permission aktif).`,
    };
  },
  onError: (err) => {
    feedback.value = { kind: 'error', text: (err as Error).message };
  },
});

const activeModalKey = computed(() => {
  if (claimDialog.value) return 'claim';
  if (unlinkTarget.value) return 'unlink';
  if (statusTarget.value) return 'status';
  if (deleteTarget.value) return 'delete';
  if (resetFaceTarget.value) return 'reset-face';
  return null;
});

function closeActiveModal(): void {
  if (claimDialog.value) {
    claimDialog.value = null;
    return;
  }
  if (unlinkTarget.value) {
    unlinkTarget.value = null;
    return;
  }
  if (statusTarget.value) {
    statusTarget.value = null;
    return;
  }
  if (deleteTarget.value) {
    deleteTarget.value = null;
    deleteBlockedInfo.value = null;
    return;
  }
  if (resetFaceTarget.value) {
    resetFaceTarget.value = null;
  }
}

watch(
  activeModalKey,
  async (modalKey, _prev, onCleanup) => {
    if (!modalKey) return;
    const previousFocus = document.activeElement as HTMLElement | null;
    await nextTick();
    const timer = window.setTimeout(() => {
      const firstControl = modalBodyRef.value?.querySelector<HTMLElement>(
        'input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), button:not([disabled])',
      );
      (firstControl ?? modalDialogRef.value)?.focus();
    }, 10);

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeActiveModal();
      }
    };
    window.addEventListener('keydown', onKeyDown);

    onCleanup(() => {
      window.clearTimeout(timer);
      window.removeEventListener('keydown', onKeyDown);
      if (previousFocus && previousFocus.isConnected) {
        previousFocus.focus();
      }
    });
  },
  { flush: 'post' },
);

const modalTitle = computed(() => {
  if (claimDialog.value) return `Kode Aktivasi ${claimDialog.value.name}`;
  if (unlinkTarget.value) return 'Putus Tautan Akun Login?';
  if (statusTarget.value) {
    return statusTarget.value.is_active
      ? 'Nonaktifkan Akun Karyawan?'
      : 'Aktifkan Kembali Akun Karyawan?';
  }
  if (deleteTarget.value) {
    return deleteBlockedInfo.value ? 'Tidak Dapat Dihapus Permanen' : 'Hapus Karyawan Permanen?';
  }
  if (resetFaceTarget.value) return 'Reset Data Wajah Karyawan?';
  return '';
});

const modalSubtitle = computed(() => {
  if (claimDialog.value) return claimDialog.value.email;
  if (unlinkTarget.value) {
    return `${unlinkTarget.value.full_name} (${unlinkTarget.value.email})`;
  }
  if (statusTarget.value) {
    return `${statusTarget.value.full_name} (${statusTarget.value.employee_code})`;
  }
  if (deleteTarget.value) {
    return `${deleteTarget.value.full_name} (${deleteTarget.value.employee_code})`;
  }
  if (resetFaceTarget.value) {
    return `${resetFaceTarget.value.full_name} (${resetFaceTarget.value.employee_code})`;
  }
  return undefined;
});

const columns: Array<ColumnDef<EmployeeRow, any>> = [
  { accessorKey: 'employee_code', header: 'Kode' },
  {
    accessorKey: 'full_name',
    header: 'Nama, Username & Email',
    cell: ({ row }) =>
      h('div', [
        h('p', { class: 'font-semibold text-text-primary' }, row.original.full_name),
        h(
          'p',
          { class: 'text-xs text-text-secondary' },
          `${row.original.username ? `@${row.original.username} · ` : ''}${row.original.email}`,
        ),
        row.original.phone
          ? h('p', { class: 'text-[11px] text-text-secondary' }, row.original.phone)
          : null,
      ]),
  },
  {
    accessorKey: 'role_name',
    header: 'Role',
    cell: ({ row }) => h(StatusBadge, { tone: 'accent', label: row.original.role_name }),
  },
  {
    accessorKey: 'base_salary',
    header: 'Gaji Pokok',
    cell: ({ row }) =>
      h('span', { class: 'tabular-nums' }, formatRupiah(row.original.base_salary)),
  },
  {
    accessorKey: 'auth_user_id',
    header: 'Login Auth',
    cell: ({ row }) =>
      h('div', { class: 'flex flex-wrap items-center gap-1.5' }, [
        row.original.auth_user_id
          ? h(StatusBadge, { tone: 'success', label: 'Tertaut' })
          : h(StatusBadge, { tone: 'warning', label: 'Menunggu Aktivasi' }),
        row.original.face_enrolled
          ? h(StatusBadge, { tone: 'accent', label: 'Wajah Terdaftar' })
          : null,
      ]),
  },
  {
    accessorKey: 'is_active',
    header: 'Status',
    cell: ({ row }) =>
      row.original.is_active
        ? h(StatusBadge, { tone: 'success', label: 'Aktif' })
        : h(StatusBadge, { tone: 'danger', label: 'Nonaktif' }),
  },
];

function isSelfRow(emp: EmployeeRow): boolean {
  return emp.id === currentMe.value.employee.id;
}

function canManageTarget(emp: EmployeeRow): boolean {
  return canUpdate.value && (isOwner.value || emp.role_code !== 'owner');
}

function canResetFace(emp: EmployeeRow): boolean {
  return (
    (isOwner.value || currentMe.value.role === 'hr') &&
    (isOwner.value || emp.role_code !== 'owner') &&
    Boolean(emp.face_enrolled)
  );
}

function openCreateDrawer(): void {
  formError.value = null;
  empCode.value = suggestNextEmployeeCode(employees.value);
  empName.value = '';
  empEmail.value = '';
  empUsername.value = '';
  empPhone.value = '';
  empRoleId.value =
    assignableRoles.value.find((r) => r.code === 'staff')?.id ??
    assignableRoles.value[0]?.id ??
    '';
  empSalary.value = '5000000';
  issueClaimOnCreate.value = true;
  empDrawerOpen.value = true;
}

function openEditDrawer(emp: EmployeeRow): void {
  formError.value = null;
  editEmp.value = emp;
  empCode.value = emp.employee_code;
  empName.value = emp.full_name;
  empEmail.value = emp.email;
  empUsername.value = emp.username ?? '';
  empPhone.value = emp.phone ?? '';
  empRoleId.value = emp.role_id;
  empSalary.value = emp.base_salary;
  empActive.value = emp.is_active;
}

function submitCreateEmployee(): void {
  formError.value = null;
  const cleanUsername = empUsername.value.trim().toLowerCase();
  if (cleanUsername && !USERNAME_PATTERN.test(cleanUsername)) {
    formError.value =
      'Format username harus 3-24 karakter: huruf kecil, angka, titik, atau garis bawah.';
    return;
  }
  createEmpMut.mutate({
    employee_code: empCode.value.trim().toUpperCase(),
    full_name: empName.value.trim(),
    email: empEmail.value.trim().toLowerCase(),
    username: cleanUsername || null,
    phone: empPhone.value.trim() || null,
    role_id: empRoleId.value,
    base_salary: Math.max(0, Math.trunc(Number(empSalary.value) || 0)),
    issue_claim_code: issueClaimOnCreate.value,
  });
}

function submitEditEmployee(): void {
  const emp = editEmp.value;
  if (!emp) return;
  formError.value = null;
  const cleanUsername = empUsername.value.trim().toLowerCase();
  if (cleanUsername && !USERNAME_PATTERN.test(cleanUsername)) {
    formError.value =
      'Format username harus 3-24 karakter: huruf kecil, angka, titik, atau garis bawah.';
    return;
  }
  const isSelf = emp.id === currentMe.value.employee.id;
  const lockSelfOwner = isSelf && emp.role_code === 'owner';
  updateEmpMut.mutate({
    id: emp.id,
    body: {
      employee_code: empCode.value.trim().toUpperCase(),
      email: empEmail.value.trim().toLowerCase(),
      full_name: empName.value.trim(),
      username: cleanUsername || null,
      phone: empPhone.value.trim() || null,
      ...(lockSelfOwner ? {} : { role_id: empRoleId.value }),
      base_salary: Math.max(0, Math.trunc(Number(empSalary.value) || 0)),
      ...(isSelf ? {} : { is_active: empActive.value }),
    },
  });
}

function saveRolePermissions(): void {
  const role = activeRole.value;
  if (!role) return;
  const nextIds = new Set(draftPermIds.value);
  if (role.code === 'owner') {
    for (const reqId of ownerRequiredPermIds.value) {
      nextIds.add(reqId);
    }
  }
  savePermsMut.mutate({
    roleId: role.id,
    permissionIds: Array.from(nextIds),
  });
}

function togglePermission(permId: string, checked: boolean, locked: boolean): void {
  if (locked) return;
  const next = new Set(draftPermIds.value);
  if (checked) next.add(permId);
  else next.delete(permId);
  draftPermIds.value = next;
}

function findPermission(mod: string, act: string) {
  return permissions.value.find((p) => p.module === mod && p.action === act) ?? null;
}

function copyClaimCode(): void {
  const code = claimDialog.value?.code;
  if (!code) return;
  if (navigator.clipboard) {
    void navigator.clipboard.writeText(code).catch(() => {});
  }
  copiedCode.value = true;
}

function deactivateBlockedTarget(): void {
  const target = deleteTarget.value;
  if (!target) return;
  const id = target.id;
  deleteTarget.value = null;
  deleteBlockedInfo.value = null;
  updateEmpMut.mutate({ id, body: { is_active: false } });
}

function handleSystemResetCompleted(res: SystemResetResultResponse): void {
  feedback.value = {
    kind: 'success',
    text: `Reset data operasional selesai: ${res.total_deleted} baris transaksi dihapus dan ${res.accounts_zeroed} saldo akun kas dikembalikan ke Rp 0.`,
  };
}

const employeesErrorMessage = computed(() =>
  employeesQuery.error.value instanceof Error
    ? employeesQuery.error.value.message
    : 'Gagal memuat data karyawan.',
);

const matrixErrorMessage = computed(() => {
  const err = rolesQuery.error.value ?? permissionsQuery.error.value;
  return err instanceof Error ? err.message : 'Gagal memuat data role & permission.';
});
</script>

<template>
  <EmptyState
    v-if="!canView"
    title="Akses RBAC Ditolak"
    description="Role Anda tidak memiliki izin rbac:view."
  />

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h2 class="font-display text-lg font-bold text-text-primary">
          Manajemen User, Karyawan &amp; RBAC
        </h2>
        <p class="text-xs text-text-secondary">
          Tambah, ubah, aktifkan/nonaktifkan, hapus user, terbitkan kode aktivasi, dan atur matriks
          6x6 role
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <ResetAllDataControl
          v-if="isOwner"
          :me="currentMe"
          variant="button"
          @completed="handleSystemResetCompleted"
        />
        <button
          v-if="canCreate"
          type="button"
          class="inline-flex h-11 cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
          @click="openCreateDrawer"
        >
          <UserPlus class="h-4 w-4" aria-hidden="true" />
          Tambah Karyawan
        </button>
      </div>
    </div>

    <div
      v-if="feedback"
      :role="feedback.kind === 'error' ? 'alert' : 'status'"
      :class="[
        'flex items-center justify-between rounded-md border px-3.5 py-2.5 text-xs font-medium',
        feedback.kind === 'error'
          ? 'border-[#FECACA] bg-danger-soft text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]'
          : 'border-[#BBF7D0] bg-success-soft text-[#14532D] dark:border-[#14532D] dark:text-[#86EFAC]',
      ]"
    >
      <span>{{ feedback.text }}</span>
      <button type="button" class="ml-4 cursor-pointer underline" @click="feedback = null">
        Tutup
      </button>
    </div>

    <div role="tablist" aria-label="Submodul RBAC" class="flex flex-wrap gap-1 border-b border-border pb-2">
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'employees'"
        :class="[
          'min-h-[40px] cursor-pointer rounded-md px-3 py-1.5 text-xs font-semibold sm:min-h-0',
          tab === 'employees' ? 'bg-accent text-on-accent' : 'bg-surface-subtle text-text-primary',
        ]"
        @click="tab = 'employees'"
      >
        Direktori Karyawan ({{ employees.length }})
      </button>
      <button
        type="button"
        role="tab"
        :aria-selected="tab === 'matrix'"
        :class="[
          'min-h-[40px] cursor-pointer rounded-md px-3 py-1.5 text-xs font-semibold sm:min-h-0',
          tab === 'matrix' ? 'bg-accent text-on-accent' : 'bg-surface-subtle text-text-primary',
        ]"
        @click="tab = 'matrix'"
      >
        Matriks Permission Role ({{ roles.length }})
      </button>
    </div>

    <!-- Tab 1: Direktori Karyawan -->
    <template v-if="tab === 'employees'">
      <TableSkeleton
        v-if="employeesQuery.isLoading.value"
        :columns="6"
        :rows="6"
        label="Memuat data karyawan & role..."
      />

      <ErrorState
        v-else-if="employeesQuery.isError.value"
        :message="employeesErrorMessage"
        @retry="() => void employeesQuery.refetch()"
      />

      <div v-else class="space-y-4">
        <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
          <div class="rounded-lg border border-border bg-surface p-3.5">
            <p class="text-xs text-text-secondary">Total Karyawan</p>
            <p class="mt-1 font-mono text-xl font-bold text-text-primary tabular-nums">
              {{ stats.total }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-3.5">
            <p class="text-xs text-text-secondary">Akun Aktif</p>
            <p class="mt-1 font-mono text-xl font-bold text-success tabular-nums">
              {{ stats.active }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-3.5">
            <p class="text-xs text-text-secondary">Menunggu Aktivasi</p>
            <p class="mt-1 font-mono text-xl font-bold text-warning tabular-nums">
              {{ stats.pending }}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-surface p-3.5">
            <p class="text-xs text-text-secondary">Nonaktif</p>
            <p class="mt-1 font-mono text-xl font-bold text-danger tabular-nums">
              {{ stats.inactive }}
            </p>
          </div>
        </div>

        <DataTable
          :data="filteredEmployees"
          :columns="columns"
          search-placeholder="Cari nama, kode, username, atau email..."
          filter-label="Status"
          :filter-value="statusFilter"
          :filter-options="[
            { label: `Semua (${stats.total})`, value: 'all' },
            { label: `Aktif (${stats.active})`, value: 'active' },
            { label: `Menunggu Aktivasi (${stats.pending})`, value: 'pending' },
            { label: `Nonaktif (${stats.inactive})`, value: 'inactive' },
          ]"
          @filter-change="(v) => (statusFilter = v as StatusFilter)"
        >
          <template #row-actions="{ row }">
            <div class="flex flex-wrap items-center gap-1.5">
              <button
                v-if="canManageTarget(row)"
                type="button"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2 py-1 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                @click="openEditDrawer(row)"
              >
                <Pencil class="h-3 w-3" aria-hidden="true" />
                Edit
              </button>

              <button
                v-if="canManageTarget(row) && !row.auth_user_id"
                type="button"
                :disabled="claimCodeMut.isPending.value"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2 py-1 text-xs font-semibold text-accent hover:bg-surface-subtle disabled:cursor-not-allowed disabled:opacity-50"
                @click="claimCodeMut.mutate(row.id)"
              >
                <KeyRound class="h-3 w-3" aria-hidden="true" />
                Kode
              </button>

              <button
                v-if="canResetFace(row)"
                type="button"
                :disabled="resetFaceMut.isPending.value"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2 py-1 text-xs font-semibold text-warning hover:bg-surface-subtle disabled:cursor-not-allowed disabled:opacity-50"
                @click="resetFaceTarget = row"
              >
                <ScanFace class="h-3 w-3" aria-hidden="true" />
                Reset Wajah
              </button>

              <button
                v-if="isOwner && row.auth_user_id && !isSelfRow(row)"
                type="button"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2 py-1 text-xs font-semibold text-warning hover:bg-surface-subtle"
                @click="unlinkTarget = row"
              >
                <Link2Off class="h-3 w-3" aria-hidden="true" />
                Putus
              </button>

              <button
                v-if="canManageTarget(row) && !isSelfRow(row)"
                type="button"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-border-strong bg-surface px-2 py-1 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                @click="statusTarget = row"
              >
                <template v-if="row.is_active">
                  <UserX class="h-3 w-3 text-warning" aria-hidden="true" />
                  Nonaktifkan
                </template>
                <template v-else>
                  <UserCheck class="h-3 w-3 text-success" aria-hidden="true" />
                  Aktifkan
                </template>
              </button>

              <button
                v-if="isOwner && canDelete && !isSelfRow(row)"
                type="button"
                :aria-label="`Hapus karyawan ${row.full_name}`"
                class="inline-flex cursor-pointer items-center gap-1 rounded border border-[#FECACA] bg-danger-soft px-2 py-1 text-xs font-semibold text-[#991B1B] hover:opacity-90 dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
                @click="
                  deleteBlockedInfo = null;
                  deleteTarget = row;
                "
              >
                <Trash2 class="h-3 w-3" aria-hidden="true" />
                Hapus
              </button>
            </div>
          </template>

          <template #empty>
            <EmptyState
              v-if="statusFilter === 'all'"
              title="Belum ada data karyawan"
              description="Tambahkan karyawan baru untuk mulai mengatur role dan kode aktivasi."
            />
            <EmptyState
              v-else
              title="Tidak ada karyawan pada status ini"
              description="Ubah filter status untuk melihat data karyawan lainnya."
              action-label="Tampilkan Semua"
              @action="statusFilter = 'all'"
            />
          </template>
        </DataTable>
      </div>
    </template>

    <!-- Tab 2: Matriks Permission Role -->
    <template v-else>
      <TableSkeleton
        v-if="rolesQuery.isLoading.value || permissionsQuery.isLoading.value"
        :columns="7"
        :rows="6"
        :show-toolbar="false"
        label="Memuat matriks permission role..."
      />

      <ErrorState
        v-else-if="rolesQuery.isError.value || permissionsQuery.isError.value"
        :message="matrixErrorMessage"
        @retry="
          () => {
            void rolesQuery.refetch();
            void permissionsQuery.refetch();
          }
        "
      />

      <div v-else class="space-y-4">
        <div class="flex flex-wrap gap-2">
          <button
            v-for="r in roles"
            :key="r.id"
            type="button"
            :class="[
              'min-h-[38px] cursor-pointer rounded-md border px-3 py-1.5 text-xs font-semibold sm:min-h-0',
              activeRole?.id === r.id
                ? 'border-accent bg-accent text-on-accent'
                : 'border-border-strong bg-surface text-text-primary hover:bg-surface-subtle',
            ]"
            @click="selectedRoleId = r.id"
          >
            {{ r.name }} ({{ r.code }})
          </button>
        </div>

        <div
          v-if="activeRole"
          class="space-y-4 rounded-lg border border-border bg-surface p-4"
        >
          <div class="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-3">
            <div class="flex items-center gap-2">
              <Shield class="h-4 w-4 text-accent" aria-hidden="true" />
              <div>
                <h3 class="font-display text-sm font-bold text-text-primary">
                  {{ activeRole.name }}
                </h3>
                <p class="text-xs text-text-secondary">
                  {{ activeRole.description || 'Konfigurasi izin granular per modul' }}
                </p>
              </div>
            </div>
            <button
              v-if="isOwner"
              type="button"
              :disabled="savePermsMut.isPending.value"
              class="h-11 cursor-pointer rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50 sm:h-9"
              @click="saveRolePermissions"
            >
              {{ savePermsMut.isPending.value ? 'Menyimpan...' : 'Simpan Matriks Izin' }}
            </button>
            <StatusBadge
              v-else
              tone="neutral"
              label="Hanya Owner yang dapat mengubah matriks"
            />
          </div>

          <p v-if="activeRole.code === 'owner'" class="text-xs text-text-secondary">
            Izin
            <span class="font-mono font-semibold text-text-primary">rbac:view</span> dan
            <span class="font-mono font-semibold text-text-primary">rbac:update</span> terkunci
            aktif untuk Role Owner agar akses administrasi tidak hilang.
          </p>

          <div class="overflow-x-auto">
            <table class="w-full border-collapse text-left text-xs">
              <thead class="border-b border-border bg-surface-subtle text-text-secondary">
                <tr>
                  <th class="px-3 py-2 font-semibold uppercase">Modul</th>
                  <th
                    v-for="act in ERP_ACTIONS"
                    :key="act"
                    class="px-3 py-2 text-center font-semibold uppercase"
                  >
                    {{ act }}
                  </th>
                </tr>
              </thead>
              <tbody class="divide-y divide-border">
                <tr v-for="mod in ERP_MODULES" :key="mod">
                  <td class="px-3 py-2.5 font-semibold uppercase text-text-primary">
                    {{ mod }}
                  </td>
                  <template v-for="act in ERP_ACTIONS" :key="act">
                    <td
                      v-if="!findPermission(mod, act)"
                      class="px-3 py-2.5 text-center text-text-secondary"
                    >
                      -
                    </td>
                    <td v-else class="px-3 py-2.5 text-center">
                      <input
                        type="checkbox"
                        :disabled="
                          !isOwner ||
                          (activeRole.code === 'owner' &&
                            ownerRequiredPermIds.has(findPermission(mod, act)!.id))
                        "
                        :aria-label="`Izin ${mod} ${act} untuk ${activeRole.name}`"
                        :checked="
                          (activeRole.code === 'owner' &&
                            ownerRequiredPermIds.has(findPermission(mod, act)!.id)) ||
                          draftPermIds.has(findPermission(mod, act)!.id)
                        "
                        class="h-4 w-4 cursor-pointer accent-accent disabled:cursor-not-allowed"
                        @change="
                          togglePermission(
                            findPermission(mod, act)!.id,
                            ($event.target as HTMLInputElement).checked,
                            activeRole.code === 'owner' &&
                              ownerRequiredPermIds.has(findPermission(mod, act)!.id),
                          )
                        "
                      />
                    </td>
                  </template>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </template>

    <!-- SlideOver: Tambah Karyawan -->
    <SlideOver
      :open="empDrawerOpen"
      title="Tambah Karyawan Baru"
      subtitle="Buat profil karyawan & role; kode aktivasi bisa langsung diterbitkan untuk pendaftaran login"
      @close="empDrawerOpen = false"
    >
      <form class="space-y-4" @submit.prevent="submitCreateEmployee">
        <div
          v-if="formError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ formError }}
        </div>
        <div class="space-y-1">
          <label for="emp-code" class="block text-xs font-semibold">Kode Karyawan</label>
          <input
            id="emp-code"
            v-model="empCode"
            required
            placeholder="Contoh: EK-002"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="emp-name" class="block text-xs font-semibold">Nama Lengkap</label>
          <input
            id="emp-name"
            v-model="empName"
            required
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="emp-email" class="block text-xs font-semibold">Email Kerja</label>
          <input
            id="emp-email"
            v-model="empEmail"
            type="email"
            required
            placeholder="nama@ekalliptus.com"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="emp-username" class="block text-xs font-semibold">
            Username Login (Opsional)
          </label>
          <input
            id="emp-username"
            v-model="empUsername"
            placeholder="contoh: budi.santoso"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
          <p class="text-[11px] text-text-secondary">
            3-24 karakter: huruf kecil, angka, titik, atau garis bawah.
          </p>
        </div>
        <div class="space-y-1">
          <label for="emp-phone" class="block text-xs font-semibold">
            Nomor Telepon (Opsional)
          </label>
          <input
            id="emp-phone"
            v-model="empPhone"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="emp-role" class="block text-xs font-semibold">Role Akses</label>
          <select
            id="emp-role"
            v-model="empRoleId"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm"
          >
            <option v-for="r in assignableRoles" :key="r.id" :value="r.id">
              {{ r.name }} ({{ r.code }})
            </option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="emp-sal" class="block text-xs font-semibold">Gaji Pokok (IDR)</label>
          <input
            id="emp-sal"
            v-model="empSalary"
            type="number"
            :min="0"
            required
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums"
          />
        </div>
        <label class="flex cursor-pointer items-start gap-2.5 rounded-md border border-border bg-surface-subtle p-3 text-xs">
          <input
            v-model="issueClaimOnCreate"
            type="checkbox"
            class="mt-0.5 h-4 w-4 cursor-pointer accent-accent"
          />
          <span>
            <strong class="block text-text-primary">Langsung buat kode aktivasi</strong>
            <span class="text-text-secondary">
              Menampilkan kode aktivasi satu kali segera setelah karyawan disimpan.
            </span>
          </span>
        </label>
        <button
          type="submit"
          :disabled="createEmpMut.isPending.value"
          class="h-10 w-full cursor-pointer rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
        >
          {{ createEmpMut.isPending.value ? 'Menyimpan...' : 'Simpan Karyawan' }}
        </button>
      </form>
    </SlideOver>

    <!-- SlideOver: Edit Karyawan -->
    <SlideOver
      :open="Boolean(editEmp)"
      :title="editEmp ? `Edit ${editEmp.full_name}` : 'Edit Karyawan'"
      :subtitle="editEmp ? `${editEmp.employee_code} · ${editEmp.email}` : undefined"
      @close="editEmp = null"
    >
      <form v-if="editEmp" class="space-y-4" @submit.prevent="submitEditEmployee">
        <div
          v-if="formError"
          role="alert"
          class="rounded-md border border-[#FECACA] bg-danger-soft px-3 py-2 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ formError }}
        </div>
        <div class="space-y-1">
          <label for="ed-emp-code" class="block text-xs font-semibold">Kode Karyawan</label>
          <input
            id="ed-emp-code"
            v-model="empCode"
            required
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-emp-name" class="block text-xs font-semibold">Nama Lengkap</label>
          <input
            id="ed-emp-name"
            v-model="empName"
            required
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-emp-email" class="block text-xs font-semibold">Email Kerja</label>
          <input
            id="ed-emp-email"
            v-model="empEmail"
            type="email"
            required
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-emp-username" class="block text-xs font-semibold">
            Username Login (Opsional)
          </label>
          <input
            id="ed-emp-username"
            v-model="empUsername"
            placeholder="kosongkan untuk hapus username"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-emp-phone" class="block text-xs font-semibold">
            Nomor Telepon (Opsional)
          </label>
          <input
            id="ed-emp-phone"
            v-model="empPhone"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm"
          />
        </div>
        <div class="space-y-1">
          <label for="ed-emp-role" class="block text-xs font-semibold">Role Akses</label>
          <select
            id="ed-emp-role"
            v-model="empRoleId"
            :disabled="isSelfRow(editEmp) && editEmp.role_code === 'owner'"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-sm disabled:cursor-not-allowed disabled:opacity-60"
          >
            <option v-for="r in assignableRoles" :key="r.id" :value="r.id">
              {{ r.name }} ({{ r.code }})
            </option>
          </select>
        </div>
        <div class="space-y-1">
          <label for="ed-emp-sal" class="block text-xs font-semibold">Gaji Pokok (IDR)</label>
          <input
            id="ed-emp-sal"
            v-model="empSalary"
            type="number"
            :min="0"
            class="h-9 w-full rounded-md border border-border-strong bg-surface px-3 text-sm tabular-nums"
          />
        </div>
        <label class="flex cursor-pointer items-start gap-2.5 rounded-md border border-border bg-surface-subtle p-3 text-xs">
          <input
            v-model="empActive"
            type="checkbox"
            :disabled="isSelfRow(editEmp)"
            class="mt-0.5 h-4 w-4 cursor-pointer accent-accent disabled:cursor-not-allowed"
          />
          <span>
            <strong class="block text-text-primary">Status Akun Aktif</strong>
            <span class="text-text-secondary">
              {{
                isSelfRow(editEmp)
                  ? 'Akun Anda sendiri tidak bisa dinonaktifkan.'
                  : 'Nonaktifkan sementara jika karyawan cuti panjang atau keluar.'
              }}
            </span>
          </span>
        </label>
        <button
          type="submit"
          :disabled="updateEmpMut.isPending.value"
          class="h-10 w-full cursor-pointer rounded-md bg-accent text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50"
        >
          {{ updateEmpMut.isPending.value ? 'Menyimpan...' : 'Perbarui Data Karyawan' }}
        </button>
      </form>
    </SlideOver>

    <!-- Action Modals -->
    <Teleport to="body">
      <div v-if="activeModalKey" class="fixed inset-0 z-50 flex items-center justify-center p-4">
        <div
          class="fixed inset-0 bg-black/50"
          aria-hidden="true"
          @click="closeActiveModal"
        />
        <div
          ref="modalDialogRef"
          role="dialog"
          aria-modal="true"
          :aria-labelledby="modalTitleId"
          tabindex="-1"
          class="relative z-10 w-full max-w-md rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
        >
          <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
            <div class="min-w-0">
              <h3 :id="modalTitleId" class="font-display text-base font-bold text-text-primary">
                {{ modalTitle }}
              </h3>
              <p v-if="modalSubtitle" class="mt-0.5 text-xs text-text-secondary">
                {{ modalSubtitle }}
              </p>
            </div>
            <button
              type="button"
              aria-label="Tutup dialog"
              class="inline-flex h-11 w-11 shrink-0 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
              @click="closeActiveModal"
            >
              <X class="h-4 w-4" aria-hidden="true" />
            </button>
          </div>

          <div ref="modalBodyRef" class="mt-4">
            <!-- Modal: Kode Aktivasi Satu Kali -->
            <div v-if="claimDialog" class="space-y-4">
              <p class="text-xs text-text-secondary">
                {{
                  claimDialog.note ??
                  `Berikan kode satu kali ini kepada ${claimDialog.email} untuk mengaktifkan akun di halaman Aktivasi.`
                }}
              </p>
              <div class="rounded-lg border border-accent/35 bg-accent-soft px-4 py-3 text-center">
                <p
                  class="select-all font-mono text-lg font-bold tracking-wider text-[#115E59] dark:text-[#34D399]"
                >
                  {{ claimDialog.code }}
                </p>
              </div>
              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                  @click="claimDialog = null"
                >
                  Tutup
                </button>
                <button
                  type="button"
                  class="inline-flex h-9 cursor-pointer items-center gap-1.5 rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover"
                  @click="copyClaimCode"
                >
                  <template v-if="copiedCode">
                    <Check class="h-3.5 w-3.5" aria-hidden="true" />
                    Tersalin
                  </template>
                  <template v-else>
                    <Copy class="h-3.5 w-3.5" aria-hidden="true" />
                    Salin Kode
                  </template>
                </button>
              </div>
            </div>

            <!-- Modal: Konfirmasi Putus Tautan Login -->
            <div v-else-if="unlinkTarget" class="space-y-4">
              <p class="text-xs text-text-secondary">
                Akses login akun dan token push perangkat yang tertaut pada
                <strong class="text-text-primary">{{ unlinkTarget.full_name }}</strong> akan
                dicabut. Kode aktivasi baru akan langsung dibuat agar karyawan bisa menautkan ulang
                akunnya.
              </p>
              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                  @click="unlinkTarget = null"
                >
                  Batal
                </button>
                <button
                  type="button"
                  :disabled="unlinkAuthMut.isPending.value"
                  class="h-9 cursor-pointer rounded-md bg-[#B45309] px-3.5 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                  @click="unlinkAuthMut.mutate(unlinkTarget.id)"
                >
                  {{ unlinkAuthMut.isPending.value ? 'Memproses...' : 'Putus Tautan' }}
                </button>
              </div>
            </div>

            <!-- Modal: Konfirmasi Aktifkan / Nonaktifkan Akun -->
            <div v-else-if="statusTarget" class="space-y-4">
              <p class="text-xs text-text-secondary">
                {{
                  statusTarget.is_active
                    ? `${statusTarget.full_name} tidak akan bisa mengakses modul ERP selama dinonaktifkan, tetapi seluruh riwayat absensi, kas, dan payroll tetap aman.`
                    : `${statusTarget.full_name} akan kembali dapat masuk dan memakai modul ERP sesuai rolenya.`
                }}
              </p>
              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                  @click="statusTarget = null"
                >
                  Batal
                </button>
                <button
                  type="button"
                  :disabled="updateEmpMut.isPending.value"
                  :class="[
                    'h-9 cursor-pointer rounded-md px-3.5 text-xs font-semibold hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50',
                    statusTarget.is_active ? 'bg-[#B91C1C] text-white' : 'bg-accent text-on-accent',
                  ]"
                  @click="
                    updateEmpMut.mutate({
                      id: statusTarget.id,
                      body: { is_active: !statusTarget.is_active },
                    })
                  "
                >
                  {{
                    updateEmpMut.isPending.value
                      ? 'Memproses...'
                      : statusTarget.is_active
                        ? 'Ya, Nonaktifkan'
                        : 'Ya, Aktifkan'
                  }}
                </button>
              </div>
            </div>

            <!-- Modal: Hapus Karyawan + Fallback Nonaktifkan Saat 409 -->
            <div v-else-if="deleteTarget" class="space-y-4">
              <template v-if="deleteBlockedInfo">
                <p class="text-xs text-text-secondary">{{ deleteBlockedInfo.message }}</p>
                <div
                  v-if="Object.keys(deleteBlockedInfo.references).length > 0"
                  class="rounded-md border border-border bg-surface-subtle p-3 text-xs text-text-secondary"
                >
                  <p class="font-semibold text-text-primary">Riwayat terkait:</p>
                  <ul class="mt-1 list-disc pl-4">
                    <li v-for="(cnt, tbl) in deleteBlockedInfo.references" :key="tbl">
                      {{ tbl }}: {{ cnt }} catatan
                    </li>
                  </ul>
                </div>
                <div class="flex justify-end gap-2">
                  <button
                    type="button"
                    class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                    @click="
                      deleteTarget = null;
                      deleteBlockedInfo = null;
                    "
                  >
                    Tutup
                  </button>
                  <button
                    v-if="deleteTarget.is_active"
                    type="button"
                    :disabled="updateEmpMut.isPending.value"
                    class="h-9 cursor-pointer rounded-md bg-[#B91C1C] px-3.5 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                    @click="deactivateBlockedTarget"
                  >
                    Nonaktifkan Saja
                  </button>
                </div>
              </template>
              <template v-else>
                <p class="text-xs text-text-secondary">
                  Data <strong class="text-text-primary">{{ deleteTarget.full_name }}</strong> akan
                  dihapus permanen jika belum pernah dipakai mencatat transaksi, absensi, payroll,
                  atau audit trail.
                </p>
                <div class="flex justify-end gap-2">
                  <button
                    type="button"
                    class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                    @click="deleteTarget = null"
                  >
                    Batal
                  </button>
                  <button
                    type="button"
                    :disabled="deleteEmpMut.isPending.value"
                    class="h-9 cursor-pointer rounded-md bg-[#B91C1C] px-3.5 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                    @click="deleteEmpMut.mutate(deleteTarget.id)"
                  >
                    {{ deleteEmpMut.isPending.value ? 'Menghapus...' : 'Hapus Permanen' }}
                  </button>
                </div>
              </template>
            </div>

            <!-- Modal: Reset Data Wajah Karyawan -->
            <div v-else-if="resetFaceTarget" class="space-y-4">
              <p class="text-xs text-text-secondary">
                Data biometrik wajah {{ resetFaceTarget.full_name }} akan dihapus dari akun ini.
                Pada absensi berikutnya (web atau Android), karyawan akan otomatis mendaftarkan
                wajah baru.
              </p>
              <div class="flex justify-end gap-2">
                <button
                  type="button"
                  class="h-9 cursor-pointer rounded-md border border-border-strong px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle"
                  @click="resetFaceTarget = null"
                >
                  Batal
                </button>
                <button
                  type="button"
                  :disabled="resetFaceMut.isPending.value"
                  class="h-9 cursor-pointer rounded-md bg-[#B91C1C] px-3.5 text-xs font-semibold text-white hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-50"
                  @click="resetFaceMut.mutate(resetFaceTarget.id)"
                >
                  {{ resetFaceMut.isPending.value ? 'Mereset...' : 'Ya, Reset Wajah' }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
