<script setup lang="ts">
import { computed } from 'vue';
import AccountCardsSkeleton from './AccountCardsSkeleton.vue';
import CardListSkeleton from './CardListSkeleton.vue';
import DashboardSkeleton from './DashboardSkeleton.vue';
import SkeletonBlock from './SkeletonBlock.vue';
import TableSkeleton from './TableSkeleton.vue';
import type { ModuleSkeletonVariant } from './skeletonTypes.ts';

const props = defineProps<{
  variant: ModuleSkeletonVariant;
  label?: string;
}>();

const resolvedLabel = computed(() => {
  if (props.label) return props.label;
  if (props.variant === 'dashboard') return 'Memuat halaman Ringkasan MyEkalliptus...';
  if (props.variant === 'finance') return 'Memuat modul Keuangan MyEkalliptus...';
  if (props.variant === 'payroll') return 'Memuat modul Payroll MyEkalliptus...';
  if (props.variant === 'blog') return 'Memuat modul Blog & Artikel MyEkalliptus...';
  if (props.variant === 'website-orders') return 'Memuat Pesanan Website MyEkalliptus...';
  if (props.variant === 'work-orders') return 'Memuat Work Order Servis MyEkalliptus...';
  return `Memuat modul ${props.variant}...`;
});
</script>

<template>
  <DashboardSkeleton v-if="variant === 'dashboard'" :label="resolvedLabel" />

  <div v-else-if="variant === 'finance'" class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-2">
        <SkeletonBlock class="h-5 w-48" />
        <SkeletonBlock class="h-3.5 w-72" />
      </div>
      <SkeletonBlock class="h-9 w-36" />
    </div>
    <AccountCardsSkeleton :count="4" :label="resolvedLabel" />
    <TableSkeleton :columns="6" :rows="6" :label="resolvedLabel" />
  </div>

  <div v-else-if="variant === 'payroll'" class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-2">
        <SkeletonBlock class="h-5 w-44" />
        <SkeletonBlock class="h-3.5 w-64" />
      </div>
      <SkeletonBlock class="h-9 w-40" />
    </div>
    <div class="grid grid-cols-1 gap-6 lg:grid-cols-12">
      <div class="lg:col-span-4">
        <CardListSkeleton :count="4" :label="resolvedLabel" />
      </div>
      <div class="lg:col-span-8">
        <TableSkeleton :columns="5" :rows="5" :label="resolvedLabel" />
      </div>
    </div>
  </div>

  <div v-else class="space-y-6">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-2">
        <SkeletonBlock class="h-5 w-48" />
        <SkeletonBlock class="h-3.5 w-72" />
      </div>
      <div class="flex items-center gap-2">
        <SkeletonBlock class="h-9 w-28" />
        <SkeletonBlock class="h-9 w-32" />
      </div>
    </div>
    <TableSkeleton
      :columns="variant === 'inventory' ? 6 : 5"
      :rows="6"
      :label="resolvedLabel"
    />
  </div>
</template>
