<script setup lang="ts">
import { AlertCircle, CheckCircle2, Clock, Info, XCircle } from 'lucide-vue-next';
import { computed, type Component } from 'vue';
import type { BadgeTone } from './statusBadge.ts';

const props = defineProps<{
  tone: BadgeTone;
  label: string;
}>();

const TONE_CLASSES: Record<BadgeTone, string> = {
  success:
    'bg-success-soft text-[#14532D] border-[#86EFAC] dark:bg-success-soft dark:text-[#86EFAC] dark:border-[#166534]',
  warning:
    'bg-warning-soft text-[#78350F] border-[#FCD34D] dark:bg-warning-soft dark:text-[#FCD34D] dark:border-[#92400E]',
  danger:
    'bg-danger-soft text-[#991B1B] border-[#FCA5A5] dark:bg-danger-soft dark:text-[#FCA5A5] dark:border-[#991B1B]',
  info:
    'bg-info-soft text-[#075985] border-[#7DD3FC] dark:bg-info-soft dark:text-[#7DD3FC] dark:border-[#075985]',
  accent:
    'bg-accent-soft text-[#115E59] border-[#5EEAD4] dark:bg-accent-soft dark:text-[#34D399] dark:border-[#065F46]',
  neutral:
    'bg-surface-subtle text-text-primary border-border-strong',
};

const TONE_ICONS: Record<BadgeTone, Component> = {
  success: CheckCircle2,
  warning: Clock,
  danger: XCircle,
  info: Info,
  accent: CheckCircle2,
  neutral: AlertCircle,
};

const toneClass = computed(() => TONE_CLASSES[props.tone]);
const toneIcon = computed(() => TONE_ICONS[props.tone]);
</script>

<template>
  <span
    :class="[
      'inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-xs font-medium leading-tight',
      toneClass,
    ]"
  >
    <component :is="toneIcon" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
    <span>{{ label }}</span>
  </span>
</template>
