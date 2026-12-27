import react from '@vitejs/plugin-react';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [react(), tailwindcss()],
  build: { license: { fileName: 'licenses.md' } },
  server: { proxy: { '/api': 'http://localhost:3777', '/mcp': 'http://localhost:3777' } },
});
