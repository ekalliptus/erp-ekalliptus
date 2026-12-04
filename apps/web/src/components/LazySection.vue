<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    rootMargin?: string;
  }>(),
  {
    rootMargin: '120px',
  },
);

const hostRef = ref<HTMLDivElement | null>(null);
const visible = ref(typeof IntersectionObserver === 'undefined');
let observer: IntersectionObserver | null = null;

function disconnectObserver(): void {
  if (observer) {
    observer.disconnect();
    observer = null;
  }
}

function setupObserver(): void {
  disconnectObserver();
  if (visible.value) return;
  const node = hostRef.value;
  if (!node || typeof IntersectionObserver === 'undefined') {
    visible.value = true;
    return;
  }

  observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        visible.value = true;
        disconnectObserver();
      }
    },
    { rootMargin: props.rootMargin },
  );
  observer.observe(node);
}

onMounted(() => {
  setupObserver();
});

watch(
  () => props.rootMargin,
  () => {
    if (!visible.value) {
      setupObserver();
    }
  },
);

onUnmounted(() => {
  disconnectObserver();
});
</script>

<template>
  <div ref="hostRef">
    <slot v-if="visible" />
    <slot v-else name="fallback" />
  </div>
</template>
