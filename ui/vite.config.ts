import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { fileURLToPath } from 'node:url';
import { releaseUiEvidence } from '../tools/release/ui-evidence.ts';

const local = (file: string) => fileURLToPath(new URL(file, import.meta.url));
const releaseEvidence = process.env.ORDER_RELEASE_UI_EVIDENCE;
export default defineConfig({
  root: local('.'),
  plugins: [svelte(), ...(releaseEvidence ? [releaseUiEvidence(local('..'), releaseEvidence)] : [])],
  server: { port: 1420, strictPort: true, host: '127.0.0.1' },
  build: {
    target: 'es2022',
    rollupOptions: {
      input: { launcher: local('launcher.html'), popup: local('popup.html'), settings: local('settings.html') },
    },
  },
});
