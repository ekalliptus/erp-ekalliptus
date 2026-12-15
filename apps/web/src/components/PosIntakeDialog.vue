<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { formatRupiah } from '../lib/format.ts';
import { intakeError, type IntakeForm } from '../lib/serviceOrders.ts';

const props = withDefaults(
  defineProps<{
    /** `checkout`: the job is paid after this. `diagnosis`: it waits for a technician. */
    mode: 'checkout' | 'diagnosis';
    total: number;
    /** What a job that waits for diagnosis is expected to cost. */
    estimate?: { min: number; max: number } | null;
    initial?: IntakeForm | null;
    /** The order is being saved: the form waits so it is not sent twice. */
    busy?: boolean;
  }>(),
  {
    estimate: null,
    initial: null,
    busy: false,
  },
);

const emit = defineEmits<{
  (event: 'close'): void;
  (event: 'submit', form: IntakeForm): void;
}>();

const blank: IntakeForm = {
  customer_name: '',
  customer_phone: '',
  device_label: '',
  device_serial: '',
  complaint: '',
  received_with: '',
};
const form = ref<IntakeForm>({ ...blank, ...(props.initial ?? {}) });
const nameRef = ref<HTMLInputElement | null>(null);
const attempted = ref(false);
const error = computed(() => intakeError(form.value));

function submit() {
  attempted.value = true;
  if (error.value) return;
  emit('submit', { ...form.value });
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault();
    emit('close');
  }
}

onMounted(() => {
  window.addEventListener('keydown', onKeydown);
  window.setTimeout(() => nameRef.value?.focus(), 20);
});

onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown);
});
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/60 sm:items-center sm:p-6"
    role="dialog"
    aria-modal="true"
    aria-labelledby="pos-intake-title"
    data-pos-intake-dialog
    @click.self="emit('close')"
  >
    <form
      class="flex max-h-[94dvh] w-full max-w-md flex-col rounded-t-2xl border border-border bg-surface shadow-2xl sm:rounded-2xl"
      @submit.prevent="submit"
    >
      <header class="flex items-center justify-between gap-3 border-b border-border px-4 py-3 sm:px-5">
        <div class="min-w-0">
          <p class="text-xs font-medium text-text-secondary">Work order</p>
          <h2 id="pos-intake-title" class="text-base font-bold text-text-primary sm:text-lg">
            {{ mode === 'diagnosis' ? 'Terima unit untuk diagnosa' : 'Siapa yang membawa unit ini?' }}
          </h2>
        </div>
        <button
          type="button"
          class="flex h-11 w-11 shrink-0 items-center justify-center rounded-lg text-text-secondary hover:bg-surface-subtle hover:text-text-primary"
          aria-label="Tutup formulir penerimaan"
          @click="emit('close')"
        >
          <svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
        </button>
      </header>

      <div class="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-4 sm:px-5">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label for="pos-intake-name" class="block text-xs font-semibold text-text-primary sm:text-sm">Nama pelanggan</label>
            <input id="pos-intake-name" ref="nameRef" v-model="form.customer_name" type="text" maxlength="120" autocomplete="off" class="h-12 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary focus:border-accent" />
          </div>
          <div class="space-y-1.5">
            <label for="pos-intake-phone" class="block text-xs font-semibold text-text-primary sm:text-sm">Nomor WhatsApp (opsional)</label>
            <input id="pos-intake-phone" v-model="form.customer_phone" type="tel" maxlength="32" autocomplete="off" inputmode="tel" class="h-12 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary focus:border-accent" />
          </div>
        </div>
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div class="space-y-1.5">
            <label for="pos-intake-device" class="block text-xs font-semibold text-text-primary sm:text-sm">Perangkat</label>
            <input id="pos-intake-device" v-model="form.device_label" type="text" maxlength="120" placeholder="Contoh: Asus VivoBook X441" autocomplete="off" class="h-12 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent" />
          </div>
          <div class="space-y-1.5">
            <label for="pos-intake-serial" class="block text-xs font-semibold text-text-primary sm:text-sm">Nomor seri (opsional)</label>
            <input id="pos-intake-serial" v-model="form.device_serial" type="text" maxlength="80" autocomplete="off" class="h-12 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary focus:border-accent" />
          </div>
        </div>
        <div class="space-y-1.5">
          <label for="pos-intake-complaint" class="block text-xs font-semibold text-text-primary sm:text-sm">Keluhan</label>
          <textarea id="pos-intake-complaint" v-model="form.complaint" rows="3" maxlength="1000" placeholder="Contoh: beberapa tombol keyboard mati" class="w-full rounded-xl border border-border-strong bg-surface px-3.5 py-2.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent"></textarea>
        </div>
        <div class="space-y-1.5">
          <label for="pos-intake-received" class="block text-xs font-semibold text-text-primary sm:text-sm">Kelengkapan yang dibawa (opsional)</label>
          <input id="pos-intake-received" v-model="form.received_with" type="text" maxlength="300" placeholder="Contoh: charger, tas" autocomplete="off" class="h-12 w-full rounded-xl border border-border-strong bg-surface px-3.5 text-sm text-text-primary placeholder:text-text-muted focus:border-accent" />
        </div>
      </div>

      <footer class="space-y-2 border-t border-border bg-surface px-4 py-3 sm:px-5">
        <div class="flex items-baseline justify-between gap-2">
          <span class="text-sm font-semibold text-text-secondary">
            {{ mode === 'diagnosis' ? 'Perkiraan biaya' : 'Total yang akan ditagih' }}
          </span>
          <span class="font-mono text-xl font-bold tabular-nums text-text-primary">
            <template v-if="mode === 'diagnosis' && estimate">{{ formatRupiah(estimate.min) }} - {{ formatRupiah(estimate.max) }}</template>
            <template v-else>{{ formatRupiah(total) }}</template>
          </span>
        </div>
        <p v-if="mode === 'diagnosis'" class="text-xs text-text-secondary">
          Harga pasti ditetapkan setelah teknisi memeriksa unit. Belum ada pembayaran.
        </p>
        <p v-if="attempted && error" class="text-xs font-medium text-danger" role="alert">{{ error }}</p>
        <div class="flex items-center gap-2 pt-1">
          <button type="button" class="flex min-h-12 flex-1 items-center justify-center rounded-xl border border-border-strong bg-surface px-4 text-sm font-semibold text-text-primary hover:bg-surface-subtle" @click="emit('close')">Kembali</button>
          <button type="submit" data-action="intake-submit" :disabled="busy" class="flex min-h-12 flex-[2] items-center justify-center rounded-xl bg-accent px-4 text-sm font-bold text-on-accent hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50">
            {{ busy ? 'Menyimpan…' : mode === 'diagnosis' ? 'Simpan, tunggu diagnosa' : 'Lanjut ke pembayaran' }}
          </button>
        </div>
      </footer>
    </form>
  </div>
</template>
