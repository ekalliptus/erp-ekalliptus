<script setup lang="ts">
import { AlertTriangle, RefreshCw } from 'lucide-vue-next';
import { computed, getCurrentInstance } from 'vue';

const props = withDefaults(
  defineProps<{
    message: string;
    showRetry?: boolean;
  }>(),
  {
    showRetry: undefined,
  },
);

const emit = defineEmits<{
  retry: [];
}>();

const instance = getCurrentInstance();

const canRetry = computed(() => {
  if (props.showRetry !== undefined) return props.showRetry;
  const vnodeProps = instance?.vnode.props;
  return Boolean(
    vnodeProps &&
      (typeof vnodeProps.onRetry === 'function' || Array.isArray(vnodeProps.onRetry)),
  );
});
</script>

<template>
  <div
    role="alert"
    class="flex min-h-[160px] flex-col items-center justify-center gap-3 rounded-lg border border-danger/40 bg-surface p-6 text-center"
  >
    <div
      class="flex h-10 w-10 items-center justify-center rounded-full bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]"
    >
      <AlertTriangle class="h-5 w-5" aria-hidden="true" />
    </div>
    <div class="space-y-1">
      <h3 class="text-sm font-semibold text-text-primary">Gagal memuat data</h3>
      <p class="max-w-lg text-xs text-text-secondary">{{ message }}</p>
    </div>
    <button
      v-if="canRetry"
      type="button"
      class="inline-flex min-h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 py-1.5 text-xs font-semibold text-text-primary hover:bg-surface sm:min-h-0"
      @click="emit('retry')"
    >
      <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
      Coba Lagi
    </button>
  </div>
</template>
