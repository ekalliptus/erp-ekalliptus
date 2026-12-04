<script setup lang="ts">
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    count?: number;
    label?: string;
  }>(),
  {
    count: 4,
    label: 'Memuat daftar rekening kas...',
  },
);
</script>

<template>
  <div role="status" aria-live="polite" :aria-label="label" class="space-y-3">
    <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
      <div
        v-for="idx in count"
        :key="idx"
        class="space-y-2.5 rounded-lg border border-border bg-surface p-4"
      >
        <div class="flex items-center justify-between">
          <SkeletonBlock class="h-3 w-16" />
          <SkeletonBlock class="h-4 w-4 rounded-sm" />
        </div>
        <SkeletonBlock class="h-4 w-32" />
        <SkeletonBlock class="h-6 w-28" />
      </div>
    </div>
    <p class="sr-only">{{ label }}</p>
  </div>
</template>
