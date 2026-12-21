import './release-guard.js';
import './i18n.js';
import '@m3e/web/theme';
import './icons.js';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

const DWELL = 5200;
const EXIT = 260;
// The window is 232px tall with a 50px card and 6px gap; four cards fit.
const MAX_CARDS = 4;
const stack = document.getElementById('noticeStack');
const timers = new Set();
let active = 0;
let doneTimer = 0;

const prefersReduced = () => window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

function applyTheme(theme) {
  const el = document.getElementById('appTheme');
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

function makeCard(payload) {
  const card = document.createElement('div');
  card.className = 'notice-card';
  card.dataset.phase = 'enter';
  const avatar = document.createElement('img');
  avatar.className = 'notice-avatar';
  avatar.alt = '';
  const fallback = document.createElement('span');
  fallback.className = 'notice-avatar-fallback';
  fallback.setAttribute('aria-hidden', 'true');
  fallback.innerHTML = window.VStarstrapIcons.svg('user');
  const copy = document.createElement('div');
  copy.className = 'notice-copy';
  const title = document.createElement('div');
  title.className = 'notice-title';
  title.textContent = payload?.title || 'VStarstrap';
  const detail = document.createElement('div');
  detail.className = 'notice-detail';
  detail.textContent = payload?.detail || '';
  copy.append(title, detail);
  const badge = document.createElement('div');
  badge.className = 'notice-badge';
  badge.textContent = payload?.badge || '';
  card.append(avatar, fallback, copy, badge);
  if (payload?.avatar) {
    avatar.src = payload.avatar;
    avatar.hidden = false;
    fallback.hidden = true;
    avatar.addEventListener('error', () => { avatar.hidden = true; fallback.hidden = false; }, { once: true });
  } else {
    avatar.hidden = true;
    fallback.hidden = false;
  }
  return card;
}

// FLIP: keep the remaining cards visually where they were, then let them glide
// to their new slots as the stack grows or shrinks.
function shift(mutate) {
  const cards = [...stack.children];
  const before = new Map(cards.map(card => [card, card.getBoundingClientRect().top]));
  mutate();
  if (prefersReduced()) return;
  for (const card of cards) {
    if (!card.isConnected) continue;
    const from = before.get(card);
    const to = card.getBoundingClientRect().top;
    if (from == null || Math.abs(from - to) < 0.5) continue;
    card.animate([{ transform: `translateY(${from - to}px)` }, { transform: 'none' }], {
      duration: 280, easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
    });
  }
}

function scheduleDone() {
  clearTimeout(doneTimer);
  doneTimer = setTimeout(async () => {
    if (stack.children.length) return;
    try {
      await invoke('notice_done');
    } catch (_) {
      // The window is hidden by the backend; nothing else to do.
    }
  }, 240);
}

function expire(card) {
  if (!card.isConnected) return;
  card.dataset.phase = 'exit';
  const timer = setTimeout(() => {
    timers.delete(timer);
    if (!card.isConnected) return;
    shift(() => card.remove());
    active = Math.max(0, active - 1);
    if (!active) scheduleDone();
  }, prefersReduced() ? 0 : EXIT);
  timers.add(timer);
}

function add(payload) {
  if (!stack) return;
  clearTimeout(doneTimer);
  const card = makeCard(payload);
  shift(() => {
    if (stack.children.length >= MAX_CARDS) {
      const oldest = stack.firstElementChild;
      if (oldest) {
        oldest.remove();
        active = Math.max(0, active - 1);
      }
    }
    stack.append(card);
  });
  active += 1;
  // Two frames so the browser paints the starting state before the transition.
  requestAnimationFrame(() => requestAnimationFrame(() => { card.dataset.phase = 'shown'; }));
  const timer = setTimeout(() => {
    timers.delete(timer);
    expire(card);
  }, DWELL);
  timers.add(timer);
}

function clearStack() {
  clearTimeout(doneTimer);
  for (const timer of timers) clearTimeout(timer);
  timers.clear();
  stack.replaceChildren();
  active = 0;
}

async function init() {
  const theme = document.getElementById('appTheme');
  await listen('vstarstrap:notice', event => { add(event.payload || {}); });
  await listen('vstarstrap:notice-clear', () => clearStack());
  void loadTheme();
  if (theme?.updateComplete) await theme.updateComplete;
  await invoke('notice_ready');
}

if (window.__TAURI_INTERNALS__) void init().catch(console.error);
