<script setup lang="ts">
import { useQuery, useQueryClient } from '@tanstack/vue-query';
import { computed, ref } from 'vue';
import { erpApi } from '../lib/api.ts';
import {
  applyWebUpdate,
  getSnoozedUpdateBuild,
  setSnoozedUpdateBuild,
  WEB_APP_BUILD_NUMBER,
  WEB_APP_VERSION,
} from '../lib/appVersion.ts';
import AppUpdateModal from './AppUpdateModal.vue';

defineProps<{
  isOwner: boolean;
}>();

const queryClient = useQueryClient();
const dismissedBuild = ref<number | null>(getSnoozedUpdateBuild());

const versionQuery = useQuery({
  queryKey: ['app', 'version', 'web'],
  queryFn: () => erpApi.app.checkVersion('web', WEB_APP_VERSION, WEB_APP_BUILD_NUMBER),
  staleTime: 5 * 60_000,
  refetchOnWindowFocus: true,
  retry: false,
});

const data = computed(() => versionQuery.data.value ?? null);
const latest = computed(() => data.value?.latest ?? null);
const shouldShow = computed(() =>
  Boolean(data.value?.has_update && latest.value && dismissedBuild.value !== latest.value.build_number),
);

function handleLater() {
  if (latest.value) {
    setSnoozedUpdateBuild(latest.value.build_number);
    dismissedBuild.value = latest.value.build_number;
  }
}

function handleUpdate(url?: string | null) {
  void queryClient.invalidateQueries({ queryKey: ['app', 'version'] });
  void applyWebUpdate(url);
}
</script>

<template>
  <AppUpdateModal
    :open="shouldShow"
    :result="data"
    @later="handleLater"
    @update="handleUpdate"
  />
</template>
