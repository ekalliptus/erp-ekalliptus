<script setup lang="ts">
import { useMutation } from '@tanstack/vue-query';
import { Bell, Plus, RefreshCw, Upload, X } from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import {
  erpApi,
  uploadFileViaPresign,
  type AppReleaseRow,
  type AppVersionCheckResponse,
} from '../lib/api.ts';
import { WEB_APP_BUILD_NUMBER, WEB_APP_VERSION } from '../lib/appVersion.ts';
import { formatDateId } from '../lib/format.ts';
import { formatFileSizeMb } from './AppVersionWidgets.ts';
import { StatusBadge } from './statusBadge.ts';

const props = defineProps<{
  open: boolean;
  result: AppVersionCheckResponse | null;
  isOwner: boolean;
  checking: boolean;
}>();

const emit = defineEmits<{
  close: [];
  checkUpdate: [];
  published: [];
}>();

const titleId = useId();
const dialogRef = ref<HTMLDivElement | null>(null);
let previousFocus: HTMLElement | null = null;

const showPublishForm = ref(false);
const platform = ref<'web' | 'android'>('web');
const versionInput = ref('1.3.5');
const buildInput = ref(String(WEB_APP_BUILD_NUMBER + 1));
const releaseTitle = ref('');
const changelogText = ref('');
const downloadUrl = ref('https://my.ekalliptus.com');
const apkObjectKey = ref<string | null>(null);
const apkSizeBytes = ref<number | null>(null);
const apkSha256 = ref<string | null>(null);
const apkFilename = ref<string | null>(null);
const uploadingApk = ref(false);
const publishError = ref<string | null>(null);
const pushNotice = ref<{ tone: 'success' | 'error'; text: string } | null>(null);

const publishMut = useMutation({
  mutationFn: erpApi.app.publishRelease,
  onSuccess: (res) => {
    showPublishForm.value = false;
    releaseTitle.value = '';
    changelogText.value = '';
    apkObjectKey.value = null;
    apkSizeBytes.value = null;
    apkSha256.value = null;
    apkFilename.value = null;
    publishError.value = null;
    if (res.notification) {
      pushNotice.value = {
        tone: 'success',
        text: `Rilis terbit. Notifikasi dikirim ke ${res.notification.recipients} akun (${res.notification.push.sent} push terkirim).`,
      };
    }
    emit('published');
  },
  onError: (err) => {
    publishError.value = (err as Error).message;
  },
});

const notifyMut = useMutation({
  mutationFn: erpApi.app.notifyRelease,
  onSuccess: (res) => {
    pushNotice.value = {
      tone: 'success',
      text: `Notifikasi dikirim ke ${res.recipients} akun (${res.push.sent} push terkirim).`,
    };
  },
  onError: (err) => {
    pushNotice.value = {
      tone: 'error',
      text: (err as Error).message,
    };
  },
});

watch(
  () => props.open,
  (isOpen, _prev, onCleanup) => {
    if (!isOpen) {
      showPublishForm.value = false;
      apkObjectKey.value = null;
      apkSizeBytes.value = null;
      apkSha256.value = null;
      apkFilename.value = null;
      publishError.value = null;
      pushNotice.value = null;
      return;
    }

    previousFocus = document.activeElement as HTMLElement | null;
    const focusTimer = window.setTimeout(() => {
      dialogRef.value?.focus();
    }, 15);
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        emit('close');
      }
    };
    window.addEventListener('keydown', onKeyDown);
    onCleanup(() => {
      window.clearTimeout(focusTimer);
      window.removeEventListener('keydown', onKeyDown);
      previousFocus?.focus();
      previousFocus = null;
    });
  },
  { immediate: true },
);

const releases = computed<AppReleaseRow[]>(() =>
  [...(props.result?.releases ?? [])].sort((a, b) => b.build_number - a.build_number),
);
const currentVersion = computed(() => props.result?.current_version ?? WEB_APP_VERSION);
const currentBuild = computed(() => props.result?.current_build ?? WEB_APP_BUILD_NUMBER);

function handlePublishSubmit() {
  const lines = changelogText.value
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean);
  const buildNumber = Number.parseInt(buildInput.value.trim(), 10);
  if (!Number.isFinite(buildNumber) || buildNumber < 1) {
    publishError.value = 'Nomor build harus angka bulat positif.';
    return;
  }
  if (lines.length === 0) {
    publishError.value = 'Isi minimal satu poin changelog.';
    return;
  }
  publishMut.mutate({
    platform: platform.value,
    version: versionInput.value.trim(),
    build_number: buildNumber,
    title: releaseTitle.value.trim(),
    changelog: lines,
    download_url: downloadUrl.value.trim() || null,
    file_object_key: platform.value === 'android' ? apkObjectKey.value : null,
    file_size_bytes: platform.value === 'android' ? apkSizeBytes.value : null,
    file_sha256: platform.value === 'android' ? apkSha256.value : null,
  });
}

