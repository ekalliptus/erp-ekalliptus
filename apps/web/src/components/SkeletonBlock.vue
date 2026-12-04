<script setup lang="ts">
withDefaults(
  defineProps<{
    className?: string;
  }>(),
  {
    className: '',
  },
);
</script>

<template>
  <div aria-hidden="true" :class="['ep-shimmer rounded-md', className]" />
</template>
