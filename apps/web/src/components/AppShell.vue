<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import { useQueryClient, type QueryKey } from '@tanstack/vue-query';
import {
  Boxes,
  Briefcase,
  Command,
  Cpu,
  FileSpreadsheet,
  FileText,
  Fingerprint,
  LayoutDashboard,
  LogOut,
  Menu,
  PanelLeftClose,
  PanelLeftOpen,
  Printer,
  Radio,
  ShieldCheck,
  ShoppingBag,
  Store,
  Users,
  Wrench,
  X,
} from 'lucide-vue-next';
import { computed, onMounted, onUnmounted, ref, useId, watch } from 'vue';
import { RouterLink, useRoute } from 'vue-router';
import type { MeResponse, RealtimeFeed } from '../lib/api.ts';
import { authClient, clearAccessTokenCache } from '../lib/auth.ts';
import { lazyComponent } from '../lib/lazyWithRetry.ts';
import { useErpRealtime, type LiveFeedStatus } from '../lib/realtime.ts';
import {
  AppVersionWatcher,
  DownloadAppButton,
  SidebarVersionTrigger,
} from './AppVersionWidgets.ts';
import NotificationsBell from './NotificationsBell.vue';
import ThemeToggleButton from './ThemeToggleButton.vue';

const CommandPalette = lazyComponent(() => import('./CommandPalette.vue'));

interface NavEntry {
  to:
    | '/'
    | '/finance'
    | '/inventory'
    | '/attendance'
    | '/payroll'
    | '/portfolio'
    | '/blog'
    | '/website-orders'
    | '/work-orders'
    | '/printer'
    | '/ai'
    | '/rbac'
    | '/audit'
    | '/profile';
  label: string;
  group: 'Operasional' | 'Kontrol';
  icon: typeof LayoutDashboard;
  ownerOnly?: boolean;
  module?:
    | 'finance'
    | 'inventory'
    | 'attendance'
    | 'payroll'
    | 'portfolio'
    | 'blog'
    | 'printer'
    | 'ai'
    | 'rbac'
    | 'audit';
}

const NAV_ENTRIES: NavEntry[] = [
  { to: '/', label: 'Ringkasan', group: 'Operasional', icon: LayoutDashboard },
  { to: '/finance', label: 'Kasir / POS', group: 'Operasional', icon: Store, module: 'finance' },
  { to: '/inventory', label: 'Inventaris', group: 'Operasional', icon: Boxes, module: 'inventory' },
  {
    to: '/attendance',
    label: 'Absensi',
    group: 'Operasional',
    icon: Fingerprint,
    module: 'attendance',
  },
  {
    to: '/payroll',
    label: 'Payroll',
    group: 'Operasional',
    icon: FileSpreadsheet,
    module: 'payroll',
  },
  {
    to: '/portfolio',
    label: 'Portofolio Web',
    group: 'Operasional',
    icon: Briefcase,
    module: 'portfolio',
  },
  {
    to: '/blog',
    label: 'Blog & Artikel',
    group: 'Operasional',
    icon: FileText,
    module: 'blog',
  },
  {
    to: '/website-orders',
    label: 'Pesanan Website',
    group: 'Operasional',
    icon: ShoppingBag,
    ownerOnly: true,
  },
  {
    to: '/work-orders',
    label: 'Servis & Work Order',
    group: 'Operasional',
    icon: Wrench,
    module: 'finance',
  },
  {
    to: '/printer',
    label: 'Smart Printer',
    group: 'Operasional',
    icon: Printer,
    module: 'printer',
  },
  {
    to: '/ai',
    label: 'AI Management',
    group: 'Kontrol',
    icon: Cpu,
    module: 'ai',
  },
  { to: '/rbac', label: 'Akses & Tim', group: 'Kontrol', icon: Users, module: 'rbac' },
  { to: '/audit', label: 'Audit Trail', group: 'Kontrol', icon: ShieldCheck, module: 'audit' },
];