async function computeFileSha256Hex(file: File): Promise<string | null> {
  if (typeof crypto === 'undefined' || !crypto.subtle) return null;
  const buffer = await file.arrayBuffer();
  const digest = await crypto.subtle.digest('SHA-256', buffer);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

async function handleApkFileChange(e: Event) {
  const input = e.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  uploadingApk.value = true;
  publishError.value = null;
  try {
    const [sha256, key] = await Promise.all([
      computeFileSha256Hex(file),
      uploadFileViaPresign('release', file),
    ]);
    apkObjectKey.value = key;
    apkSizeBytes.value = file.size;
    apkSha256.value = sha256;
    apkFilename.value = file.name;
  } catch (err) {
    publishError.value = err instanceof Error ? err.message : 'Gagal mengunggah file APK.';
  } finally {
    uploadingApk.value = false;
  }
}
</script>

<template>
  <div v-if="open" class="fixed inset-0 z-50 flex items-center justify-center p-4">
    <div class="fixed inset-0 bg-black/55" aria-hidden="true" @click="emit('close')" />
    <div
      ref="dialogRef"
      role="dialog"
      aria-modal="true"
      :aria-labelledby="titleId"
      tabindex="-1"
      class="relative z-10 w-full max-w-2xl space-y-4 rounded-xl border border-border bg-surface p-5 text-text-primary shadow-xl outline-none"
    >
      <div class="flex items-start justify-between gap-3 border-b border-border pb-3">
        <div class="min-w-0">
          <h3 :id="titleId" class="font-display text-base font-bold text-text-primary">
            Riwayat Pembaruan &amp; Changelog
          </h3>
          <p class="mt-0.5 text-xs text-text-secondary">
            Versi terpasang: v{{ currentVersion }} (Build {{ currentBuild }})
          </p>
        </div>
        <button
          type="button"
          aria-label="Tutup dialog changelog"
          class="inline-flex h-11 w-11 shrink-0 items-center justify-center rounded-md border border-border bg-surface-subtle text-text-primary hover:border-border-strong sm:h-8 sm:w-8"
          @click="emit('close')"
        >
          <X class="h-4 w-4" aria-hidden="true" />
        </button>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2 text-xs text-text-secondary">
          <StatusBadge
            v-if="result?.has_update && result.latest"
            tone="warning"
            :label="`Update v${result.latest.version} tersedia`"
          />
          <StatusBadge v-else tone="success" label="Menggunakan Versi Terbaru" />
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            v-if="isOwner"
            type="button"
            class="inline-flex h-11 items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent sm:h-8"
            @click="showPublishForm = !showPublishForm"
          >
            <Plus class="h-3.5 w-3.5" aria-hidden="true" />
            {{ showPublishForm ? 'Tutup Form Rilis' : 'Publikasikan Rilis Baru' }}
          </button>
          <button
            type="button"
            :disabled="checking"
            class="inline-flex h-11 items-center gap-1.5 rounded-md bg-accent px-3 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-8"
            @click="emit('checkUpdate')"
          >
            <RefreshCw
              class="h-3.5 w-3.5"
              :class="{ 'animate-spin': checking }"
              aria-hidden="true"
            />
            {{ checking ? 'Memeriksa...' : 'Cek Update' }}
          </button>
        </div>
      </div>

      <form
        v-if="isOwner && showPublishForm"
        class="space-y-3 rounded-lg border border-border bg-surface-subtle p-4"
        @submit.prevent="handlePublishSubmit"
      >
        <p class="text-xs font-bold text-text-primary">Publikasikan Rilis Baru (Owner)</p>
        <p
          v-if="publishError"
          role="alert"
          class="text-xs font-semibold text-[#B91C1C] dark:text-[#FCA5A5]"
        >
          {{ publishError }}
        </p>
        <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-3">
          <select
            v-model="platform"
            class="h-9 rounded-md border border-border-strong bg-surface px-2.5 text-xs"
          >
            <option value="web">Web (web)</option>
            <option value="android">Android (android)</option>
          </select>
          <input
            v-model="versionInput"
            required
            placeholder="1.2.1"
            class="h-9 rounded-md border border-border-strong bg-surface px-2.5 text-xs"
          />
          <input
            v-model="buildInput"
            required
            type="number"
            min="1"
            placeholder="Build number"
            class="h-9 rounded-md border border-border-strong bg-surface px-2.5 text-xs"
          />
        </div>
        <input
          v-model="releaseTitle"
          required
          placeholder="Judul rilis pembaruan..."
          class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
        />
        <textarea
          v-model="changelogText"
          required
          rows="3"
          placeholder="Satu poin changelog per baris..."
          class="w-full rounded-md border border-border-strong bg-surface p-2.5 text-xs"
        />
        <input
          v-model="downloadUrl"
          type="url"
          placeholder="https://my.ekalliptus.com"
          class="h-9 w-full rounded-md border border-border-strong bg-surface px-2.5 text-xs"
        />
        <div
          v-if="platform === 'android'"
          class="flex flex-wrap items-center justify-between gap-2 rounded-md border border-dashed border-border-strong bg-surface px-3 py-2 text-xs"
        >
          <div class="min-w-0">
            <p class="font-semibold text-text-primary">
              {{
                apkObjectKey
                  ? `APK siap: ${apkFilename ?? 'app-release.apk'} (${formatFileSizeMb(apkSizeBytes) ?? 'OK'})`
                  : 'Upload File APK Android (.apk, Opsional)'
              }}
            </p>
            <p class="text-[11px] text-text-secondary">
              Disimpan aman ke Object Storage agar tombol Download Aplikasi mengunduh APK langsung.
            </p>
            <p
              v-if="apkSha256"
              :title="apkSha256"
              class="mt-0.5 font-mono text-[11px] text-text-secondary"
            >
              SHA-256: {{ apkSha256.slice(0, 16) }}...
            </p>
          </div>
          <label
            class="inline-flex h-11 shrink-0 cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-2.5 text-xs font-semibold text-text-primary hover:border-accent sm:h-8"
          >
            <Upload class="h-3.5 w-3.5" aria-hidden="true" />
            {{ uploadingApk ? 'Mengunggah...' : apkObjectKey ? 'Ganti APK' : 'Pilih File APK' }}
            <input
              type="file"
              accept=".apk,application/vnd.android.package-archive"
              :disabled="uploadingApk"
              class="sr-only"
              @change="(e) => void handleApkFileChange(e)"
            />
          </label>
        </div>
        <div class="flex justify-end">
          <button
            type="submit"
            :disabled="publishMut.isPending.value || uploadingApk"
            class="inline-flex h-11 items-center rounded-md bg-accent px-3.5 text-xs font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-50 sm:h-8"
          >
            {{ publishMut.isPending.value ? 'Menerbitkan...' : 'Terbitkan Rilis' }}
          </button>
        </div>
      </form>

      <p
        v-if="pushNotice"
        role="status"
        class="rounded-md border px-3 py-2 text-xs font-medium"
        :class="
          pushNotice.tone === 'error'
            ? 'border-[#B91C1C]/40 bg-[#FEF2F2] text-[#B91C1C] dark:bg-[#450A0A]/40 dark:text-[#FCA5A5]'
            : 'border-accent/40 bg-accent-soft/60 text-[#115E59] dark:text-[#34D399]'
        "
      >
        {{ pushNotice.text }}
      </p>

      <div class="max-h-80 space-y-3 overflow-y-auto pr-1">
        <p v-if="releases.length === 0" class="text-xs text-text-secondary">
          Belum ada riwayat rilis yang tersedia.
        </p>
        <div
          v-for="(rel, idx) in releases"
          v-else
          :key="rel.id"
          class="space-y-2 rounded-lg border p-3.5"
          :class="
            rel.build_number === currentBuild && rel.version === currentVersion
              ? 'border-accent/45 bg-accent-soft/35'
              : 'border-border bg-surface-subtle'
          "
        >
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap items-center gap-2">
              <span class="font-mono text-xs font-bold text-text-primary">
                v{{ rel.version }} (Build {{ rel.build_number }})
              </span>
              <StatusBadge v-if="idx === 0" tone="accent" label="Terbaru" />
              <StatusBadge
                v-if="rel.build_number === currentBuild && rel.version === currentVersion"
                tone="success"
                label="Terpasang"
              />
            </div>
            <div class="flex items-center gap-2">
              <button
                v-if="isOwner && rel.is_published"
                type="button"
                :disabled="notifyMut.isPending.value"
                class="inline-flex h-8 items-center gap-1 rounded-md border border-border-strong bg-surface px-2 text-[11px] font-semibold text-text-primary hover:border-accent disabled:opacity-50 sm:h-7"
                @click="notifyMut.mutate(rel.id)"
              >
                <Bell class="h-3 w-3" aria-hidden="true" />
                {{ notifyMut.isPending.value ? 'Mengirim...' : 'Kirim Push' }}
              </button>
              <span class="text-[11px] text-text-secondary">
                {{ formatDateId(rel.published_at) }}
              </span>
            </div>
          </div>
          <p class="text-xs font-bold text-text-primary">{{ rel.title }}</p>
          <p
            v-if="rel.file_sha256"
            :title="rel.file_sha256"
            class="font-mono text-[11px] text-text-secondary"
          >
            SHA-256: {{ rel.file_sha256.slice(0, 16) }}...
          </p>
          <ul class="space-y-1">
            <li
              v-for="(point, pIdx) in rel.changelog"
              :key="`${rel.id}-${pIdx}`"
              class="flex items-start gap-2 text-xs text-text-primary"
            >
              <span
                class="mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full bg-accent"
                aria-hidden="true"
              />
              <span>{{ point }}</span>
            </li>
          </ul>
        </div>
      </div>
    </div>
  </div>
</template>
