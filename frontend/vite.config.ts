/// <reference types="vitest/config" />
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [react()],
  // Из корня репозитория интерфейсу нужна только история изменений: её показывает «Что нового».
  server: { port: 5173, strictPort: true, fs: { allow: ['.', '../CHANGELOG.md', '../CHANGELOG.md?raw'] } },
  test: { environment: 'node', include: ['src/**/*.test.ts'] },
})
