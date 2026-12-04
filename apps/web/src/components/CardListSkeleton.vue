<script setup lang="ts">
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    count?: number;
    label?: string;
  }>(),
  {
    count: 4,
    label: 'Memuat daftar data...',
  },
);
</script>

<template>
  <div role="status" aria-live="polite" :aria-label="label" class="space-y-2.5">
    <div
      v-for="idx in count"
      :key="idx"
      class="flex items-center justify-between gap-3 rounded-lg border border-border bg-surface p-3.5"
    >
      <div class="min-w-0 flex-1 space-y-2">
        <SkeletonBlock class="h-4 w-44 max-w-full" />
        <SkeletonBlock class="h-3 w-64 max-w-full" />
      </div>
      <SkeletonBlock class="h-6 w-20 shrink-0 rounded-full" />
    </div>
    <p class="sr-only">{{ label }}</p>
  </div>
</template>
