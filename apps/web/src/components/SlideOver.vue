<script setup lang="ts">
import { X } from 'lucide-vue-next';
import { computed, nextTick, onUnmounted, ref, useId, watch } from 'vue';

defineOptions({ inheritAttrs: false });

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    subtitle?: string;
    wide?: boolean;
    size?: 'md' | 'lg' | 'xl';
  }>(),
  {
    subtitle: undefined,
    wide: false,
    size: undefined,
  },
);

const emit = defineEmits<{
  close: [];
}>();

const titleId = useId();
const panelRef = ref<HTMLDivElement | null>(null);
const contentRef = ref<HTMLDivElement | null>(null);

let previousFocus: HTMLElement | null = null;
let focusTimer: number | null = null;
let keyListenerActive = false;
let bodyLocked = false;
let previousBodyOverflow = '';

const maxWidthClass = computed(() => {
  if (props.size === 'xl') return 'max-w-3xl';
  if (props.size === 'lg' || props.wide) return 'max-w-2xl';
  return 'max-w-lg';
});

function getFocusableElements(): HTMLElement[] {
  const panel = panelRef.value;
  if (!panel) return [];
  const selector =
    'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
  return Array.from(panel.querySelectorAll<HTMLElement>(selector)).filter(
    (el) => el.offsetParent !== null || el === document.activeElement,
  );
}

function onKeyDown(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    e.preventDefault();
    emit('close');
    return;
  }

  if (e.key === 'Tab') {
    const focusables = getFocusableElements();
    if (focusables.length === 0) {
      e.preventDefault();
      panelRef.value?.focus();
      return;
    }
    const first = focusables[0];
    const last = focusables[focusables.length - 1];
    const active = document.activeElement as HTMLElement | null;

    if (e.shiftKey) {
      if (!active || active === first || !panelRef.value?.contains(active)) {
        e.preventDefault();
        last.focus();
      }
    } else if (!active || active === last || !panelRef.value?.contains(active)) {
      e.preventDefault();
      first.focus();
    }
  }
}

function lockBodyScroll(): void {
  if (typeof document === 'undefined' || bodyLocked) return;
  previousBodyOverflow = document.body.style.overflow;
  document.body.style.overflow = 'hidden';
  bodyLocked = true;
}

function unlockBodyScroll(): void {
  if (typeof document === 'undefined' || !bodyLocked) return;
  document.body.style.overflow = previousBodyOverflow;
  bodyLocked = false;
}

function cleanupOpenEffects(): void {
  if (focusTimer !== null) {
    window.clearTimeout(focusTimer);
    focusTimer = null;
  }
  if (keyListenerActive) {
    window.removeEventListener('keydown', onKeyDown);
    keyListenerActive = false;
  }
  unlockBodyScroll();
  if (previousFocus && previousFocus.isConnected) {
    previousFocus.focus();
  }
  previousFocus = null;
}

watch(
  () => props.open,
  async (isOpen) => {
    if (!isOpen) {
      cleanupOpenEffects();
      return;
    }

    if (typeof document !== 'undefined') {
      previousFocus = document.activeElement as HTMLElement | null;
    }
    lockBodyScroll();

    if (!keyListenerActive) {
      window.addEventListener('keydown', onKeyDown);
      keyListenerActive = true;
    }

    await nextTick();
    focusTimer = window.setTimeout(() => {
      focusTimer = null;
      const firstInput = contentRef.value?.querySelector<HTMLElement>(
        'input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled])',
      );
      (firstInput ?? panelRef.value)?.focus();
    }, 10);
  },
  { immediate: true },
);

onUnmounted(() => {
  cleanupOpenEffects();
});
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="fixed inset-0 z-50 flex justify-end">
      <div
        class="fixed inset-0 bg-black/45"
        aria-hidden="true"
        @click="emit('close')"
      />
      <div
        ref="panelRef"
        v-bind="$attrs"
        role="dialog"
        aria-modal="true"
        :aria-labelledby="titleId"
        tabindex="-1"
        :class="[
          'relative z-10 flex h-full w-full flex-col border-l border-border bg-surface text-text-primary outline-none',
          maxWidthClass,
        ]"
      >
        <div class="flex items-start justify-between gap-4 border-b border-border px-5 py-4">
          <div class="min-w-0">
            <h2 :id="titleId" class="text-base font-bold text-text-primary">
              {{ title }}
            </h2>
            <p v-if="subtitle" class="mt-0.5 text-xs text-text-secondary">
              {{ subtitle }}
            </p>
          </div>
          <button
            type="button"
            aria-label="Tutup panel"
            class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
            @click="emit('close')"
          >
            <X class="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
        <div ref="contentRef" class="flex-1 overflow-y-auto px-5 py-4">
          <slot />
        </div>
      </div>
    </div>
  </Teleport>
</template>
