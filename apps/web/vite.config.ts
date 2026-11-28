import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// 데스크톱 앱: Tauri IPC(invoke)로 코어를 부른다.
// 브라우저 개발: `/rpc`를 개발용 다리(dp-dev, 기본 25590, `DP_DEV`로 바꿈)로 넘긴다.
const DEV = process.env.DP_DEV ?? 'http://127.0.0.1:25590';

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 5174,
    strictPort: true,
    proxy: {
      '/rpc': { target: DEV, changeOrigin: true },
    },
  },
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
  },
});
