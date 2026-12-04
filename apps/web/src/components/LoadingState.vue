<script setup lang="ts">
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    label?: string;
  }>(),
  {
    label: 'Memuat data...',
  },
);
</script>

<template>
  <div
    role="status"
    aria-live="polite"
    :aria-label="label"
    class="space-y-3 rounded-lg border border-border bg-surface p-5"
  >
    <div class="flex items-center justify-between gap-3">
      <SkeletonBlock class="h-4 w-40" />
      <SkeletonBlock class="h-5 w-20 rounded-full" />
    </div>
    <SkeletonBlock class="h-16 w-full" />
    <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
      <SkeletonBlock class="h-10 w-full" />
      <SkeletonBlock class="h-10 w-full" />
    </div>
    <p class="text-xs font-medium text-text-secondary">{{ label }}</p>
  </div>
</template>
