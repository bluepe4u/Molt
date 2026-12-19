import { defineConfig } from 'astro/config';

export default defineConfig({
  devToolbar: { enabled: false },
  site: process.env.SITE_URL,
  trailingSlash: 'always',
  // Allow previews under a subdirectory, e.g. /Molt/ on GitHub Pages.
  base: process.env.BASE_PATH || '/',
});
