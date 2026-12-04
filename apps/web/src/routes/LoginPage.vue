<script setup lang="ts">
import { CheckCircle2, Eye, EyeOff, KeyRound, Loader2, UserPlus } from 'lucide-vue-next';
import { computed, ref, useId, watch } from 'vue';
import { DownloadAppButton } from '../components/AppVersionWidgets.ts';
import ThemeToggleButton from '../components/ThemeToggleButton.vue';
import { erpApi, type ClaimPreviewEmployee } from '../lib/api.ts';
import { WEB_APP_BUILD_NUMBER, WEB_APP_VERSION } from '../lib/appVersion.ts';
import { authClient, clearAccessTokenCache, getAccessToken } from '../lib/auth.ts';

type AuthMode = 'signin' | 'signup';

const USERNAME_PATTERN = /^[a-z0-9_.]{3,24}$/;

const props = defineProps<{
  onSuccess?: () => Promise<void> | void;
}>();

const emit = defineEmits<{
  success: [];
}>();

const mode = ref<AuthMode>('signin');
const claimCode = ref('');
const claimPreview = ref<ClaimPreviewEmployee | null>(null);
const verifiedClaimCode = ref<string | null>(null);
const claimLookupLoading = ref(false);
const claimLookupError = ref<string | null>(null);
const optionalUsername = ref('');
const identity = ref('');
const password = ref('');
const showPassword = ref(false);
const pending = ref(false);
const errorMsg = ref<string | null>(null);
const infoMsg = ref<string | null>(null);

let lookupSeq = 0;

const claimId = useId();
const optionalUsernameId = useId();
const emailId = useId();
const passwordId = useId();

const hasOwnerUsername = computed(() =>
  Boolean(claimPreview.value?.username && claimPreview.value.username.trim().length > 0),
);

const canManualCheck = computed(
  () =>
    mode.value === 'signup' &&
    claimCode.value.trim().length >= 6 &&
    verifiedClaimCode.value !== claimCode.value.trim().toUpperCase() &&
    !claimLookupLoading.value,
);

async function notifyLoginSuccess(): Promise<void> {
  await props.onSuccess?.();
  emit('success');
}

async function runClaimLookup(rawCode: string): Promise<void> {
  const normalized = rawCode.trim().toUpperCase();
  if (normalized.length < 6) {
    claimLookupError.value = 'Masukkan minimal 6 karakter kode aktivasi.';
    return;
  }

  const seq = ++lookupSeq;
  claimLookupLoading.value = true;
  claimLookupError.value = null;

  try {
    const res = await erpApi.profile.previewClaimCode(normalized);
    if (seq !== lookupSeq) return;
    claimPreview.value = res.employee;
    verifiedClaimCode.value = normalized;
    optionalUsername.value = '';
    claimLookupError.value = null;
  } catch (err) {
    if (seq !== lookupSeq) return;
    claimPreview.value = null;
    verifiedClaimCode.value = null;
    claimLookupError.value =
      err instanceof Error ? err.message : 'Gagal memeriksa kode aktivasi.';
  } finally {
    if (seq === lookupSeq) {
      claimLookupLoading.value = false;
    }
  }
}

watch(
  [mode, claimCode, verifiedClaimCode],
  ([currentMode, currentCode, currentVerified], _prev, onCleanup) => {
    if (currentMode !== 'signup') return;
    const normalized = currentCode.trim().toUpperCase();
    if (
      !normalized.startsWith('EK-') ||
      normalized.length < 12 ||
      normalized === currentVerified
    ) {
      return;
    }
    const isExactStandardCode = /^EK-[A-Z0-9]{10}$/.test(normalized);
    const delay = isExactStandardCode ? 150 : 350;
    const timer = window.setTimeout(() => {
      void runClaimLookup(normalized);
    }, delay);
    onCleanup(() => {
      window.clearTimeout(timer);
    });
  },
);

function handleClaimCodeInput(e: Event): void {
  const input = e.target as HTMLInputElement;
  const normalized = input.value.replace(/\s+/g, '').toUpperCase();
  claimCode.value = normalized;
  if (input.value !== normalized) {
    input.value = normalized;
  }
  if (normalized !== verifiedClaimCode.value) {
    ++lookupSeq;
    claimPreview.value = null;
    verifiedClaimCode.value = null;
    claimLookupError.value = null;
    claimLookupLoading.value = false;
    errorMsg.value = null;
    infoMsg.value = null;
  }
}

