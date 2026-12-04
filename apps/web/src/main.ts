import './styles/app.css';
import { QueryClient, VueQueryPlugin } from '@tanstack/vue-query';
import { createApp } from 'vue';
import App from './App.vue';
import { installGlobalChunkErrorRecovery } from './lib/lazyWithRetry.ts';
import { initTheme } from './lib/theme.ts';
import { router } from './router.ts';

installGlobalChunkErrorRecovery();
initTheme();

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      gcTime: 10 * 60_000,
      refetchOnWindowFocus: false,
      retry: 1,
    },
  },
});

const rootEl = document.getElementById('root');
if (!rootEl) {
  throw new Error('Root element #root tidak ditemukan.');
}

createApp(App).use(VueQueryPlugin, { queryClient }).use(router).mount(rootEl);
