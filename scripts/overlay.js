import "./release-guard.js";
import './i18n.js';
import '@m3e/web/theme';
import '@m3e/web/button';
import '@m3e/web/button-group';
import '@m3e/web/icon-button';
import '@m3e/web/switch';
import '@m3e/web/slider';
import './icons.js';
import './monet.js';
import { createLayoutEditor } from './overlay-layout.js';
import { applyOverlayTheme, duration } from './overlay-controls.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

const $ = id => document.getElementById(id);
const desktop = Boolean(window.__TAURI_INTERNALS__);
const { hydrate, svg } = window.VStarstrapIcons;
hydrate();
let room, mixer, lastCaptureMessage, feedbackTimer, updateId = 0;
let recordingStart, latestCapture, timer, iconRequest = 0, captureRevision = 0;
const copyNames = { placeId: 'Place ID', jobId: 'Job ID', link: '直连链接', serverIp: '服务器 IP' };
// Server type follows how the join was made: private-server links and reserved
// teleports have no public join URL, everything else is a public server.
function serverKind(room) {
  if (!room) return '';
  if (room.link) return '公开服务器';
  if (room.reserved) return '保留服务器';
  return room.restricted ? '私人服务器' : '非公开服务器';
}
let visible = false;
let autoReplay = true;
const drawer = $('drawer');
const layoutEditor = createLayoutEditor({ desktop, feedback, resetFeedback });
// Windows clips and moves the native WebView as a single unit. Only the
// standalone browser preview needs to move the dialog inside the viewport.
document.documentElement.classList.toggle('native-sheet', desktop);
function resetCopyIcons() {
  for (const icon of document.querySelectorAll('[data-copy] .ico')) icon.innerHTML = svg(icon.dataset.ico);
}
function resetFeedback() {
  clearTimeout(feedbackTimer);
  $('feedback').removeAttribute('data-error');
  $('feedback').removeAttribute('data-notice');
  $('feedback').textContent = desktop ? '按 Esc 返回游戏' : '请在 Windows 桌面版中使用';
  resetCopyIcons();
}
function feedback(text, error = false) {
  clearTimeout(feedbackTimer);
  $('feedback').textContent = String(text?.message || text);
  $('feedback').toggleAttribute('data-error', error);
  $('feedback').toggleAttribute('data-notice', true);
  feedbackTimer = setTimeout(resetFeedback, error ? 6500 : 3200);
}
const fail = error => feedback(error, true);
function action(action, job = null) {
  return invoke('overlay_action', { action, job }).catch(fail);
}
function tick() {
  if (room?.started) $('elapsed').textContent = duration(Date.now() / 1000 - room.started);
  if (recordingStart != null) $('recordLabel').textContent = `停止录制 · ${duration((performance.now() - recordingStart) / 1000)}`;
}
async function loadIcon() {
  const request = ++iconRequest;
  const image = $('roomIcon');
  image.hidden = true;
  image.removeAttribute('src');
  if (!visible || !desktop || !room) return;
  try {
    const src = await invoke('overlay_room_icon');
    if (request !== iconRequest || !src?.startsWith('data:image/png;base64,')) return;
    image.src = src;
    await image.decode();
    if (request === iconRequest) image.hidden = false;
  } catch { /* The local brand mark remains visible when artwork is unavailable. */ }
}
function replayText(seconds) {
  if (seconds < 60) return `${seconds} 秒`;
  const minutes = Math.floor(seconds / 60);
  const rest = seconds % 60;
  return rest ? `${minutes} 分 ${rest} 秒` : `${minutes} 分钟`;
}
function renderCapture(status = {}) {
  const { recording, replay, encoder, pending, monitor, seconds = 0, saving, message } = status;
  recordingStart = recording && Number.isFinite(status.recordingElapsedMs) ? performance.now() - status.recordingElapsedMs : null;
  if (recordingStart == null) $('recordLabel').textContent = recording ? '取消录制' : '开始录制';
  tick();
  if ($('record').hasAttribute('data-recording') !== Boolean(recording)) {
    $('record').querySelector('.ico').innerHTML = svg(recording ? 'stop' : 'record');
    $('record').toggleAttribute('data-recording', Boolean(recording));
  }
  $('record').disabled = !desktop;
  $('saveLabel').textContent = saving ? '正在保存…' : replay && seconds ? `保存最近 ${replayText(seconds)}` : '保存回放';
  $('save').disabled = !desktop || !autoReplay || !replay || pending || !seconds || saving;
  $('saveChord').hidden = !autoReplay || !replay;
  $('replayStatus').textContent = !autoReplay ? '未开启' :
    !replay ? (message && !message.startsWith('已保存') ? '回放不可用' : '未在缓冲') :
    pending || !seconds ? '正在缓冲回放…' :
    saving ? '正在保存…' : `已缓冲 ${replayText(seconds)}`;
  $('encoder').textContent = pending ? '正在准备采集…' : encoder ? `${monitor ? '显示器' : '窗口'} · ${encoder}` : '';
  if (visible && message && message !== lastCaptureMessage) feedback(message, !message.startsWith('已保存') && !message.startsWith('正在'));
  if (visible) lastCaptureMessage = message;
}
function render({ theme, prefs, layout, room: current, rpc, rpcAvailable, tracking, capture, temp }) {
  layoutEditor.update(layout);
  autoReplay = prefs?.autoReplay !== false;
  void applyOverlayTheme(theme);
  const changed = current?.jobId !== room?.jobId || current?.placeId !== room?.placeId;
  room = current;
  if (changed) {
    details(false);
    resetCopyIcons();
    void loadIcon();
  }
  $('details').hidden = !room;
  $('roomActions').hidden = !room?.link;
  const kind = serverKind(room);
  const pingMs = room && Number.isFinite(room.pingMs) ? room.pingMs : null;
  const connectMs = room && Number.isFinite(room.connectMs) ? room.connectMs : null;
  const pingText = pingMs != null ? `Ping ${pingMs} ms` : connectMs != null ? `建连 ${connectMs} ms` : '';
  const pingValue = pingMs != null ? `${pingMs} ms` : connectMs != null ? `建连 ${connectMs} ms` : '';
  const fpsText = room && Number.isFinite(room.fps) ? `${room.fps} FPS` : '';
  $('experience').textContent = $('experience').title = room?.title || 'Roblox Player';
  $('region').textContent = !tracking ? '在「集成」开启活动追踪以识别房间' : !room ? '等待加入服务器' : room.region || '地区未知';
  $('region').hidden = !$('region').textContent;
  $('serverType').hidden = !room;
  $('serverType').textContent = kind;
  $('playTime').hidden = !room?.started;
  $('roomPing').hidden = !pingText;
  $('pingText').textContent = pingText;
  $('roomFps').hidden = !fpsText;
  $('fpsText').textContent = fpsText;
  $('place').textContent = room?.placeId || '';
  $('job').textContent = room?.jobId || '';
  $('serverKind').textContent = kind;
  $('serverIp').textContent = room?.serverIp || '';
  $('pingValue').textContent = pingValue || '—';
  $('fpsValue').textContent = fpsText || '—';
  $('link').textContent = room?.link || '';
  $('linkLabel').hidden = $('roomLink').hidden = !room?.link;
  $('copy').disabled = $('rejoin').disabled = $('rematch').disabled = !room?.link;
  $('autoReplay').checked = autoReplay;
  $('autoReplay').disabled = $('media').disabled = !desktop;
  $('rpc').checked = Boolean(rpc);
  $('rpc').toggleAttribute('disabled', !tracking || !rpcAvailable);
  $('rpcHint').textContent = !tracking ? '请先开启活动追踪' : !rpcAvailable ? '请在集成中填写 Application ID' : rpc ? '正在共享游戏状态' : '未共享游戏状态';
  $('tempOverlay').checked = Boolean(temp?.overlay);
  $('tempHud').checked = Boolean(temp?.hud);
  if (prefs) {
    $('saveChord').textContent = prefs.saveShortcut.replaceAll('+', '\u2009+\u2009');
  }
  renderCapture(capture);
}
async function refresh() {
  const ticket = ++updateId;
  const revision = captureRevision;
  const data = await invoke('overlay_snapshot');
  if (revision !== captureRevision) data.capture = latestCapture;
  if (ticket === updateId) render(data);
}