function handleClaimKeyDown(e: KeyboardEvent): void {
  if (e.key === 'Enter' && !claimPreview.value && claimCode.value.trim().length >= 6) {
    e.preventDefault();
    void runClaimLookup(claimCode.value);
  }
}

function switchMode(nextMode: AuthMode): void {
  ++lookupSeq;
  mode.value = nextMode;
  errorMsg.value = null;
  infoMsg.value = null;
  claimLookupError.value = null;
  if (nextMode === 'signin') {
    claimLookupLoading.value = false;
  }
}

async function handleSubmit(): Promise<void> {
  errorMsg.value = null;
  infoMsg.value = null;

  if (mode.value === 'signin') {
    const identityValue = identity.value.trim().toLowerCase();
    const isEmailIdentity = identityValue.includes('@');
    if (!identityValue) {
      errorMsg.value = 'Masukkan email kerja atau username.';
      return;
    }
    if (password.value.length < 8) {
      errorMsg.value = 'Kata sandi minimal 8 karakter.';
      return;
    }

    pending.value = true;
    try {
      clearAccessTokenCache();
      let signInEmail = identityValue;
      if (!isEmailIdentity) {
        const lookup = await erpApi.profile.lookupUsername(identityValue);
        if (!lookup.email) {
          errorMsg.value = 'Username tidak ditemukan. Gunakan email kerja untuk masuk.';
          return;
        }
        signInEmail = lookup.email;
      }
      const res = await authClient.signIn.email({
        email: signInEmail,
        password: password.value,
      });
      if (res.error) {
        errorMsg.value =
          res.error.message || 'Email/username atau kata sandi tidak cocok.';
        return;
      }
      await getAccessToken(true);
      await notifyLoginSuccess();
    } catch (err) {
      errorMsg.value =
        err instanceof Error
          ? err.message
          : 'Terjadi kesalahan koneksi saat menghubungi layanan auth.';
    } finally {
      pending.value = false;
    }
    return;
  }

  const code = claimCode.value.trim().toUpperCase();
  if (!claimPreview.value || verifiedClaimCode.value !== code) {
    errorMsg.value =
      'Masukkan dan verifikasi kode aktivasi terlebih dahulu sampai data karyawan muncul.';
    return;
  }
  if (password.value.length < 8) {
    errorMsg.value = 'Kata sandi minimal 8 karakter.';
    return;
  }

  const normalizedOptionalUsername = optionalUsername.value.trim().toLowerCase();
  if (
    !hasOwnerUsername.value &&
    normalizedOptionalUsername.length > 0 &&
    !USERNAME_PATTERN.test(normalizedOptionalUsername)
  ) {
    errorMsg.value = 'Username 3-24 karakter: huruf kecil, angka, titik, atau garis bawah.';
    return;
  }

  pending.value = true;
  try {
    clearAccessTokenCache();
    const activated = await erpApi.profile.activateAccount({
      code,
      password: password.value,
      ...(!hasOwnerUsername.value && normalizedOptionalUsername.length > 0
        ? { username: normalizedOptionalUsername }
        : {}),
    });

    const signInRes = await authClient.signIn.email({
      email: activated.email,
      password: password.value,
    });
    if (signInRes.error) {
      infoMsg.value = 'Akun aktif. Silakan masuk dengan email kerja dan kata sandi baru Anda.';
      mode.value = 'signin';
      identity.value = activated.email;
      return;
    }

    await getAccessToken(true);
    await notifyLoginSuccess();
  } catch (err) {
    errorMsg.value =
      err instanceof Error
        ? err.message
        : 'Terjadi kesalahan koneksi saat menghubungi layanan auth.';
  } finally {
    pending.value = false;
  }
}
</script>

