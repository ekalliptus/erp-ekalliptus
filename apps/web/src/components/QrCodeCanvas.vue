<script setup lang="ts">
import QRCode from 'qrcode';
import { ref, watch } from 'vue';

const props = withDefaults(
  defineProps<{
    value: string;
    size?: number;
    label?: string;
  }>(),
  {
    size: 220,
    label: 'QR Code pairing WhatsApp OpenWA',
  },
);

const canvasRef = ref<HTMLCanvasElement | null>(null);
const renderError = ref(false);

watch(
  () => [props.value, props.size] as const,
  () => {
    renderError.value = false;
  },
);

watch(
  [canvasRef, () => props.value, () => props.size] as const,
  ([canvas, value, size], _prev, onCleanup) => {
    if (!canvas || !value) return;

    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
    });

    QRCode.toCanvas(
      canvas,
      value,
      {
        width: size,
        margin: 2,
        errorCorrectionLevel: 'M',
        color: {
          dark: '#0F172A',
          light: '#FFFFFF',
        },
      },
      (err) => {
        if (!cancelled && err) {
          renderError.value = true;
        }
      },
    );
  },
  { immediate: true, flush: 'post' },
);
</script>

<template>
  <div
    v-if="renderError"
    role="alert"
    class="flex max-w-full items-center justify-center rounded-lg border border-border bg-canvas px-4 py-6 text-center text-xs text-text-secondary"
    :style="{ width: `${size}px`, height: `${size}px` }"
  >
    Gagal merender QR Code. Tunggu QR berikutnya atau segarkan halaman.
  </div>
  <div
    v-else
    role="img"
    :aria-label="label"
    class="inline-flex max-w-full items-center justify-center rounded-lg border border-border bg-white p-3"
  >
    <canvas ref="canvasRef" :width="size" :height="size" class="block max-w-full" />
  </div>
</template>
