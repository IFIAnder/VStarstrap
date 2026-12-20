import './release-guard.js';
import '@m3e/web/theme';
import './icons.js';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

const DWELL = 5200;
const $ = id => document.getElementById(id);
window.VStarstrapIcons.hydrate();

let sequence = 0;

function applyTheme(theme) {
  const el = $('appTheme');
  if (!el || !theme || !theme.color) return;
  for (const key of ['scheme', 'color', 'variant', 'contrast']) {
    if (theme[key]) el.setAttribute(key, theme[key]);
  }
  el.setAttribute('motion', theme.expressiveMotion === false ? 'standard' : 'expressive');
  window.VStarstrapMonet.apply(el.getAttribute('color'), el.getAttribute('scheme'), el.getAttribute('variant'), false);
}

async function loadTheme() {
  try {
    const backend = await invoke('load_backend_state');
    applyTheme(backend?.config?.theme);
  } catch (_) {
    // Keep the default lavender theme.
  }
}

async function show(payload) {
  const card = $('noticeCard');
  if (!card) return;
  const token = ++sequence;
  $('noticeTitle').textContent = payload?.title || 'VStarstrap';
  $('noticeDetail').textContent = payload?.detail || '';
  $('noticeBadge').textContent = payload?.badge || '';
  const avatar = $('noticeAvatar');
  const fallback = $('noticeAvatarFallback');
  if (payload?.avatar) {
    avatar.src = payload.avatar;
    avatar.hidden = false;
    fallback.hidden = true;
  } else {
    avatar.hidden = true;
    fallback.hidden = false;
  }
  card.dataset.phase = 'enter';
  card.hidden = false;
  requestAnimationFrame(() => {
    if (token === sequence) card.dataset.phase = 'shown';
  });
  await new Promise(resolve => setTimeout(resolve, DWELL));
  if (token !== sequence) return;
  card.dataset.phase = 'exit';
  await new Promise(resolve => setTimeout(resolve, 260));
  if (token !== sequence) return;
  card.hidden = true;
  try {
    await invoke('notice_done');
  } catch (_) {
    // The window is hidden by the backend; nothing else to do.
  }
}

async function init() {
  const theme = $('appTheme');
  await listen('vstarstrap:notice', event => { void show(event.payload || {}); });
  void loadTheme();
  if (theme?.updateComplete) await theme.updateComplete;
  await invoke('notice_ready');
}

if (window.__TAURI_INTERNALS__) void init().catch(console.error);
