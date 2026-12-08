<script setup lang="ts">
import { useQuery } from '@tanstack/vue-query';
import { Download, Smartphone, X } from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import { erpApi } from '../lib/api.ts';
import { formatDateId } from '../lib/format.ts';
import { formatFileSizeMb } from './AppVersionWidgets.ts';
import { StatusBadge } from './statusBadge.ts';

const props = defineProps<{
  open: boolean;
}>();

const emit = defineEmits<{
  close: [];
}>();

const titleId = useId();
const dialogRef = ref<HTMLDivElement | null>(null);
let previousFocus: HTMLElement | null = null;

const androidQuery = useQuery({
  queryKey: ['app', 'version', 'android', 'download'],
  queryFn: () => erpApi.app.checkVersion('android', '0.0.0', 0),
  enabled: computed(() => props.open),
  staleTime: 60_000,
  retry: false,
});

watch(
  () => props.open,
  (isOpen, _prev, onCleanup) => {
    if (!isOpen) return;
    previousFocus = document.activeElement as HTMLElement | null;
    const focusTimer = window.setTimeout(() => {
      dialogRef.value?.focus();
    }, 15);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        emit('close');
      }
    };
    window.addEventListener('keydown', onKeyDown);
    onCleanup(() => {
      window.clearTimeout(focusTimer);
      window.removeEventListener('keydown', onKeyDown);
      previousFocus?.focus();
      previousFocus = null;
    });
  },
  { immediate: true },
);

const latest = computed(() => androidQuery.data.value?.latest ?? null);
const sizeLabel = computed(() => formatFileSizeMb(latest.value?.file_size_bytes));
const canDownloadApk = computed(() =>
  Boolean(
    latest.value &&
      (latest.value.has_apk ||
        (latest.value.download_url &&
          latest.value.download_url.includes('/api/app/download/android'))),
  ),
);
const apkHref = computed(() => {
  if (!latest.value) return erpApi.app.androidDownloadHref();
  if (canDownloadApk.value) return erpApi.app.androidDownloadHref(latest.value.build_number);
  return latest.value.download_url ?? erpApi.app.androidDownloadHref();
});
</script>

<template>
  <div v-if="open" class="fixed inset-0 z-50 flex items-center justify-center p-4">
    <div class="fixed inset-0 bg-black/55" aria-hidden="true" @click="emit('close')" />
    <div
      ref="dialogRef"
      role="dialog"
      aria-modal="true"
      :aria-labelledby="titleId"
      tabindex="-1"
      class="relative z-10 w-full max-w-md space-y-4 rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
    >
      <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
        <div class="flex min-w-0 items-start gap-3">
          <div
            class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-[#115E59] dark:text-[#34D399]"
          >
            <Smartphone class="h-5 w-5" aria-hidden="true" />
          </div>
          <div class="min-w-0 space-y-0.5">
            <h3 :id="titleId" class="font-display text-base font-bold text-text-primary">
              Download Aplikasi Android
            </h3>
            <p class="text-xs text-text-secondary">
              MyEkalliptus Mobile APK resmi untuk perangkat Android
            </p>
          </div>
        </div>
        <button
          type="button"
          aria-label="Tutup dialog download aplikasi"
          class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
          @click="emit('close')"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <div
        v-if="androidQuery.isLoading.value"
        class="rounded-lg border border-border bg-surface-subtle p-4 text-xs text-text-secondary"
      >
        Memuat informasi rilis Android terbaru...
      </div>

      <div
        v-else-if="androidQuery.isError.value"
        role="alert"
        class="rounded-lg border border-[#FECACA] bg-danger-soft p-3.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
      >
        Gagal memuat info APK:
        {{
          androidQuery.error.value instanceof Error
            ? androidQuery.error.value.message
            : 'Koneksi bermasalah.'
        }}
      </div>

      <div v-else-if="latest" class="space-y-3">
        <div class="space-y-2 rounded-lg border border-border bg-surface-subtle p-3.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="font-mono text-xs font-bold text-text-primary">
              v{{ latest.version }} (Build {{ latest.build_number }})
            </span>
            <div class="flex items-center gap-1.5">
              <StatusBadge v-if="sizeLabel" tone="accent" :label="sizeLabel" />
              <StatusBadge tone="info" label="Android APK" />
            </div>
          </div>
          <p class="text-xs font-semibold text-text-primary">{{ latest.title }}</p>
          <p class="text-[11px] text-text-secondary">
            Dirilis {{ formatDateId(latest.published_at) }}
          </p>
          <p
            v-if="latest.file_sha256"
            :title="latest.file_sha256"
            class="font-mono text-[11px] text-text-secondary"
          >
            SHA-256: {{ latest.file_sha256.slice(0, 16) }}...
          </p>
        </div>

        <div
          v-if="latest.changelog.length > 0"
          class="max-h-40 space-y-1.5 overflow-y-auto pr-1"
        >
          <p class="text-[11px] font-semibold uppercase tracking-wider text-text-secondary">
            Pembaruan pada versi ini
          </p>
          <ul class="space-y-1">
            <li
              v-for="(item, idx) in latest.changelog"
              :key="`dl-${idx}`"
              class="flex items-start gap-2 text-xs text-text-primary"
            >
              <span
                class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
                aria-hidden="true"
              />
              <span>{{ item }}</span>
            </li>
          </ul>
        </div>

        <div
          class="space-y-1 rounded-lg border border-border bg-canvas/60 px-3 py-2.5 text-[11px] text-text-secondary"
        >
          <p class="font-semibold text-text-primary">Cara pasang singkat di Android:</p>
          <p>1. Unduh file APK hingga selesai di ponsel Android Anda.</p>
          <p>2. Ketuk file APK tersebut lalu izinkan instalasi aplikasi jika diminta sistem.</p>
        </div>
      </div>

      <p v-else class="text-xs text-text-secondary">
        Belum ada rilis Android yang dipublikasikan.
      </p>

      <div class="flex flex-wrap items-center justify-end gap-2 border-t border-border pt-3">
        <button
          type="button"
          class="inline-flex h-11 items-center justify-center rounded-md border border-border-strong bg-surface px-4 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9"
          @click="emit('close')"
        >
          Tutup
        </button>
        <a
          v-if="latest && canDownloadApk"
          :href="apkHref"
          download
          class="inline-flex h-11 items-center justify-center gap-1.5 rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
        >
          <Download class="h-3.5 w-3.5" aria-hidden="true" />
          Download APK Android
        </a>
        <span
          v-else
          class="inline-flex h-11 items-center rounded-md border border-border bg-surface-subtle px-3 text-xs font-medium text-text-secondary sm:h-9"
        >
          APK sedang disiapkan
        </span>
      </div>
    </div>
  </div>
</template>
