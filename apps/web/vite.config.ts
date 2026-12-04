import path from 'node:path';
import { fileURLToPath } from 'node:url';
import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vite';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  envDir: path.resolve(__dirname, '../..'),
  plugins: [vue(), tailwindcss()],
  server: {
    port: 5173,
    strictPort: true,
  },
  preview: {
    port: 5173,
    strictPort: true,
  },
  build: {
    target: 'es2022',
    rollupOptions: {
      output: {
        // Vendor dipecah dari chunk aplikasi supaya cache browser tidak hangus
        // setiap kali kode aplikasi berubah (vue, tanstack, supabase berubah jarang).
        manualChunks(id) {
          if (!id.includes('node_modules')) return undefined;
          if (id.includes('@vladmandic/face-api') || id.includes('@tensorflow')) return 'vendor-faceapi';
          if (id.includes('@tanstack')) return 'vendor-tanstack';
          if (id.includes('firebase')) return 'vendor-firebase';
          if (id.includes('@supabase')) return 'vendor-supabase';
          if (/[\\/]node_modules[\\/](vue|@vue|vue-router)[\\/]/.test(id)) return 'vendor-vue';
          return undefined;
        },
      },
    },
  },
});
