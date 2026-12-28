/// <reference types="vitest/config" />
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const outside = ['../CHANGELOG.md', '../LICENSE', '../THIRD_PARTY.md', '../crates/anicli/LICENSE']
const icon = '../apps/desktop/icons/icon.png'

export default defineConfig({
  plugins: [react()],
  // Из корня репозитория интерфейсу нужны только история изменений, лицензии и иконка.
  server: { port: 5173, strictPort: true, fs: { allow: ['.', icon, ...outside, ...outside.map((file) => `${file}?raw`)] } },
  test: { environment: 'node', include: ['src/**/*.test.ts'] },
})
