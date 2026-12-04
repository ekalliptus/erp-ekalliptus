<script setup lang="ts">
import DashboardSkeleton from './DashboardSkeleton.vue';
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    label?: string;
  }>(),
  {
    label: 'Menyiapkan MyEkalliptus Command Center...',
  },
);
</script>

<template>
  <div
    role="status"
    aria-live="polite"
    :aria-label="label"
    class="flex min-h-screen bg-canvas text-text-primary"
  >
    <aside class="hidden w-[240px] shrink-0 flex-col border-r border-border bg-surface lg:flex">
      <div class="flex h-14 items-center gap-2.5 border-b border-border px-3">
        <SkeletonBlock class="h-7 w-7 rounded-md" />
        <div class="space-y-1.5">
          <SkeletonBlock class="h-3.5 w-24" />
          <SkeletonBlock class="h-2.5 w-28" />
        </div>
      </div>
      <div class="flex-1 space-y-2.5 p-3">
        <SkeletonBlock v-for="idx in 7" :key="idx" class="h-9 w-full" />
      </div>
      <div class="space-y-1.5 border-t border-border p-3">
        <SkeletonBlock class="h-3.5 w-32" />
        <SkeletonBlock class="h-3 w-24" />
      </div>
    </aside>

    <div class="flex min-w-0 flex-1 flex-col">
      <header class="flex h-14 items-center justify-between border-b border-border bg-surface px-4 sm:px-6">
        <SkeletonBlock class="h-5 w-36" />
        <div class="flex items-center gap-2">
          <SkeletonBlock class="hidden h-9 w-32 sm:block" />
          <SkeletonBlock class="h-9 w-9" />
          <SkeletonBlock class="h-9 w-20" />
        </div>
      </header>
      <main class="mx-auto w-full max-w-[1440px] flex-1 p-4 sm:p-6">
        <DashboardSkeleton :label="label" />
      </main>
    </div>
  </div>
</template>
