import './release-guard.js';
import './i18n.js';
import '@m3e/web/theme';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { applyOverlayTheme } from './overlay-controls.js';

const form = document.getElementById('reply');
const input = document.getElementById('text');
const send = document.getElementById('send');
const message = document.getElementById('error');
let busy = false;

function fail(text) {
  message.textContent = text;
  message.hidden = !text;
}

function reset() {
  busy = false;
  send.disabled = false;
  fail('');
}

function open() {
  reset();
  form.hidden = false;
  input.value = '';
  requestAnimationFrame(() => input.focus());
}

async function close() {
  form.hidden = true;
  fail('');
  reset();
  try { await invoke('danmaku_input_close'); } catch (error) { console.error(error); }
}

async function submit() {
  if (busy) return;
  const text = input.value.trim();
  if (!text) {
    fail('请输入要发送的弹幕');
    input.focus();
    return;
  }
  busy = true;
  send.disabled = true;
  fail('');
  try {
    await invoke('danmaku_send', { text });
    busy = false;
    await close();
  } catch (error) {
    busy = false;
    send.disabled = false;
    fail(String(error));
    input.focus();
  }
}

async function init() {
  const theme = document.getElementById('appTheme');
  form.addEventListener('submit', event => { event.preventDefault(); void submit(); });
  document.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || form.hidden) return;
    event.preventDefault();
    void close();
  });
  await listen('vstarstrap:danmaku-input', async ({ payload }) => {
    try { await applyOverlayTheme(payload.theme); } catch (error) { console.error(error); }
    open();
  });
  await theme.updateComplete;
  await invoke('danmaku_signal', { signal: 'ready' });
}

if (window.__TAURI_INTERNALS__) void init().catch(console.error);