const NAV_GROUPS: Array<'Operasional' | 'Kontrol'> = ['Operasional', 'Kontrol'];
const FINANCE_INVALIDATE_KEYS: QueryKey[] = [['me'], ['finance'], ['payroll']];
const INVENTORY_INVALIDATE_KEYS: QueryKey[] = [['me'], ['inventory']];
const ATTENDANCE_INVALIDATE_KEYS: QueryKey[] = [['me'], ['attendance'], ['payroll']];
const PRINTER_INVALIDATE_KEYS: QueryKey[] = [['me'], ['printer']];

const props = defineProps<{
  me: MeResponse;
}>();

const emit = defineEmits<{
  navigate: [to: string];
  signedOut: [];
}>();

const sidebarId = useId();
const queryClient = useQueryClient();
const route = useRoute();
const pathname = computed(() => route.path);

const collapsed = ref(false);
const mobileOpen = ref(false);
const paletteOpen = ref(false);
const signingOut = ref(false);
const isTabVisible = ref(
  typeof document === 'undefined' || document.visibilityState !== 'hidden',
);
const liveStatus = ref<LiveFeedStatus>({
  status: 'idle',
  errorMessage: null,
});

const mobileTriggerRef = ref<HTMLButtonElement | null>(null);
const mobileCloseRef = ref<HTMLButtonElement | null>(null);

const visibleNav = computed(() =>
  NAV_ENTRIES.filter((entry) => {
    if (entry.ownerOnly) return props.me.role === 'owner';
    if (!entry.module) return true;
    return hasPermission(props.me.permissions, entry.module, 'view');
  }),
);

const groupedNav = computed(() =>
  NAV_GROUPS.map((group) => ({
    group,
    entries: visibleNav.value.filter((item) => item.group === group),
  })).filter((g) => g.entries.length > 0),
);

const activeEntry = computed(
  () =>
    visibleNav.value.find((n) =>
      n.to === '/' ? pathname.value === '/' : pathname.value.startsWith(n.to),
    ) ?? visibleNav.value[0],
);

const headerTitle = computed(() =>
  pathname.value.startsWith('/profile')
    ? 'Profil & Ruang Kerja'
    : (activeEntry.value?.label ?? 'Ringkasan'),
);

const canFinance = computed(() => hasPermission(props.me.permissions, 'finance', 'view'));
const canInventory = computed(() => hasPermission(props.me.permissions, 'inventory', 'view'));
const canAttendance = computed(() => hasPermission(props.me.permissions, 'attendance', 'view'));
const canPrinter = computed(() => hasPermission(props.me.permissions, 'printer', 'view'));

const isFinanceRoute = computed(() => pathname.value.startsWith('/finance'));
const isInventoryRoute = computed(() => pathname.value.startsWith('/inventory'));
const isAttendanceRoute = computed(
  () => pathname.value.startsWith('/attendance') || pathname.value.startsWith('/payroll'),
);
const isPrinterRoute = computed(() => pathname.value.startsWith('/printer'));
const isDashboardRoute = computed(() => pathname.value === '/');

const primaryRealtimeFeed = computed<RealtimeFeed>(() => {
  if (isPrinterRoute.value && canPrinter.value) return 'erp:printer';
  if (isInventoryRoute.value && canInventory.value) return 'erp:inventory';
  if (isAttendanceRoute.value && canAttendance.value) return 'erp:attendance';
  if (isFinanceRoute.value && canFinance.value) return 'erp:finance';
  if (canFinance.value) return 'erp:finance';
  if (canInventory.value) return 'erp:inventory';
  return 'erp:attendance';
});

