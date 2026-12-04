<script setup lang="ts">
import AccountCardsSkeleton from './AccountCardsSkeleton.vue';
import CardListSkeleton from './CardListSkeleton.vue';
import SkeletonBlock from './SkeletonBlock.vue';

withDefaults(
  defineProps<{
    label?: string;
  }>(),
  {
    label: 'Menghitung ringkasan ERP dan arus kas...',
  },
);
</script>

<template>
  <div role="status" aria-live="polite" :aria-label="label" class="space-y-6">
    <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-4">
      <div
        v-for="idx in 4"
        :key="idx"
        class="space-y-3 rounded-lg border border-border bg-surface p-4"
      >
        <SkeletonBlock class="h-3.5 w-28" />
        <SkeletonBlock class="h-7 w-36" />
        <SkeletonBlock class="h-3 w-24" />
      </div>
    </div>

    <div class="grid grid-cols-1 gap-6 xl:grid-cols-12">
      <div class="space-y-4 rounded-lg border border-border bg-surface p-5 xl:col-span-8">
        <div class="flex items-center justify-between gap-3">
          <div class="space-y-2">
            <SkeletonBlock class="h-4 w-48" />
            <SkeletonBlock class="h-3 w-64" />
          </div>
          <SkeletonBlock class="h-4 w-28" />
        </div>
        <SkeletonBlock class="h-44 w-full" />
        <AccountCardsSkeleton :count="2" :label="label" />
      </div>

      <div class="space-y-6 xl:col-span-4">
        <div class="space-y-3 rounded-lg border border-border bg-surface p-5">
          <SkeletonBlock class="h-4 w-40" />
          <CardListSkeleton :count="3" :label="label" />
        </div>
        <div class="space-y-3 rounded-lg border border-border bg-surface p-5">
          <SkeletonBlock class="h-4 w-36" />
          <SkeletonBlock class="h-10 w-full" />
          <SkeletonBlock class="h-10 w-full" />
        </div>
      </div>
    </div>
    <p class="sr-only">{{ label }}</p>
  </div>
</template>
