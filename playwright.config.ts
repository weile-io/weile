import { defineConfig, devices } from '@playwright/test';

// Browser-Tests gegen die Vorschau im Browser (In-Memory-API mit Demo-Daten, siehe src/api/index.ts).
// Eigener Port, damit ein laufendes `npm run dev` (1420) nicht stört.
const port = 4173;

export default defineConfig({
  testDir: 'e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  use: { baseURL: `http://localhost:${port}`, trace: 'off' },
  projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }],
  webServer: {
    command: `npx vite --port ${port} --strictPort`,
    url: `http://localhost:${port}`,
    reuseExistingServer: !process.env.CI,
  },
});
