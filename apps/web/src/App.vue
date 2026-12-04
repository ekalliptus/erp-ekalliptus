<script setup lang="ts">
import { useQuery, useQueryClient } from '@tanstack/vue-query';
import { AlertTriangle, RefreshCw } from 'lucide-vue-next';
import { computed, onErrorCaptured, provide, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { ApiError, erpApi } from './lib/api.ts';
import { authClient, clearAccessTokenCache } from './lib/auth.ts';
import { isChunkLoadError, lazyComponent, tryReloadOnceForStaleChunk } from './lib/lazyWithRetry.ts';
import { ME_KEY } from './lib/me.ts';
import AppShellBootSkeleton from './components/AppShellBootSkeleton.vue';
import ErrorState from './components/ErrorState.vue';
import ModulePageSkeleton from './components/ModulePageSkeleton.vue';

const AppShell = lazyComponent(() => import('./components/AppShell.vue'));

const queryClient = useQueryClient();
const route = useRoute();
const router = useRouter();
const sessionHook = authClient.useSession();

const hasUser = computed(() => Boolean(sessionHook.data.value?.user));
const capturedError = ref<unknown>(null);

const meQuery = useQuery({
  queryKey: ['me'],
  queryFn: erpApi.fetchMe,
  enabled: hasUser,
  retry: false,
});

provide(
  ME_KEY,
  computed(() => {
    if (!meQuery.data.value) {
      throw new Error('Profil karyawan belum tersedia.');
    }
    return meQuery.data.value;
  }),
);

watch(
  () => meQuery.data.value,
  (me) => {
    if (!me) return;
    if (typeof Notification !== 'undefined' && Notification.permission === 'granted') {
      void import('./lib/notifications.ts')
        .then((m) => m.enableWebNotifications())
        .catch(() => null);
    }
  },
  { immediate: true },
);

watch(
  [() => sessionHook.isPending.value, hasUser, () => route.path],
  ([isPending, signedIn, pathname]) => {
    if (isPending) return;
    if (!signedIn && pathname !== '/login') {
      void router.replace('/login');
    } else if (signedIn && pathname === '/login') {
      void router.replace('/');
    }
  },
  { immediate: true },
);

watch(
  () => route.fullPath,
  () => {
    capturedError.value = null;
  },
);

onErrorCaptured((err) => {
  capturedError.value = err;
  if (isChunkLoadError(err)) {
    tryReloadOnceForStaleChunk();
  }
  return false;
});

async function handleLoginSuccess(): Promise<void> {
  await sessionHook.refetch();
  await queryClient.invalidateQueries({ queryKey: ['me'] });
  await router.replace('/');
}

async function handleSignOutFromError(): Promise<void> {
  await authClient.signOut();
  clearAccessTokenCache();
  queryClient.clear();
  await router.replace('/login');
}

function reloadPage(): void {
  window.location.reload();
}

const meErrorMessage = computed(() => {
  const err = meQuery.error.value;
  if (err instanceof ApiError && err.status === 403) {
    return 'Akun login Anda belum terdaftar di tabel karyawan MyEkalliptus. Hubungi administrator (alul@ekalliptus.com).';
  }
  return err instanceof Error
    ? err.message
    : 'Tidak dapat memuat profil karyawan dari API MyEkalliptus.';
});

const capturedIsChunkError = computed(() => isChunkLoadError(capturedError.value));
const capturedMessage = computed(() =>
  capturedError.value instanceof Error
    ? capturedError.value.message
    : 'Terjadi kesalahan saat memuat halaman.',
);
</script>

<template>
  <AppShellBootSkeleton
    v-if="sessionHook.isPending.value"
    label="Memverifikasi sesi MyEkalliptus..."
  />

  <AppShellBootSkeleton
    v-else-if="!hasUser && route.path !== '/login'"
    label="Mengarahkan ke halaman masuk..."
  />

  <RouterView
    v-else-if="!hasUser || route.path === '/login'"
    v-slot="{ Component }"
  >
    <component :is="Component" @success="handleLoginSuccess" />
  </RouterView>

  <AppShellBootSkeleton
    v-else-if="meQuery.isLoading.value"
    label="Memuat workspace ERP dan matriks RBAC..."
  />

  <div
    v-else-if="meQuery.isError.value || !meQuery.data.value"
    class="flex min-h-screen flex-col items-center justify-center bg-canvas p-4"
  >
    <div class="w-full max-w-lg space-y-4">
      <ErrorState
        :message="meErrorMessage"
        @retry="() => void meQuery.refetch()"
      />
      <div class="flex justify-center">
        <button
          type="button"
          class="min-h-11 rounded-md border border-border-strong bg-surface px-4 py-2 text-xs font-semibold text-text-primary hover:bg-surface-subtle sm:min-h-0"
          @click="void handleSignOutFromError()"
        >
          Keluar & Ganti Akun
        </button>
      </div>
    </div>
  </div>

  <AppShell
    v-else
    :me="meQuery.data.value"
    @navigate="(to) => void router.push(to)"
    @signed-out="() => void router.replace('/login')"
  >
    <div v-if="capturedError" class="mx-auto my-12 w-full max-w-lg px-4">
      <div
        role="alert"
        class="flex flex-col items-center gap-4 rounded-xl border border-border bg-surface p-6 text-center shadow-sm"
      >
        <div
          class="flex h-11 w-11 items-center justify-center rounded-full bg-danger-soft text-[#991B1B] dark:text-[#FCA5A5]"
        >
          <AlertTriangle class="h-5 w-5" aria-hidden="true" />
        </div>
        <div class="space-y-1.5">
          <h2 class="font-display text-base font-bold text-text-primary">
            {{ capturedIsChunkError ? 'Pembaruan Aplikasi Tersedia' : 'Terjadi Gangguan pada Halaman' }}
          </h2>
          <p class="text-xs leading-relaxed text-text-secondary">
            {{
              capturedIsChunkError
                ? 'Versi aplikasi di server telah diperbarui sehingga modul halaman lama tidak lagi tersedia. Muat ulang halaman untuk mengambil versi terbaru.'
                : capturedMessage
            }}
          </p>
        </div>
        <div class="flex flex-wrap items-center justify-center gap-2 pt-1">
          <button
            type="button"
            class="inline-flex h-11 cursor-pointer items-center gap-1.5 rounded-md bg-accent px-4 text-xs font-semibold text-on-accent hover:bg-accent-hover sm:h-9"
            @click="reloadPage"
          >
            <RefreshCw class="h-3.5 w-3.5" aria-hidden="true" />
            Muat Ulang Halaman
          </button>
          <button
            v-if="!capturedIsChunkError"
            type="button"
            class="inline-flex h-11 cursor-pointer items-center gap-1.5 rounded-md border border-border-strong bg-surface-subtle px-4 text-xs font-semibold text-text-primary hover:bg-surface sm:h-9"
            @click="capturedError = null"
          >
            Coba Lagi
          </button>
        </div>
      </div>
    </div>

    <RouterView v-else v-slot="{ Component }">
      <Suspense>
        <component :is="Component" :me="meQuery.data.value" />
        <template #fallback>
          <ModulePageSkeleton :variant="route.meta.skeletonVariant ?? 'dashboard'" />
        </template>
      </Suspense>
    </RouterView>
  </AppShell>
</template>
