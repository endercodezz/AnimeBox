/// <reference types="vitest/config" />
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const outside = ['../CHANGELOG.md', '../LICENSE', '../THIRD_PARTY.md', '../crates/anicli/LICENSE']

export default defineConfig({
  plugins: [react()],
  // Из корня репозитория интерфейсу нужны только история изменений и лицензии.
  server: { port: 5173, strictPort: true, fs: { allow: ['.', ...outside, ...outside.map((file) => `${file}?raw`)] } },
  test: { environment: 'node', include: ['src/**/*.test.ts'] },
})
