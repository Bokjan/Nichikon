import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';
import { compress } from './build/compress.ts';
import { early } from './build/early.ts';
import { worker } from './build/worker.ts';

/** Where `pnpm dev` finds the server. */
const server = process.env.NICHIKON_DEV_SERVER ?? 'http://127.0.0.1:8080';

export default defineConfig({
  plugins: [react(), early(), worker(), compress()],
  build: {
    // Small images would become data: URLs, which the Content-Security-Policy does not allow.
    assetsInlineLimit: 0,
    // Many licences ask for their text to be passed on with the program.
    license: { fileName: 'licenses.txt' },
  },
  server: {
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    // Written as an object, because the short form changes the Host header. The server compares that
    // with the origin of a request if the browser does not send Sec-Fetch-Site.
    proxy: { '/api': { target: server, changeOrigin: false } },
  },
  test: {
    environment: 'jsdom',
    environmentOptions: { jsdom: { url: 'https://battery.example/' } },
    setupFiles: ['src/test/setup.ts'],
    // The others are left out, but the colours have a test.
    css: { include: [/tokens\.css/] },
    restoreMocks: true,
    unstubGlobals: true,
    unstubEnvs: true,
  },
});
