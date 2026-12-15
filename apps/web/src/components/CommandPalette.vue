<script setup lang="ts">
import { hasPermission } from '@ekalliptus/contracts';
import {
  ArrowRight,
  Boxes,
  Briefcase,
  Cpu,
  FileSpreadsheet,
  FileText,
  Fingerprint,
  LayoutDashboard,
  Printer,
  Search,
  ShieldCheck,
  ShoppingBag,
  Store,
  Users,
  Wrench,
  X,
} from 'lucide-vue-next';
import { computed, onUnmounted, ref, useId, watch, type Component } from 'vue';
import type { MeResponse } from '../lib/api.ts';

interface PaletteItem {
  id: string;
  group: string;
  label: string;
  hint: string;
  path: string;
  icon: Component;
}

const props = defineProps<{
  open: boolean;
  me: MeResponse;
}>();

const emit = defineEmits<{
  close: [];
  navigate: [to: string];
}>();

const inputId = useId();
const inputRef = ref<HTMLInputElement | null>(null);
const query = ref('');
const activeIndex = ref(0);
let previousFocus: HTMLElement | null = null;
let focusTimer: number | null = null;

const items = computed<PaletteItem[]>(() => {
  const perms = props.me.permissions;
  const list: PaletteItem[] = [
    {
      id: 'nav-home',
      group: 'Navigasi',
      label: 'Ringkasan Ekosistem',
      hint: 'Arus kas, stok kritis, dan antrean persetujuan',
      path: '/',
      icon: LayoutDashboard,
    },
    {
      id: 'nav-profile',
      group: 'Navigasi',
      label: 'Profil & Ruang Kerja',
      hint: 'Identitas akun, ringkasan role, slip gaji & matriks hak akses',
      path: '/profile',
      icon: Users,
    },
  ];
  if (hasPermission(perms, 'finance', 'view')) {
    list.push({
      id: 'nav-finance',
      group: 'Navigasi',
      label: 'Kasir / POS & Penjualan',
      hint: 'Transaksi kasir, keranjang, diskon, PPN, struk & laporan',
      path: '/finance',
      icon: Store,
    });
  }
  if (hasPermission(perms, 'inventory', 'view')) {
    list.push({
      id: 'nav-inventory',
      group: 'Navigasi',
      label: 'Inventaris & Supply Chain',
      hint: 'Stok gudang, katalog SKU, mutasi, supplier & PO',
      path: '/inventory',
      icon: Boxes,
    });
  }
  if (hasPermission(perms, 'attendance', 'view')) {
    list.push({
      id: 'nav-attendance',
      group: 'Navigasi',
      label: 'Absensi & Geofence',
      hint: 'Clock-in/out GPS + scan wajah, jam aktif & pengajuan izin',
      path: '/attendance',
      icon: Fingerprint,
    });
  }
  if (hasPermission(perms, 'payroll', 'view')) {
    list.push({
      id: 'nav-payroll',
      group: 'Navigasi',
      label: 'Payroll & Slip Gaji',
      hint: 'Kalkulasi periode gaji, approval, posting kas & slip PDF',
      path: '/payroll',
      icon: FileSpreadsheet,
    });
  }
  if (hasPermission(perms, 'portfolio', 'view')) {
    list.push({
      id: 'nav-portfolio',
      group: 'Navigasi',
      label: 'Portofolio Web',
      hint: 'Upload & kelola katalog project untuk web ekalliptus.com',
      path: '/portfolio',
      icon: Briefcase,
    });
  }
  if (hasPermission(perms, 'blog', 'view')) {
    list.push({
      id: 'nav-blog',
      group: 'Navigasi',
      label: 'Blog & Artikel',
      hint: 'Tulis, edit rich HTML, & publikasikan artikel ekalliptus.com/id/blog',
      path: '/blog',
      icon: FileText,
    });
  }
  if (props.me.role === 'owner') {
    list.push({
      id: 'nav-website-orders',
      group: 'Navigasi',
      label: 'Pesanan Website',
      hint: 'Pesanan masuk dari form ekalliptus.com & follow-up WhatsApp',
      path: '/website-orders',
      icon: ShoppingBag,
    });
  }
  if (hasPermission(perms, 'finance', 'view')) {
    list.push({
      id: 'nav-work-orders',
      group: 'Navigasi',
      label: 'Servis & Work Order',
      hint: 'Unit servis yang diterima, diagnosa, dan penagihannya',
      path: '/work-orders',
      icon: Wrench,
    });
  }
  if (hasPermission(perms, 'printer', 'view')) {
    list.push({
      id: 'nav-printer',
      group: 'Navigasi',
      label: 'Smart Printer',
      hint: 'Antrean cetak WA & manual, preview, approval HP Smart Tank 583 & kas',
      path: '/printer',
      icon: Printer,
    });
  }
  if (hasPermission(perms, 'ai', 'view')) {
    list.push({
      id: 'nav-ai',
      group: 'Kontrol',
      label: 'AI Management',
      hint: 'Provider, API key, prompt AI Konsultasi web & Auto-Fill Portofolio',
      path: '/ai',
      icon: Cpu,
    });
  }
  if (hasPermission(perms, 'rbac', 'view')) {
    list.push({
      id: 'nav-rbac',
      group: 'Kontrol',
      label: 'Akses, Role & Karyawan',
      hint: 'Matriks izin role dan direktori karyawan',
      path: '/rbac',
      icon: Users,
    });
  }
  if (hasPermission(perms, 'audit', 'view')) {
    list.push({
      id: 'nav-audit',
      group: 'Kontrol',
      label: 'Audit Trail Immutable',
      hint: 'Log aktivitas web, android, dan system beserta diff data',
      path: '/audit',
      icon: ShieldCheck,
    });
  }
  return list;
});