<template>
  <div class="flex min-h-screen flex-col justify-between bg-canvas px-4 py-6 text-text-primary sm:px-6">
    <div class="mx-auto flex w-full max-w-5xl items-center justify-between gap-3">
      <div class="flex items-center gap-2.5">
        <img
          src="/logo.webp"
          alt="Logo MyEkalliptus"
          width="32"
          height="32"
          decoding="async"
          class="h-8 w-8 rounded-md border border-border bg-white p-0.5 object-contain"
        />
        <div>
          <span class="block font-display text-sm font-bold text-text-primary">
            MyEkalliptus
          </span>
          <span class="block text-xs text-text-secondary">
            Web Command Center
          </span>
        </div>
      </div>

      <div class="flex items-center gap-2">
        <ThemeToggleButton show-label class="bg-surface hover:bg-surface-subtle" />
      </div>
    </div>

    <main class="mx-auto my-8 w-full max-w-md">
      <div class="rounded-xl border border-border bg-surface p-6 sm:p-8">
        <div class="mb-6 space-y-1.5">
          <h1 class="font-display text-xl font-bold text-text-primary">
            {{ mode === 'signin' ? 'Masuk ke MyEkalliptus' : 'Aktivasi Akun Karyawan' }}
          </h1>
          <p class="text-sm text-text-secondary">
            {{
              mode === 'signin'
                ? 'Autentikasi menggunakan akun kerja terdaftar untuk mengakses modul ERP sesuai role.'
                : 'Masukkan kode aktivasi dari Owner/HR untuk memuat data karyawan otomatis, lalu buat kata sandi login Anda.'
            }}
          </p>
        </div>

        <div
          role="tablist"
          aria-label="Mode autentikasi"
          class="mb-5 grid grid-cols-2 rounded-lg border border-border bg-surface-subtle p-1"
        >
          <button
            type="button"
            role="tab"
            :aria-selected="mode === 'signin'"
            :class="[
              'flex min-h-11 items-center justify-center gap-1.5 rounded-md py-2 text-xs font-semibold sm:min-h-0',
              mode === 'signin'
                ? 'border border-border bg-surface text-text-primary'
                : 'text-text-secondary hover:text-text-primary',
            ]"
            @click="switchMode('signin')"
          >
            <KeyRound class="h-3.5 w-3.5" aria-hidden="true" />
            <span>Masuk</span>
          </button>
          <button
            type="button"
            role="tab"
            :aria-selected="mode === 'signup'"
            :class="[
              'flex min-h-11 items-center justify-center gap-1.5 rounded-md py-2 text-xs font-semibold sm:min-h-0',
              mode === 'signup'
                ? 'border border-border bg-surface text-text-primary'
                : 'text-text-secondary hover:text-text-primary',
            ]"
            @click="switchMode('signup')"
          >
            <UserPlus class="h-3.5 w-3.5" aria-hidden="true" />
            <span>Aktivasi Pertama</span>
          </button>
        </div>

        <div
          v-if="errorMsg"
          role="alert"
          class="mb-4 rounded-md border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
        >
          {{ errorMsg }}
        </div>

        <div
          v-if="infoMsg"
          role="status"
          class="mb-4 rounded-md border border-[#BBF7D0] bg-success-soft px-3.5 py-2.5 text-xs font-medium text-[#14532D] dark:border-[#14532D] dark:text-[#86EFAC]"
        >
          {{ infoMsg }}
        </div>

        <form class="space-y-4" novalidate @submit.prevent="void handleSubmit()">
          <template v-if="mode === 'signup'">
            <div class="space-y-1.5">
              <label :for="claimId" class="block text-xs font-semibold text-text-primary">
                Kode Aktivasi
              </label>
              <div class="flex items-center gap-2">
                <input
                  :id="claimId"
                  type="text"
                  required
                  autocomplete="off"
                  spellcheck="false"
                  :value="claimCode"
                  placeholder="EK-XXXXXXXXXX"
                  class="h-11 min-w-0 flex-1 rounded-md border border-border-strong bg-surface px-3 font-mono text-sm uppercase tracking-wider text-text-primary focus:border-accent sm:h-10"
                  @input="handleClaimCodeInput"
                  @keydown="handleClaimKeyDown"
                />
                <button
                  v-if="canManualCheck"
                  type="button"
                  class="inline-flex h-11 shrink-0 items-center justify-center rounded-md border border-border-strong bg-surface-subtle px-3 text-xs font-semibold text-text-primary hover:border-accent hover:text-[#115E59] dark:hover:text-[#34D399] sm:h-10"
                  @click="void runClaimLookup(claimCode)"
                >
                  Cek Kode
                </button>
              </div>
              <p class="text-[0.65rem] text-text-secondary">
                Masukkan kode dari Owner/HR (contoh: EK-XXXXXXXXXX). Data karyawan dimuat otomatis saat kode lengkap.
              </p>
            </div>

            <div
              v-if="claimLookupLoading"
              role="status"
              class="flex items-center gap-2 rounded-md border border-border bg-surface-subtle px-3.5 py-2.5 text-xs font-medium text-text-secondary"
            >
              <Loader2 class="h-4 w-4 animate-spin text-[#115E59] dark:text-[#34D399]" aria-hidden="true" />
              <span>Memeriksa kode aktivasi...</span>
            </div>

            <div
              v-if="claimLookupError"
              role="alert"
              class="flex items-start justify-between gap-2 rounded-md border border-[#FECACA] bg-danger-soft px-3.5 py-2.5 text-xs font-medium text-[#991B1B] dark:border-[#7F1D1D] dark:text-[#FCA5A5]"
            >
              <span>{{ claimLookupError }}</span>
              <button
                v-if="claimCode.trim().length >= 6"
                type="button"
                class="shrink-0 font-semibold underline"
                @click="void runClaimLookup(claimCode)"
              >
                Coba Lagi
              </button>
            </div>

            <div
              v-if="claimPreview"
              class="rounded-lg border border-[#86EFAC] bg-success-soft/60 p-3.5 dark:border-[#065F46] dark:bg-success-soft/35"
            >
              <div class="flex flex-wrap items-center justify-between gap-2 border-b border-[#86EFAC]/70 pb-2.5 dark:border-[#065F46]">
                <div class="flex items-center gap-1.5 text-xs font-bold text-[#115E59] dark:text-[#34D399]">
                  <CheckCircle2 class="h-4 w-4 shrink-0" aria-hidden="true" />
                  <span>Data Karyawan Terverifikasi</span>
                </div>
                <div class="flex items-center gap-1.5">
                  <span class="rounded border border-border bg-surface px-2 py-0.5 font-mono text-[11px] font-semibold text-text-primary">
                    {{ claimPreview.employee_code }}
                  </span>
                  <span class="rounded border border-[#86EFAC] bg-surface px-2 py-0.5 text-[11px] font-semibold text-[#115E59] dark:border-[#065F46] dark:text-[#34D399]">
                    {{ claimPreview.role_name }}
                  </span>
                </div>
              </div>

              <dl class="mt-2.5 space-y-1.5 text-xs">
                <div class="flex items-baseline justify-between gap-3">
                  <dt class="shrink-0 text-text-secondary">Nama Lengkap</dt>
                  <dd class="text-right font-semibold text-text-primary">{{ claimPreview.full_name }}</dd>
                </div>
                <div class="flex items-baseline justify-between gap-3">
                  <dt class="shrink-0 text-text-secondary">Email Kerja</dt>
                  <dd class="truncate text-right font-mono text-text-primary">{{ claimPreview.email }}</dd>
                </div>
                <div class="flex items-baseline justify-between gap-3">
                  <dt class="shrink-0 text-text-secondary">Username</dt>
                  <dd class="text-right font-mono text-text-primary">
                    {{ hasOwnerUsername ? `@${claimPreview.username}` : 'Belum diatur (opsional)' }}
                  </dd>
                </div>
              </dl>
            </div>

            <div v-if="claimPreview && !hasOwnerUsername" class="space-y-1.5">
              <label
                :for="optionalUsernameId"
                class="block text-xs font-semibold text-text-primary"
              >
                Username Login (Opsional)
              </label>
              <input
                :id="optionalUsernameId"
                v-model="optionalUsername"
                type="text"
                autocomplete="username"
                placeholder="contoh: budi.santoso"
                class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm text-text-primary focus:border-accent sm:h-10"
              />
              <p class="text-[0.65rem] text-text-secondary">
                Opsional. 3-24 karakter: huruf kecil, angka, titik, atau garis bawah.
              </p>
            </div>

            <div v-if="claimPreview" class="space-y-1.5">
              <label
                :for="passwordId"
                class="block text-xs font-semibold text-text-primary"
              >
                Buat Kata Sandi Baru
              </label>
              <div class="relative">
                <input
                  :id="passwordId"
                  v-model="password"
                  :type="showPassword ? 'text' : 'password'"
                  autocomplete="new-password"
                  required
                  placeholder="Minimal 8 karakter"
                  class="h-11 w-full rounded-md border border-border-strong bg-surface pl-3 pr-11 text-sm text-text-primary focus:border-accent sm:h-10 sm:pr-10"
                />
                <button
                  type="button"
                  :aria-label="showPassword ? 'Sembunyikan kata sandi' : 'Tampilkan kata sandi'"
                  class="absolute inset-y-0 right-0 flex w-11 items-center justify-center text-text-secondary hover:text-text-primary sm:w-10"
                  @click="showPassword = !showPassword"
                >
                  <EyeOff v-if="showPassword" class="h-4 w-4" aria-hidden="true" />
                  <Eye v-else class="h-4 w-4" aria-hidden="true" />
                </button>
              </div>
              <p class="text-[0.65rem] text-text-secondary">
                Minimal 8 karakter untuk masuk ke Web dan aplikasi mobile.
              </p>
            </div>
          </template>

          <template v-else>
            <div class="space-y-1.5">
              <label :for="emailId" class="block text-xs font-semibold text-text-primary">
                Email atau Username
              </label>
              <input
                :id="emailId"
                v-model="identity"
                type="text"
                autocomplete="username email"
                required
                placeholder="nama@ekalliptus.com atau username"
                class="h-11 w-full rounded-md border border-border-strong bg-surface px-3 text-sm text-text-primary focus:border-accent sm:h-10"
              />
            </div>

            <div class="space-y-1.5">
              <label :for="passwordId" class="block text-xs font-semibold text-text-primary">
                Kata Sandi
              </label>
              <div class="relative">
                <input
                  :id="passwordId"
                  v-model="password"
                  :type="showPassword ? 'text' : 'password'"
                  autocomplete="current-password"
                  required
                  placeholder="Minimal 8 karakter"
                  class="h-11 w-full rounded-md border border-border-strong bg-surface pl-3 pr-11 text-sm text-text-primary focus:border-accent sm:h-10 sm:pr-10"
                />
                <button
                  type="button"
                  :aria-label="showPassword ? 'Sembunyikan kata sandi' : 'Tampilkan kata sandi'"
                  class="absolute inset-y-0 right-0 flex w-11 items-center justify-center text-text-secondary hover:text-text-primary sm:w-10"
                  @click="showPassword = !showPassword"
                >
                  <EyeOff v-if="showPassword" class="h-4 w-4" aria-hidden="true" />
                  <Eye v-else class="h-4 w-4" aria-hidden="true" />
                </button>
              </div>
            </div>
          </template>

          <button
            type="submit"
            :disabled="pending || (mode === 'signup' && (claimLookupLoading || !claimPreview))"
            class="flex h-11 w-full items-center justify-center rounded-md bg-accent px-4 text-sm font-semibold text-on-accent hover:bg-accent-hover disabled:opacity-60 sm:h-10"
          >
            {{
              pending
                ? 'Memproses sesi...'
                : mode === 'signin'
                  ? 'Masuk ke Command Center'
                  : 'Aktifkan & Masuk'
            }}
          </button>
        </form>

        <p class="mt-5 border-t border-border pt-4 text-xs text-text-secondary">
          Bantuan akses atau reset akun:
          {{ ' ' }}
          <a
            href="mailto:alul@ekalliptus.com"
            class="font-semibold text-[#115E59] underline hover:text-accent dark:text-[#34D399]"
          >
            alul@ekalliptus.com
          </a>
        </p>
      </div>

      <div class="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-surface px-4 py-3 text-xs">
        <div class="min-w-0">
          <p class="font-semibold text-text-primary">Aplikasi Android MyEkalliptus</p>
          <p class="text-text-secondary">
            Absensi 1-Tap biometrik &amp; kontrol ERP langsung dari ponsel.
          </p>
        </div>
        <DownloadAppButton variant="card" />
      </div>
    </main>

    <footer class="mx-auto flex w-full max-w-5xl flex-wrap items-center justify-between gap-2 border-t border-border pt-4 text-xs text-text-secondary">
      <span>
        MyEkalliptus Enterprise Resource Planning · v{{ WEB_APP_VERSION }} (Build
        {{ WEB_APP_BUILD_NUMBER }})
      </span>
      <span>Kontak Resmi: alul@ekalliptus.com</span>
    </footer>
  </div>
</template>
