<script setup lang="ts">
import { Home } from 'lucide-vue-next';
import { useRouter } from 'vue-router';

const router = useRouter();
</script>

<template>
  <div class="mx-auto my-12 w-full max-w-lg px-4">
    <div
      class="flex flex-col items-center gap-4 rounded-xl border border-border bg-surface p-6 text-center shadow-sm"
    >
      <div
        class="flex h-11 w-11 items-center justify-center rounded-full bg-accent-soft text-[#115E59] dark:text-[#34D399]"
      >
        <Home class="h-5 w-5" aria-hidden="true" />
      </div>
      <div class="space-y-1.5">
        <h2 class="font-display text-base font-bold text-text-primary">
          Halaman Tidak Ditemukan
        </h2>
        <p class="text-xs leading-relaxed text-text-secondary">
          Tautan halaman yang Anda buka tidak tersedia atau telah dipindahkan.
        </p>
      </div>
      <button
        type="button"
        class="inline-flex h-11 cursor-pointer items-center gap-1.5 rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
        @click="void router.replace('/')"
      >
        <Home class="h-3.5 w-3.5" aria-hidden="true" />
        Kembali ke Dashboard
      </button>
    </div>
  </div>
</template>
