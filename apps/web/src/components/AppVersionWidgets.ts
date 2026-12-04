export function formatFileSizeMb(bytes?: string | number | null): string | null {
  if (bytes === null || bytes === undefined) return null;
  const num = typeof bytes === 'number' ? bytes : Number(bytes);
  if (!Number.isFinite(num) || num <= 0) return null;
  const mb = num / (1024 * 1024);
  return `${mb >= 10 ? mb.toFixed(1) : mb.toFixed(2)} MB`;
}

export { default as AppUpdateModal } from './AppUpdateModal.vue';
export { default as AppChangelogModal } from './AppChangelogModal.vue';
export { default as AppVersionWatcher } from './AppVersionWatcher.vue';
export { default as SidebarVersionTrigger } from './SidebarVersionTrigger.vue';
export { default as DownloadAppModal } from './DownloadAppModal.vue';
export { default as DownloadAppButton } from './DownloadAppButton.vue';