const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  if (!q) return items.value;
  return items.value.filter(
    (item) =>
      item.label.toLowerCase().includes(q) ||
      item.hint.toLowerCase().includes(q) ||
      item.group.toLowerCase().includes(q),
  );
});

watch(
  () => props.open,
  (isOpen, _prev, onCleanup) => {
    if (focusTimer !== null) {
      window.clearTimeout(focusTimer);
      focusTimer = null;
    }

    if (!isOpen) {
      if (previousFocus && previousFocus.isConnected) {
        previousFocus.focus();
      }
      previousFocus = null;
      return;
    }

    previousFocus = document.activeElement as HTMLElement | null;
    query.value = '';
    activeIndex.value = 0;
    focusTimer = window.setTimeout(() => {
      inputRef.value?.focus();
    }, 10);

    const onWindowKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        emit('close');
      }
    };
    window.addEventListener('keydown', onWindowKeyDown);
    onCleanup(() => {
      window.removeEventListener('keydown', onWindowKeyDown);
    });
  },
  { immediate: true, flush: 'post' },
);

watch(
  () => filtered.value.length,
  (len) => {
    if (activeIndex.value >= len) {
      activeIndex.value = Math.max(0, len - 1);
    }
  },
);

onUnmounted(() => {
  if (focusTimer !== null) {
    window.clearTimeout(focusTimer);
    focusTimer = null;
  }
  if (previousFocus && previousFocus.isConnected) {
    previousFocus.focus();
  }
  previousFocus = null;
});

function selectItem(path: string): void {
  emit('navigate', path);
  emit('close');
}

function handleDialogKeyDown(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    e.preventDefault();
    emit('close');
    return;
  }
  if (e.key === 'ArrowDown') {
    e.preventDefault();
    activeIndex.value = filtered.value.length
      ? (activeIndex.value + 1) % filtered.value.length
      : 0;
  } else if (e.key === 'ArrowUp') {
    e.preventDefault();
    activeIndex.value = filtered.value.length
      ? (activeIndex.value - 1 + filtered.value.length) % filtered.value.length
      : 0;
  } else if (e.key === 'Enter' && filtered.value[activeIndex.value]) {
    e.preventDefault();
    selectItem(filtered.value[activeIndex.value]!.path);
  }
}
</script>

<template>
  <div
    v-if="open"
    class="fixed inset-0 z-50 flex items-start justify-center px-4 pt-20 sm:pt-24"
  >
    <div class="fixed inset-0 bg-black/45" aria-hidden="true" @click="emit('close')" />
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Palet Perintah"
      class="relative z-10 w-full max-w-xl overflow-hidden rounded-xl border border-border-strong bg-surface text-text-primary"
      @keydown="handleDialogKeyDown"
    >
      <div class="flex items-center gap-2 border-b border-border px-4 py-3">
        <Search class="h-4 w-4 shrink-0 text-text-secondary" aria-hidden="true" />
        <label :for="inputId" class="sr-only">
          Cari modul atau perintah
        </label>
        <input
          :id="inputId"
          ref="inputRef"
          v-model="query"
          type="text"
          placeholder="Ketik nama modul (Keuangan, Stok, Absensi, Payroll, Audit)..."
          class="w-full bg-transparent text-sm text-text-primary placeholder:text-text-secondary focus:outline-none"
        />
        <button
          type="button"
          aria-label="Tutup palet perintah"
          class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded p-1 text-text-secondary hover:bg-surface-subtle hover:text-text-primary sm:h-8 sm:w-8"
          @click="emit('close')"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <ul class="max-h-80 overflow-y-auto p-2" role="listbox" aria-label="Daftar modul">
        <li v-if="filtered.length === 0" class="px-3 py-6 text-center text-xs text-text-secondary">
          Tidak ada modul yang cocok dengan kata kunci tersebut.
        </li>
        <li
          v-for="(item, idx) in filtered"
          v-else
          :key="item.id"
          role="option"
          :aria-selected="idx === activeIndex"
        >
          <button
            type="button"
            :class="[
              'flex w-full items-center justify-between gap-3 rounded-lg px-3 py-2.5 text-left',
              idx === activeIndex
                ? 'bg-accent-soft text-[#115E59] dark:text-[#34D399]'
                : 'text-text-primary hover:bg-surface-subtle',
            ]"
            @mouseenter="activeIndex = idx"
            @click="selectItem(item.path)"
          >
            <div class="flex min-w-0 items-center gap-3">
              <component :is="item.icon" class="h-4 w-4 shrink-0" aria-hidden="true" />
              <div class="min-w-0">
                <p class="truncate text-sm font-semibold">{{ item.label }}</p>
                <p
                  :class="[
                    'truncate text-xs',
                    idx === activeIndex
                      ? 'text-[#115E59] dark:text-[#B4C0B9]'
                      : 'text-text-secondary',
                  ]"
                >
                  {{ item.hint }}
                </p>
              </div>
            </div>
            <ArrowRight class="h-4 w-4 shrink-0" aria-hidden="true" />
          </button>
        </li>
      </ul>

      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border bg-surface-subtle/60 px-4 py-2 text-[11px] text-text-secondary">
        <span>Gunakan panah atas/bawah dan Enter untuk berpindah</span>
        <span>ESC untuk menutup</span>
      </div>
    </div>
  </div>
</template>