const financeFeedEnabled = computed(
  () =>
    isTabVisible.value &&
    canFinance.value &&
    (isFinanceRoute.value || (isDashboardRoute.value && primaryRealtimeFeed.value === 'erp:finance')),
);
const inventoryFeedEnabled = computed(
  () =>
    isTabVisible.value &&
    canInventory.value &&
    (isInventoryRoute.value ||
      (isDashboardRoute.value && primaryRealtimeFeed.value === 'erp:inventory')),
);
const attendanceFeedEnabled = computed(
  () =>
    isTabVisible.value &&
    canAttendance.value &&
    (isAttendanceRoute.value ||
      (isDashboardRoute.value && primaryRealtimeFeed.value === 'erp:attendance')),
);
const printerFeedEnabled = computed(
  () => isTabVisible.value && canPrinter.value && isPrinterRoute.value,
);

const anyRealtimeFeedEnabled = computed(
  () =>
    financeFeedEnabled.value ||
    inventoryFeedEnabled.value ||
    attendanceFeedEnabled.value ||
    printerFeedEnabled.value,
);

useErpRealtime({
  feed: 'erp:finance',
  enabled: financeFeedEnabled,
  queryKeysToInvalidate: FINANCE_INVALIDATE_KEYS,
  onStatusChange: (next) => {
    if (financeFeedEnabled.value) liveStatus.value = next;
  },
});

useErpRealtime({
  feed: 'erp:inventory',
  enabled: inventoryFeedEnabled,
  queryKeysToInvalidate: INVENTORY_INVALIDATE_KEYS,
  onStatusChange: (next) => {
    if (inventoryFeedEnabled.value) liveStatus.value = next;
  },
});

useErpRealtime({
  feed: 'erp:attendance',
  enabled: attendanceFeedEnabled,
  queryKeysToInvalidate: ATTENDANCE_INVALIDATE_KEYS,
  onStatusChange: (next) => {
    if (attendanceFeedEnabled.value) liveStatus.value = next;
  },
});

useErpRealtime({
  feed: 'erp:printer',
  enabled: printerFeedEnabled,
  queryKeysToInvalidate: PRINTER_INVALIDATE_KEYS,
  onStatusChange: (next) => {
    if (printerFeedEnabled.value) liveStatus.value = next;
  },
});

watch(
  anyRealtimeFeedEnabled,
  (enabled) => {
    if (!enabled) {
      liveStatus.value = { status: 'idle', errorMessage: null };
    }
  },
  { immediate: true },
);

const onVisibilityChange = () => {
  isTabVisible.value = document.visibilityState !== 'hidden';
};

const onGlobalKey = (e: KeyboardEvent) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    paletteOpen.value = !paletteOpen.value;
  }
};

onMounted(() => {
  if (typeof document !== 'undefined') {
    document.addEventListener('visibilitychange', onVisibilityChange);
  }
  window.addEventListener('keydown', onGlobalKey);
});

onUnmounted(() => {
  if (typeof document !== 'undefined') {
    document.removeEventListener('visibilitychange', onVisibilityChange);
  }
  window.removeEventListener('keydown', onGlobalKey);
});

watch(mobileOpen, (isOpen, _prev, onCleanup) => {
  if (!isOpen) return;
  const t = window.setTimeout(() => mobileCloseRef.value?.focus(), 10);
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      mobileOpen.value = false;
      mobileTriggerRef.value?.focus();
    }
  };
  window.addEventListener('keydown', onKey);
  onCleanup(() => {
    window.clearTimeout(t);
    window.removeEventListener('keydown', onKey);
  });
});

function isRouteActive(to: string): boolean {
  return to === '/' ? pathname.value === '/' : pathname.value.startsWith(to);
}

function closeMobileDrawer(restoreFocus = false) {
  mobileOpen.value = false;
  if (restoreFocus) {
    mobileTriggerRef.value?.focus();
  }
}

async function handleSignOut() {
  signingOut.value = true;
  try {
    await authClient.signOut();
  } finally {
    clearAccessTokenCache();
    queryClient.clear();
    signingOut.value = false;
    emit('signedOut');
  }
}

const realtimePillLabel = computed(() => {
  switch (liveStatus.value.status) {
    case 'live':
      return 'Realtime Aktif';
    case 'connecting':
      return 'Menghubungkan';
    case 'stale':
      return 'Menyegarkan';
    case 'error':
      return 'Realtime Terputus';
    default:
      return 'Siaga';
  }
});

