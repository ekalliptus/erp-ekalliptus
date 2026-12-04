<script setup lang="ts">
import { Inbox } from 'lucide-vue-next';
import { computed, getCurrentInstance, useSlots } from 'vue';

const props = defineProps<{
  title: string;
  description: string;
  actionLabel?: string;
  action?: string;
}>();

const emit = defineEmits<{
  action: [];
}>();

const slots = useSlots();
const instance = getCurrentInstance();

const resolvedActionLabel = computed(() => props.actionLabel ?? props.action);

const hasActionListener = computed(() => {
  const vnodeProps = instance?.vnode.props;
  return Boolean(
    vnodeProps &&
      (typeof vnodeProps.onAction === 'function' || Array.isArray(vnodeProps.onAction)),
  );
});
</script>

<template>
  <div
    class="flex min-h-[180px] flex-col items-center justify-center gap-3 rounded-lg border border-border bg-surface p-6 text-center"
  >
    <div
      class="flex h-10 w-10 items-center justify-center rounded-full border border-border bg-surface-subtle text-text-secondary"
    >
      <Inbox class="h-5 w-5" aria-hidden="true" />
    </div>
    <div class="space-y-1">
      <h3 class="text-sm font-semibold text-text-primary">{{ title }}</h3>
      <p class="max-w-md text-xs text-text-secondary">{{ description }}</p>
    </div>
    <slot v-if="slots.action" name="action" />
    <button
      v-else-if="resolvedActionLabel && hasActionListener"
      type="button"
      class="mt-1 inline-flex min-h-11 items-center gap-2 rounded-md bg-accent px-3.5 py-2 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:min-h-0"
      @click="emit('action')"
    >
      {{ resolvedActionLabel }}
    </button>
  </div>
</template>
