<script setup lang="ts">
import { useQuery, useQueryClient } from '@tanstack/vue-query';
import { CheckCircle2, History, Sparkles } from 'lucide-vue-next';
import { computed, ref } from 'vue';
import { erpApi, type AppVersionCheckResponse } from '../lib/api.ts';
import { applyWebUpdate, WEB_APP_BUILD_NUMBER, WEB_APP_VERSION } from '../lib/appVersion.ts';
import AppChangelogModal from './AppChangelogModal.vue';
import AppUpdateModal from './AppUpdateModal.vue';

defineOptions({ inheritAttrs: false });

defineProps<{
  isOwner: boolean;
  collapsed: boolean;
}>();

const queryClient = useQueryClient();
const changelogOpen = ref(false);
const manualUpdateResult = ref<AppVersionCheckResponse | null>(null);
const checking = ref(false);

const versionQuery = useQuery({
  queryKey: ['app', 'version', 'web'],
  queryFn: () => erpApi.app.checkVersion('web', WEB_APP_VERSION, WEB_APP_BUILD_NUMBER),
  staleTime: 5 * 60_000,
  retry: false,
});

const result = computed(() => versionQuery.data.value ?? null);
const hasUpdate = computed(() => Boolean(result.value?.has_update && result.value?.latest));

async function handleCheckNow() {
  checking.value = true;
  try {
    const fresh = await erpApi.app.checkVersion('web', WEB_APP_VERSION, WEB_APP_BUILD_NUMBER);
    queryClient.setQueryData(['app', 'version', 'web'], fresh);
    if (fresh.has_update && fresh.latest) {
      changelogOpen.value = false;
      manualUpdateResult.value = fresh;
    }
  } finally {
    checking.value = false;
  }
}

function handlePublished() {
  void queryClient.invalidateQueries({ queryKey: ['app', 'version'] });
}

function handleManualUpdate(url?: string | null) {
  void applyWebUpdate(url);
}
</script>

<template>
  <button
    v-bind="$attrs"
    type="button"
    :title="`Versi v${WEB_APP_VERSION} (Build ${WEB_APP_BUILD_NUMBER})`"
    class="mt-1 flex min-h-11 w-full items-center gap-2 rounded-md px-2 py-1.5 text-[11px] font-medium transition-colors lg:min-h-0"
    :class="[
      hasUpdate
        ? 'bg-warning-soft text-[#92400E] dark:text-[#FCD34D]'
        : 'text-text-secondary hover:bg-surface-subtle hover:text-text-primary',
      collapsed ? 'justify-center' : 'justify-between',
    ]"
    @click="changelogOpen = true"
  >
    <span class="inline-flex items-center gap-1.5 truncate">
      <Sparkles v-if="hasUpdate" class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <History v-else class="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
      <span v-if="!collapsed" class="truncate">
        {{
          hasUpdate && result?.latest
            ? `Update v${result.latest.version}`
            : `v${WEB_APP_VERSION} · Changelog`
        }}
      </span>
    </span>
    <CheckCircle2
      v-if="!collapsed && !hasUpdate"
      class="h-3 w-3 shrink-0 text-accent"
      aria-hidden="true"
    />
  </button>

  <AppChangelogModal
    :open="changelogOpen"
    :result="result"
    :is-owner="isOwner"
    :checking="checking"
    @close="changelogOpen = false"
    @check-update="() => void handleCheckNow()"
    @published="handlePublished"
  />

  <AppUpdateModal
    :open="Boolean(manualUpdateResult)"
    :result="manualUpdateResult"
    @later="manualUpdateResult = null"
    @update="handleManualUpdate"
  />
</template>