const employeeInitials = computed(() => props.me.employee.full_name.slice(0, 2).toUpperCase());
</script>

<template>
  <div class="flex min-h-screen bg-canvas text-text-primary">
    <!-- Desktop persistent collapsible sidebar -->
    <aside
      :id="sidebarId"
      aria-label="Navigasi utama"
      class="hidden shrink-0 flex-col border-r border-border bg-surface lg:flex"
      :class="collapsed ? 'w-[68px]' : 'w-[240px]'"
    >
      <div class="flex h-14 items-center justify-between border-b border-border px-3">
        <RouterLink to="/" class="flex min-w-0 items-center gap-2.5">
          <img
            src="/logo.webp"
            alt="Logo MyEkalliptus"
            width="28"
            height="28"
            decoding="async"
            class="h-7 w-7 shrink-0 rounded-md border border-border bg-white p-0.5 object-contain"
          />
          <div v-if="!collapsed" class="min-w-0">
            <span class="block truncate font-display text-sm font-bold text-text-primary">
              MyEkalliptus
            </span>
            <span class="block truncate text-[11px] font-medium text-text-secondary">
              ERP Command Center
            </span>
          </div>
        </RouterLink>

        <button
          type="button"
          :aria-expanded="!collapsed"
          :aria-controls="sidebarId"
          :aria-label="collapsed ? 'Perluas sidebar' : 'Ciutkan sidebar'"
          class="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong"
          @click="collapsed = !collapsed"
        >
          <PanelLeftOpen v-if="collapsed" class="h-4 w-4" aria-hidden="true" />
          <PanelLeftClose v-else class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <nav class="flex-1 overflow-y-auto px-2 py-3">
        <div v-for="section in groupedNav" :key="section.group" class="space-y-1">
          <p
            v-if="!collapsed"
            class="px-3 pt-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-text-secondary"
          >
            {{ section.group }}
          </p>
          <div v-else class="my-2 border-t border-border" aria-hidden="true" />

          <ul class="space-y-0.5">
            <li v-for="entry in section.entries" :key="entry.to">
              <RouterLink
                :to="entry.to"
                :aria-current="isRouteActive(entry.to) ? 'page' : undefined"
                :title="collapsed ? entry.label : undefined"
                class="relative flex items-center gap-3 rounded-md px-3 py-2 text-sm font-medium"
                :class="[
                  collapsed ? 'justify-center px-2' : '',
                  isRouteActive(entry.to)
                    ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
                    : 'text-text-secondary hover:bg-surface-subtle hover:text-text-primary',
                ]"
              >
                <span
                  v-if="isRouteActive(entry.to)"
                  aria-hidden="true"
                  class="absolute left-0 top-1.5 bottom-1.5 w-1 rounded-r bg-accent"
                />
                <component :is="entry.icon" class="h-4 w-4 shrink-0" aria-hidden="true" />
                <span v-if="!collapsed" class="truncate">{{ entry.label }}</span>
              </RouterLink>
            </li>
          </ul>
        </div>
      </nav>

      <div class="border-t border-border p-2">
        <RouterLink
          to="/profile"
          :aria-label="`Buka profil ${me.employee.full_name}`"
          :aria-current="pathname.startsWith('/profile') ? 'page' : undefined"
          class="block rounded-md p-2 transition-colors"
          :class="
            pathname.startsWith('/profile')
              ? 'bg-accent-soft text-[#115E59] dark:text-[#34D399]'
              : 'hover:bg-surface-subtle'
          "
        >
          <div v-if="!collapsed" class="flex items-center gap-2.5">
            <img
              v-if="me.employee.avatar_url"
              :src="me.employee.avatar_url"
              :alt="`Foto ${me.employee.full_name}`"
              width="32"
              height="32"
              class="h-8 w-8 shrink-0 rounded-full border border-border object-cover"
            />
            <span
              v-else
              class="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full border border-border bg-accent-soft text-[11px] font-bold text-[#115E59] dark:text-[#34D399]"
            >
              {{ employeeInitials }}
            </span>
            <div class="min-w-0 space-y-0.5 text-xs">
              <p class="truncate font-semibold text-text-primary">{{ me.employee.full_name }}</p>
              <p class="truncate text-text-secondary">
                {{ me.role_name }} ({{ me.employee.employee_code }})
              </p>
              <p
                v-if="me.employee.username"
                class="truncate text-text-secondary"
                title="Username untuk login"
              >
                @{{ me.employee.username }}
              </p>
              <p v-else class="truncate font-medium text-accent">Buka Profil &amp; Ruang Kerja</p>
            </div>
          </div>
          <img
            v-else-if="me.employee.avatar_url"
            :src="me.employee.avatar_url"
            :alt="`Foto ${me.employee.full_name}`"
            width="32"
            height="32"
            :title="me.employee.full_name"
            class="mx-auto h-8 w-8 rounded-full border border-border object-cover"
          />
          <p
            v-else
            class="text-center text-xs font-bold text-text-primary"
            :title="me.employee.full_name"
          >
            {{ employeeInitials }}
          </p>
        </RouterLink>
        <SidebarVersionTrigger :is-owner="me.role === 'owner'" :collapsed="collapsed" />
      </div>
    </aside>

    <!-- Mobile slide-over drawer -->
    <div v-if="mobileOpen" class="fixed inset-0 z-50 flex lg:hidden">
      <div
        class="fixed inset-0 bg-black/45"
        aria-hidden="true"
        @click="closeMobileDrawer(true)"
      />
      <aside
        role="dialog"
        aria-modal="true"
        aria-label="Menu navigasi"
        class="relative z-10 flex h-full w-64 flex-col border-r border-border bg-surface"
      >
        <div class="flex h-14 items-center justify-between border-b border-border px-4">
          <div class="flex items-center gap-2.5">
            <img
              src="/logo.webp"
              alt="Logo MyEkalliptus"
              width="28"
              height="28"
              decoding="async"
              class="h-7 w-7 rounded-md border border-border bg-white p-0.5 object-contain"
            />
            <span class="font-display text-sm font-bold text-text-primary">MyEkalliptus</span>
          </div>
          <button
            ref="mobileCloseRef"
            type="button"
            aria-label="Tutup menu"
            class="inline-flex h-11 w-11 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary"
            @click="closeMobileDrawer(true)"
          >
            <X class="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        <nav class="flex-1 overflow-y-auto px-3 py-3">
          <div v-for="section in groupedNav" :key="section.group" class="space-y-1">
            <p
              class="px-3 pt-3 pb-1 text-[11px] font-semibold uppercase tracking-wider text-text-secondary"
            >
              {{ section.group }}
            </p>
            <ul class="space-y-0.5">
              <li v-for="entry in section.entries" :key="entry.to">
                <RouterLink
                  :to="entry.to"
                  :aria-current="isRouteActive(entry.to) ? 'page' : undefined"
                  class="relative flex min-h-11 items-center gap-3 rounded-md px-3 py-2.5 text-sm font-medium"
                  :class="
                    isRouteActive(entry.to)
                      ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
                      : 'text-text-secondary hover:bg-surface-subtle hover:text-text-primary'
                  "
                  @click="closeMobileDrawer(false)"
                >
                  <span
                    v-if="isRouteActive(entry.to)"
                    aria-hidden="true"
                    class="absolute left-0 top-2 bottom-2 w-1 rounded-r bg-accent"
                  />
                  <component :is="entry.icon" class="h-4 w-4 shrink-0" aria-hidden="true" />
                  <span class="truncate">{{ entry.label }}</span>
                </RouterLink>
              </li>
            </ul>
          </div>
        </nav>

        <div class="border-t border-border p-3">
          <RouterLink
            to="/profile"
            :aria-current="pathname.startsWith('/profile') ? 'page' : undefined"
            class="flex min-h-11 items-center gap-2.5 rounded-md p-2 text-xs"
            :class="
              pathname.startsWith('/profile')
                ? 'bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                : 'hover:bg-surface-subtle'
            "
            @click="closeMobileDrawer(false)"
          >
            <img
              v-if="me.employee.avatar_url"
              :src="me.employee.avatar_url"
              :alt="`Foto ${me.employee.full_name}`"
              width="32"
              height="32"
              class="h-8 w-8 shrink-0 rounded-full border border-border object-cover"
            />
            <span
              v-else
              class="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-full border border-border bg-accent-soft text-[11px] font-bold text-[#115E59] dark:text-[#34D399]"
            >
              {{ employeeInitials }}
            </span>
            <div class="min-w-0">
              <p class="truncate font-semibold text-text-primary">{{ me.employee.full_name }}</p>
              <p class="truncate text-text-secondary">
                {{ me.role_name }} ({{ me.employee.employee_code }}) · Profil
              </p>
            </div>
          </RouterLink>
          <SidebarVersionTrigger
            :is-owner="me.role === 'owner'"
            :collapsed="false"
            class="min-h-11"
          />
          <div class="mt-2">
            <DownloadAppButton variant="drawer" />
          </div>
        </div>
      </aside>
    </div>

    <div class="flex min-w-0 flex-1 flex-col">
      <header
        class="sticky top-0 z-30 flex h-14 items-center justify-between gap-3 border-b border-border bg-surface px-4 sm:px-6"
      >
        <div class="flex min-w-0 items-center gap-3">
          <button
            ref="mobileTriggerRef"
            type="button"
            aria-label="Buka menu navigasi"
            :aria-expanded="mobileOpen"
            class="inline-flex h-11 w-11 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary lg:hidden"
            @click="mobileOpen = true"
          >
            <Menu class="h-4 w-4" aria-hidden="true" />
          </button>
          <div class="min-w-0">
            <h1 class="truncate font-display text-base font-bold text-text-primary">
              {{ headerTitle }}
            </h1>
          </div>
        </div>

        <div class="flex items-center gap-2">
          <button
            type="button"
            class="hidden h-9 items-center gap-2 rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-medium text-text-primary hover:border-accent sm:inline-flex"
            @click="paletteOpen = true"
          >
            <Command class="h-3.5 w-3.5 text-text-secondary" aria-hidden="true" />
            <span>Cari Modul</span>
            <kbd
              class="rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[10px] text-text-secondary"
            >
              Ctrl+K
            </kbd>
          </button>

          <div
            :title="liveStatus.errorMessage || `Realtime Live (${primaryRealtimeFeed})`"
            class="hidden items-center gap-1.5 rounded-full border border-border bg-surface-subtle px-2.5 py-1 text-xs font-medium text-text-primary md:inline-flex"
          >
            <Radio
              class="h-3.5 w-3.5"
              :class="
                liveStatus.status === 'live'
                  ? 'text-[#15803D] dark:text-[#22C55E]'
                  : liveStatus.status === 'error'
                    ? 'text-[#991B1B] dark:text-[#FCA5A5]'
                    : 'text-text-secondary'
              "
              aria-hidden="true"
            />
            <span>{{ realtimePillLabel }}</span>
          </div>

          <div class="hidden sm:block">
            <DownloadAppButton variant="header" />
          </div>

          <NotificationsBell />

          <ThemeToggleButton />

          <button
            type="button"
            :disabled="signingOut"
            aria-label="Keluar sesi"
            class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle disabled:opacity-50 sm:h-9"
            @click="() => void handleSignOut()"
          >
            <LogOut class="h-3.5 w-3.5" aria-hidden="true" />
            <span class="hidden sm:inline">{{ signingOut ? 'Keluar...' : 'Keluar' }}</span>
          </button>
        </div>
      </header>

      <main class="mx-auto w-full max-w-[1440px] flex-1 p-4 pb-24 sm:p-6 sm:pb-24 lg:pb-6">
        <slot />
      </main>
    </div>

    <!-- Mobile-web fixed bottom navbar dengan tombol Fingerprint Absensi di tengah -->
    <nav
      aria-label="Navigasi cepat mobile"
      class="fixed inset-x-3 bottom-3 z-40 flex h-16 items-center justify-between rounded-2xl border border-border-strong bg-surface px-2 shadow-lg lg:hidden"
    >
      <RouterLink
        to="/"
        class="flex h-12 flex-1 flex-col items-center justify-center rounded-xl text-[11px] font-medium"
        :class="
          pathname === '/'
            ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
            : 'text-text-secondary hover:text-text-primary'
        "
      >
        <LayoutDashboard class="h-4 w-4" aria-hidden="true" />
        <span class="mt-0.5 truncate">Ringkasan</span>
      </RouterLink>

      <RouterLink
        v-if="canFinance"
        to="/finance"
        class="flex h-12 flex-1 flex-col items-center justify-center rounded-xl text-[11px] font-medium"
        :class="
          pathname.startsWith('/finance')
            ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
            : 'text-text-secondary hover:text-text-primary'
        "
      >
        <Store class="h-4 w-4" aria-hidden="true" />
        <span class="mt-0.5 truncate">Kasir</span>
      </RouterLink>
      <div v-else class="flex-1" aria-hidden="true" />

      <div class="px-1.5">
        <RouterLink
          v-if="canAttendance"
          to="/attendance"
          aria-label="Absensi Sidik Jari & Wajah"
          :aria-current="pathname.startsWith('/attendance') ? 'page' : undefined"
          class="flex h-12 w-12 items-center justify-center rounded-full shadow-md transition-transform active:scale-95"
          :class="
            pathname.startsWith('/attendance')
              ? 'bg-accent text-on-accent ring-4 ring-accent/25'
              : 'bg-accent text-on-accent hover:bg-accent-hover'
          "
        >
          <Fingerprint class="h-6 w-6" aria-hidden="true" />
        </RouterLink>
        <button
          v-else
          type="button"
          aria-label="Buka menu navigasi"
          class="flex h-12 w-12 items-center justify-center rounded-full bg-accent text-on-accent shadow-md"
          @click="mobileOpen = true"
        >
          <Menu class="h-5 w-5" aria-hidden="true" />
        </button>
      </div>

      <RouterLink
        v-if="canInventory"
        to="/inventory"
        class="flex h-12 flex-1 flex-col items-center justify-center rounded-xl text-[11px] font-medium"
        :class="
          pathname.startsWith('/inventory')
            ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
            : 'text-text-secondary hover:text-text-primary'
        "
      >
        <Boxes class="h-4 w-4" aria-hidden="true" />
        <span class="mt-0.5 truncate">Stok</span>
      </RouterLink>
      <RouterLink
        v-else
        to="/profile"
        class="flex h-12 flex-1 flex-col items-center justify-center rounded-xl text-[11px] font-medium"
        :class="
          pathname.startsWith('/profile')
            ? 'bg-accent-soft font-semibold text-[#115E59] dark:text-[#34D399]'
            : 'text-text-secondary hover:text-text-primary'
        "
      >
        <Users class="h-4 w-4" aria-hidden="true" />
        <span class="mt-0.5 truncate">Profil</span>
      </RouterLink>

      <button
        type="button"
        aria-label="Menu modul lainnya"
        class="flex h-12 flex-1 flex-col items-center justify-center rounded-xl text-[11px] font-medium text-text-secondary hover:text-text-primary"
        @click="mobileOpen = true"
      >
        <Menu class="h-4 w-4" aria-hidden="true" />
        <span class="mt-0.5 truncate">Menu</span>
      </button>
    </nav>

    <CommandPalette
      v-if="paletteOpen"
      :open="paletteOpen"
      :me="me"
      @close="paletteOpen = false"
      @navigate="(to) => emit('navigate', to)"
    />

    <AppVersionWatcher :is-owner="me.role === 'owner'" />
  </div>
</template>
