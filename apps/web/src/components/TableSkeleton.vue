<script setup lang="ts">
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    columns?: number;
    rows?: number;
    showToolbar?: boolean;
    label?: string;
  }>(),
  {
    columns: 5,
    rows: 6,
    showToolbar: true,
    label: 'Memuat tabel data...',
  },
);
</script>

<template>
  <div
    role="status"
    aria-live="polite"
    :aria-label="label"
    class="space-y-4 rounded-lg border border-border bg-surface p-4"
  >
    <div v-if="showToolbar" class="flex flex-wrap items-center justify-between gap-3">
      <SkeletonBlock class="h-9 w-full max-w-xs" />
      <div class="flex items-center gap-2">
        <SkeletonBlock class="h-9 w-28" />
        <SkeletonBlock class="h-9 w-24" />
      </div>
    </div>

    <div class="space-y-2.5">
      <div
        class="grid gap-3 border-b border-border pb-2.5"
        :style="{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }"
      >
        <SkeletonBlock v-for="c in columns" :key="c" class="h-3.5 w-3/4" />
      </div>

      <div
        v-for="r in rows"
        :key="r"
        class="grid gap-3 border-b border-border/60 py-2 last:border-b-0"
        :style="{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }"
      >
        <SkeletonBlock
          v-for="c in columns"
          :key="c"
          :class="['h-4', c === 1 ? 'w-11/12' : c === columns ? 'ml-auto w-16' : 'w-4/5']"
        />
      </div>
    </div>
    <p class="text-xs font-medium text-text-secondary">{{ label }}</p>
  </div>
</template>
