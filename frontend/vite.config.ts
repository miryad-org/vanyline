import { defineConfig } from 'vitest/config'
import vue from '@vitejs/plugin-vue'
import ui from '@nuxt/ui/vite'
import { fileURLToPath, URL } from 'node:url'

// https://vite.dev/config/
export default defineConfig({
  plugins: [
    vue(),
    ui(),
  ],
  resolve: {
    alias: {
      '@vanyline/ui': fileURLToPath(new URL('../packages/ui/src', import.meta.url)),
      '@vanyline/protocol': fileURLToPath(new URL('../packages/protocol/src', import.meta.url)),
    },
  },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test-setup.ts'],
    // Node 25+ active le localStorage natif par défaut ; on le désactive dans
    // les processus de test pour que celui de jsdom serve (contrat : tooling.sdd).
    execArgv: ['--no-experimental-webstorage'],
  },
  server: {
    proxy: {
      '/api': 'http://127.0.0.1:8080',
    },
  },
})