// Coalesce slider writes without queuing stale levels behind the IPC round trip.
let requested = {}, writing = false;
async function audio(change = {}) {
  Object.assign(requested, change);
  if (writing) return;
  writing = true;
  try {
    do {
      const args = requested;
      requested = {};
      mixer = await invoke('overlay_audio', args);
      if (!visible) return;
      $('mute').disabled = $('volume').disabled = false;
      $('mute').setAttribute('aria-pressed', String(mixer.muted));
      $('mute').setAttribute('aria-label', mixer.muted ? '取消静音' : '静音 Roblox');
      $('mute').querySelector('.ico').innerHTML = svg(mixer.muted ? 'muted' : 'volume');
      if (requested.volume === undefined) {
        $('volumeThumb').value = mixer.volume;
        $('percent').textContent = `${mixer.volume}%`;
      }
    } while (Object.keys(requested).length);
  } catch (error) {
    $('mute').disabled = $('volume').disabled = true;
    $('percent').textContent = '—';
    if (visible) fail(error);
  } finally { writing = false; }
}

function details(expanded) {
  $('details').setAttribute('aria-expanded', String(expanded));
  $('roomIds').hidden = !expanded;
}
$('details').addEventListener('click', () => details($('roomIds').hidden));
function requestClose() {
  if (!visible) return;
  if (desktop) void action('close');
  else void leave();
}
$('close').addEventListener('click', requestClose);
drawer.addEventListener('cancel', event => {
  event.preventDefault();
  requestClose();
});
for (const button of document.querySelectorAll('[data-copy]')) button.addEventListener('click', async () => {
  const key = button.dataset.copy;
  const text = room?.[key];
  if (!text) return;
  try {
    await navigator.clipboard.writeText(text);
    if (text !== room?.[key]) return;
    resetCopyIcons();
    button.querySelector('.ico').innerHTML = svg('check');
    feedback(`已复制 ${copyNames[key]}`);
  } catch { fail('无法写入剪贴板，请重试'); }
});
for (const id of ['rejoin', 'rematch']) $(id).addEventListener('click', () => { if (room?.link) void action(id, room.jobId); });
$('autoReplay').addEventListener('change', () => { $('autoReplay').checked = autoReplay; void action('replay'); });
$('media').addEventListener('click', () => action('media'));
$('screenshot').disabled = !desktop;
$('screenshot').addEventListener('click', async () => {
  if ($('screenshot').disabled) return;
  $('screenshot').disabled = true;
  try {
    await invoke('overlay_action', { action: 'screenshot' });
    feedback('截图已保存到「视频 / VStarstrap」');
  } catch (error) { fail(error); }
  finally { $('screenshot').disabled = false; }
});
$('rpc').addEventListener('change', () => { $('rpc').checked = !$('rpc').checked; void action('rpc'); });
for (const [id, key] of [['tempOverlay', 'overlay'], ['tempHud', 'hud']]) {
  $(id).addEventListener('change', () => {
    void invoke('overlay_temp', { [key]: $(id).checked }).catch(fail);
  });
}
$('mute').addEventListener('click', () => audio({ muted: !mixer.muted }));
$('volume').addEventListener('input', () => {
  const volume = Math.round(Number($('volumeThumb').value));
  $('percent').textContent = `${volume}%`;
  void audio({ volume });
});
for (const id of ['record', 'save']) $(id).addEventListener('click', () => action(id));

