import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Relative asset paths, so the bundle works at / on a Flicks server (`flicks serve --web`) and on
// any static or dev server. Routes are in the hash, since the server only serves files that exist.
export default defineConfig({
  base: './',
  plugins: [react()],
  // The brand marks live in the repo's assets/ folder.
  server: { fs: { allow: ['../..'] } },
  build: { target: 'es2022', assetsDir: 'assets', sourcemap: false, chunkSizeWarningLimit: 900 },
});
