<script setup lang="ts">
import { Download, Sparkles, X } from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import type { AppVersionCheckResponse } from '../lib/api.ts';
import { formatDateId } from '../lib/format.ts';
import { StatusBadge } from './statusBadge.ts';

const props = defineProps<{
  open: boolean;
  result: AppVersionCheckResponse | null;
}>();

const emit = defineEmits<{
  later: [];
  update: [url?: string | null];
}>();

const titleId = useId();
const dialogRef = ref<HTMLDivElement | null>(null);
let previousFocus: HTMLElement | null = null;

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
        emit('later');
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

const latest = computed(() => props.result?.latest ?? null);
const releasesToShow = computed(() => {
  if (!latest.value) return [];
  return props.result && props.result.pending_releases.length > 0
    ? props.result.pending_releases
    : [latest.value];
});
</script>

<template>
  <div
    v-if="open && result && latest"
    class="fixed inset-0 z-50 flex items-center justify-center p-4"
  >
    <div class="fixed inset-0 bg-black/55" aria-hidden="true" @click="emit('later')" />
    <div
      ref="dialogRef"
      role="dialog"
      aria-modal="true"
      :aria-labelledby="titleId"
      tabindex="-1"
      class="relative z-10 w-full max-w-lg space-y-4 rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
    >
      <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
        <div class="flex min-w-0 items-start gap-3">
          <div
            class="flex h-10 w-10 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-[#115E59] dark:text-[#34D399]"
          >
            <Sparkles class="h-5 w-5" aria-hidden="true" />
          </div>
          <div class="min-w-0 space-y-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <StatusBadge tone="accent" label="Update Tersedia" />
              <StatusBadge v-if="latest.is_mandatory" tone="warning" label="Penting" />
            </div>
            <h3 :id="titleId" class="font-display text-base font-bold text-text-primary">
              Pembaruan Aplikasi MyEkalliptus
            </h3>
          </div>
        </div>
        <button
          type="button"
          aria-label="Tutup popup pembaruan"
          class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
          @click="emit('later')"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <div
        class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface-subtle px-3.5 py-2.5 text-xs"
      >
        <span class="font-mono font-bold text-text-primary">
          v{{ result.current_version }} -&gt; v{{ latest.version }} (Build {{ latest.build_number }})
        </span>
        <span class="text-text-secondary">{{ formatDateId(latest.published_at) }}</span>
      </div>

      <div class="max-h-64 space-y-2 overflow-y-auto pr-1">
        <p class="text-sm font-bold text-text-primary">{{ latest.title }}</p>
        <p class="text-xs font-semibold uppercase tracking-wider text-text-secondary">
          Changelog Pembaruan
        </p>
        <div v-for="rel in releasesToShow" :key="rel.id" class="space-y-1.5">
          <p
            v-if="releasesToShow.length > 1"
            class="pt-1 text-xs font-bold text-[#115E59] dark:text-[#34D399]"
          >
            v{{ rel.version }} (Build {{ rel.build_number }}) · {{ rel.title }}
          </p>
          <ul class="space-y-1.5">
            <li
              v-for="(item, idx) in rel.changelog"
              :key="`${rel.id}-${idx}`"
              class="flex items-start gap-2 text-xs text-text-primary"
            >
              <span
                class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
                aria-hidden="true"
              />
              <span class="leading-relaxed">{{ item }}</span>
            </li>
          </ul>
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-end gap-2 border-t border-border pt-3">
        <button
          type="button"
          class="inline-flex h-11 items-center justify-center rounded-md border border-border-strong bg-surface px-4 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9"
          @click="emit('later')"
        >
          Nanti
        </button>
        <button
          type="button"
          class="inline-flex h-11 items-center justify-center gap-1.5 rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
          @click="emit('update', latest.download_url)"
        >
          <Download class="h-3.5 w-3.5" aria-hidden="true" />
          Update
        </button>
      </div>
    </div>
  </div>
</template>
