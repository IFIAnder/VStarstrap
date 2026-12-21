import './release-guard.js';
import './i18n.js';
import '@m3e/web/theme';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { applyOverlayTheme } from './overlay-controls.js';

const box = document.getElementById('danmaku');
const list = document.getElementById('list');
let max = 5;

function trim() {
  while (list.children.length > max) list.firstElementChild.remove();
}

function place(position) {
  const [vertical, horizontal] = String(position || 'middle-right').split('-');
  box.dataset.vertical = ['top', 'bottom'].includes(vertical) ? vertical : 'middle';
  box.dataset.align = ['left', 'center', 'right'].includes(horizontal) ? horizontal : 'right';
}

function append(payload) {
  const text = String(payload?.text ?? '');
  if (!text) return;
  const item = document.createElement('li');
  item.className = 'dm-item';
  const user = document.createElement('span');
  user.className = 'dm-user';
  user.textContent = String(payload?.username ?? '');
  const body = document.createElement('span');
  body.className = 'dm-text';
  body.textContent = text;
  item.append(user, body);
  list.append(item);
  trim();
}

async function init() {
  const theme = document.getElementById('appTheme');
  await listen('vstarstrap:danmaku-settings', async ({ payload }) => {
    place(payload.position);
    const opacity = Math.min(100, Math.max(0, Number(payload.opacity) || 0));
    box.style.setProperty('--dm-opacity', String(opacity / 100));
    max = Math.max(1, Number(payload.max) || 5);
    trim();
    try { await applyOverlayTheme(payload.theme); } catch (error) { console.error(error); }
  });
  await listen('vstarstrap:danmaku', ({ payload }) => append(payload));
  await listen('vstarstrap:danmaku-clear', () => list.replaceChildren());
  await theme.updateComplete;
  await invoke('danmaku_signal', { signal: 'ready' });
}

if (window.__TAURI_INTERNALS__) void init().catch(console.error);