function enter() {
  if (visible || !drawer.open || drawer.hasAttribute('data-closing')) return;
  visible = true;
  drawer.setAttribute('data-shown', '');
  if (desktop) {
    void audio();
    void loadIcon();
    timer = setInterval(tick, 1000);
    tick();
  }
}

async function leave() {
  if (drawer.hasAttribute('data-closing')) return;
  visible = false;
  ++iconRequest;
  clearInterval(timer);
  requested = {};
  ++updateId;
  clearTimeout(feedbackTimer);
  drawer.setAttribute('data-closing', '');
  // Don't expose the controller background during the native exit slide.
  // Rust destroys this WebView after its last frame, even if JS is suspended.
  if (desktop) return;
  drawer.removeAttribute('data-shown');
  const slide = drawer.getAnimations().filter(a => a.transitionProperty === 'transform');
  await Promise.allSettled(slide.map(a => a.finished));
  drawer.close();
}

async function init() {
  if (desktop) {
    await listen('vstarstrap:overlay-open', enter);
    await listen('vstarstrap:overlay-close', leave);
    await listen('vstarstrap:overlay-update', () => refresh().catch(fail));
    // The encoder can finish starting between the initial snapshot and the
    // native slide-in. Keep the controls current even before the first paint.
    await listen('vstarstrap:capture', e => {
      captureRevision++;
      latestCapture = e.payload;
      renderCapture(latestCapture);
    });
    await refresh();
  } else render({});
  resetFeedback();
  await $('appTheme').updateComplete;
  drawer.showModal();
  // Lay out the first frame while the HWND is still hidden. A hidden WebView2
  // may suspend rAF, so the ready handshake never waits for a paint callback.
  drawer.getBoundingClientRect();
  if (desktop) await invoke('overlay_action', { action: 'ready' });
  else enter();
}
init().catch(error => {
  fail(error);
  if (desktop) void action('dismissed');
});
