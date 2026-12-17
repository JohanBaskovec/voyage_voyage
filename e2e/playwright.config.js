// Tests du site dans un vrai navigateur. Voir README.md (« Développement »).
const { defineConfig, devices } = require('@playwright/test');

const port = process.env.VOYAGE_TEST_PORT || '8099';
const baseURL = `http://127.0.0.1:${port}`;

module.exports = defineConfig({
  testDir: 'tests',
  // Les tests partagent un serveur et se suivent (création de comptes...).
  workers: 1,
  fullyParallel: false,
  forbidOnly: !!process.env.CI,
  timeout: 30_000,
  expect: { timeout: 10_000 },
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    baseURL,
    locale: 'fr-FR',
    trace: 'off',
  },
  projects: [
    { name: 'setup', testMatch: /seed\.setup\.js/ },
    {
      name: 'site',
      dependencies: ['setup'],
      use: { ...devices['Desktop Chrome'] },
    },
  ],
  webServer: {
    command: 'bash start-server.sh',
    url: `${baseURL}/healthz`,
    reuseExistingServer: false,
    timeout: 60_000,
    stdout: 'ignore',
    stderr: 'pipe',
  },
});
