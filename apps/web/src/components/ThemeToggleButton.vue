<script setup lang="ts">
import { Moon, Sun } from 'lucide-vue-next';
import { computed } from 'vue';
import { useTheme } from '../lib/theme.ts';

withDefaults(
  defineProps<{
    showLabel?: boolean;
    className?: string;
  }>(),
  {
    showLabel: false,
    className: '',
  },
);

const { theme, toggleTheme } = useTheme();
const isDark = computed(() => theme.value === 'dark');

function handleClick(e: MouseEvent): void {
  const target = e.currentTarget as HTMLButtonElement | null;
  if (!target) return;
  const rect = target.getBoundingClientRect();
  toggleTheme({
    x: rect.left + rect.width / 2,
    y: rect.top + rect.height / 2,
  });
}
</script>

<template>
  <button
    type="button"
    :aria-label="isDark ? 'Aktifkan mode terang' : 'Aktifkan mode gelap'"
    :aria-pressed="isDark"
    :class="[
      'ep-theme-toggle inline-flex h-11 items-center justify-center gap-2 rounded-md border border-border-strong bg-surface-subtle text-xs font-semibold text-text-primary hover:border-accent sm:h-9',
      showLabel ? 'px-3' : 'w-11 sm:w-9',
      className,
    ]"
    @click="handleClick"
  >
    <span class="relative h-4 w-4 shrink-0" aria-hidden="true">
      <Sun
        :class="[
          'ep-theme-icon absolute inset-0 h-4 w-4',
          isDark
            ? 'ep-theme-icon-active scale-100 rotate-0 opacity-100'
            : 'scale-[0.82] -rotate-[65deg] opacity-0',
        ]"
      />
      <Moon
        :class="[
          'ep-theme-icon absolute inset-0 h-4 w-4',
          !isDark
            ? 'ep-theme-icon-active scale-100 rotate-0 opacity-100'
            : 'scale-[0.82] rotate-[65deg] opacity-0',
        ]"
      />
    </span>
    <span v-if="showLabel">{{ isDark ? 'Mode Terang' : 'Mode Gelap' }}</span>
  </button>
</template>
