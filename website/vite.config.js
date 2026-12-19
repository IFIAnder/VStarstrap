import { defineConfig, loadEnv } from 'vite';
import release from './api/release.js';
import { renderPage } from './src/components/page.js';

function localRelease(server) {
  server.middlewares.use((req, res, next) => {
    if (req.url.split('?')[0] === '/api/release') return release(req, res);
    next();
  });
}

export default defineConfig(({ mode }) => {
  const { SITE_URL, VERCEL_PROJECT_PRODUCTION_URL } = loadEnv(mode, process.cwd(), '');
  const origin = SITE_URL || (VERCEL_PROJECT_PRODUCTION_URL && `https://${VERCEL_PROJECT_PRODUCTION_URL}`);
  return {
    appType: 'mpa',
    plugins: [{
      name: 'vstarstrap-pages',
      configureServer: localRelease,
      configurePreviewServer: localRelease,
      transformIndexHtml: {
        order: 'pre',
        handler(html) {
          const entry = html.match(/<!-- page:(zh|en):(home|download) -->/);
          return entry ? renderPage(entry[1], entry[2], origin ? new URL(origin).origin : '') : html;
        },
      },
    }],
    build: {
      target: 'es2022',
      rollupOptions: {input: ['index.html', 'download/index.html', 'en/index.html', 'en/download/index.html']},
    },
  };
});
