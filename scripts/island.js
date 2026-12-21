import "./release-guard.js";
import './i18n.js';
import '@m3e/web/theme';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { createVStarstrapIsland } from './vstarstrap-island.js';
import { applyOverlayTheme } from './overlay-controls.js';

// Rust owns the FIFO. One acknowledgement per actual event, after the final
// exit frame. No demo cycle, fabricated names, shortcut or implicit first toast.
async function init() {
  const theme = document.getElementById('appTheme');
  const island = createVStarstrapIsland(document.getElementById('island'));
  const signal = signal => invoke('island_signal', { signal });
  await listen('vstarstrap:overlay-theme', ({ payload }) => applyOverlayTheme(payload));
  await listen('vstarstrap:island', async ({ payload }) => {
    try {
      await applyOverlayTheme(payload.theme);
      await island.show(payload.notice, payload.fromBottom);
    } finally {
      await signal('done');
    }
  });
  await theme.updateComplete;
  await signal('ready');
}
if (window.__TAURI_INTERNALS__) void init().catch(console.error);
