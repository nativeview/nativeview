import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

const nvWebEntry = decodeURIComponent(
  new URL('../src/index.ts', import.meta.url).pathname,
).replace(/^\/([A-Za-z]:)/, '$1');

export default defineConfig({
  plugins: [react()],
  resolve: {
    preserveSymlinks: true,
    alias: {
      '@nativeview/web': nvWebEntry,
    },
  },
  optimizeDeps: {
    exclude: ['@nativeview/embed-card'],
  },
  server: {
    fs: {
      allow: ['../../..'],
    },
  },
});
