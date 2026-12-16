/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { readFileSync } from 'node:fs';

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf-8')) as { version: string };

// Tauri erwartet einen festen Port (siehe src-tauri/tauri.conf.json).
export default defineConfig({
  plugins: [react()],
  // Versionsnummer für „Über Weile“ (dieselbe steht in tauri.conf.json und src-tauri/Cargo.toml).
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ['**/src-tauri/**', '**/target/**'] } },
  build: { target: 'es2022', chunkSizeWarningLimit: 2000 },
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}', 'scripts/**/*.test.ts'],
    coverage: {
      provider: 'v8',
      include: ['src/lib/**', 'src/api/memory.ts', 'src/views/**', 'src/components/**'],
      thresholds: { lines: 80, branches: 70, functions: 75, statements: 80 },
    },
  },
});
