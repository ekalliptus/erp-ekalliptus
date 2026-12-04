<script setup lang="ts">
import { Smartphone } from 'lucide-vue-next';
import { computed, ref } from 'vue';
import DownloadAppModal from './DownloadAppModal.vue';

defineOptions({ inheritAttrs: false });

const props = withDefaults(
  defineProps<{
    variant?: 'header' | 'login' | 'card' | 'drawer';
    className?: string;
  }>(),
  {
    variant: 'header',
    className: '',
  },
);

const open = ref(false);

const label = computed(() => {
  if (props.variant === 'header') return 'Download App';
  if (props.variant === 'card' || props.variant === 'drawer') return 'Download Aplikasi Android';
  return 'Download Aplikasi';
});

const variantClasses = computed(() => {
  if (props.variant === 'header') {
    return 'inline-flex h-9 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent';
  }
  if (props.variant === 'login') {
    return 'inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface px-3 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:h-9';
  }
  if (props.variant === 'drawer') {
    return 'inline-flex h-11 w-full items-center justify-center gap-1.5 rounded-md bg-accent-soft px-3 text-xs font-semibold text-[#115E59] hover:border hover:border-accent dark:text-[#34D399] sm:h-9';
  }
  return 'inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-accent-soft px-3.5 text-xs font-semibold text-[#115E59] hover:border-accent dark:text-[#34D399] sm:h-9';
});
</script>

<template>
  <button
    v-bind="$attrs"
    type="button"
    :class="[variantClasses, className]"
    @click="open = true"
  >
    <Smartphone class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
    <span>{{ label }}</span>
  </button>

  <DownloadAppModal :open="open" @close="open = false" />
</template>
