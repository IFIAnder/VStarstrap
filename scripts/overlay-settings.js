import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import '@m3e/web/checkbox';
import { bindChoice } from './overlay-controls.js';

export const overlayDefaults = {
  enabled: true, shortcut: 'Alt+F', saveShortcut: 'Alt+Shift+S', autoReplay: true, replaySeconds: 120, monitorFallback: false,
  hud: true, hudRegion: true, hudPerformance: true, hudClock: true, hudCapture: true, hudOpacity: 90, hudCompact: false,
  danmakuEnabled: true, danmakuShortcut: 'Alt+J', danmakuPosition: 'middle-right', danmakuOpacity: 55, danmakuMax: 5,
  perfAlerts: true, perfPingMs: 150, perfFps: 30,
};
const danmakuPositions = {
  'top-left': '左上', 'top-center': '顶部居中', 'top-right': '右上',
  'middle-left': '左侧居中', 'middle-center': '居中', 'middle-right': '右侧居中',
  'bottom-left': '左下', 'bottom-center': '底部居中', 'bottom-right': '右下',
};
export const replaySecondsChoices = [30, 60, 90, 120, 180, 300, 600];
const replayLabels = { 30: '30 秒', 60: '1 分钟', 90: '1 分 30 秒', 120: '2 分钟', 180: '3 分钟', 300: '5 分钟', 600: '10 分钟' };
export const replayLabel = seconds => replayLabels[seconds] || `${seconds} 秒`;
const replayHelp = seconds => `进入 Roblox 后，在内存中保留最近 ${replayLabel(seconds)}的画面和游戏声音。只在保存时写入 MP4。`;
const $ = id => document.getElementById(id);
const switches = {
  swOverlay: 'enabled', swAutoReplay: 'autoReplay', swOverlayHud: 'hud', swMonitorFallback: 'monitorFallback',
  hudRegion: 'hudRegion', hudPerformance: 'hudPerformance', hudClock: 'hudClock', hudCapture: 'hudCapture',
  swDanmaku: 'danmakuEnabled', swPerfAlerts: 'perfAlerts',
};
const keys = { overlayShortcut: 'shortcut', replayShortcut: 'saveShortcut', danmakuShortcut: 'danmakuShortcut' };
const display = chord => chord.replaceAll('+', ' + ');

function keyName(e) {
  if (e.metaKey || !(e.ctrlKey || e.shiftKey || e.altKey)) return;
  const key = /^(?:Key[A-Z]|Digit[0-9]|F(?:[1-9]|10|11))$/.test(e.code) && e.code.replace(/^(Key|Digit)/, '');
  if (!key) return;
  const name = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', key].filter(Boolean).join('+');
  return name === 'Alt+F4' ? null : name;
}

export function createOverlaySettings({ desktop, state, dirty, error, rejoin, rpc }) {
  let editing, lastSent, selectSize, selectMax, scheduled;
  function change(field, value) {
    state().overlay[field] = value;
    dirty();
    void sync();
  }
  async function sync() {
    const model = state();
    const prefs = model.overlay;
    // Temporary disables last for this run only. They mask the prefs sent to
    // the native overlay, while the saved config keeps its own switches.
    const overlayTemp = Boolean(model.overlayTempDisabled);
    const hudTemp = Boolean(model.hudTempDisabled);
    const effective = { ...prefs, enabled: prefs.enabled && !overlayTemp, hud: prefs.hud && !hudTemp };
    for (const [id, field] of Object.entries(switches)) $(id).checked = prefs[field];
    $('swOverlayHud').disabled = !prefs.enabled;
    $('swOverlayTemp').checked = overlayTemp;
    $('swHudTemp').checked = hudTemp;
    $('overlayTempNote').hidden = !overlayTemp;
    $('hudTempNote').hidden = !hudTemp;
    for (const control of $('hudSettings').querySelectorAll('m3e-checkbox, m3e-slider, m3e-button')) {
      control.disabled = !prefs.enabled || !prefs.hud;
    }
    $('hudOpacityThumb').value = prefs.hudOpacity;
    $('hudOpacityValue').textContent = `${prefs.hudOpacity}%`;
    selectSize?.(prefs.hudCompact ? 'compact' : 'standard');
    $('swDanmaku').disabled = !prefs.enabled;
    for (const control of $('danmakuSettings').querySelectorAll('m3e-slider, m3e-button, .danmaku-pos')) {
      control.disabled = !prefs.enabled || !prefs.danmakuEnabled;
    }
    $('danmakuOpacityThumb').value = prefs.danmakuOpacity;
    $('danmakuOpacityValue').textContent = `${prefs.danmakuOpacity}%`;
    for (const button of $('danmakuPosition').querySelectorAll('.danmaku-pos')) {
      button.setAttribute('aria-pressed', String(button.dataset.pos === prefs.danmakuPosition));
    }
    $('danmakuPositionName').textContent = danmakuPositions[prefs.danmakuPosition] || '';
    selectMax?.(String(prefs.danmakuMax));
    $('swPerfAlerts').disabled = !prefs.enabled;
    for (const control of $('perfAlertSettings').querySelectorAll('m3e-slider')) {
      control.disabled = !prefs.enabled || !prefs.perfAlerts;
    }
    $('perfPingThumb').value = prefs.perfPingMs;
    $('perfPingValue').textContent = `${prefs.perfPingMs} ms`;
    $('perfFpsThumb').value = prefs.perfFps;
    $('perfFpsValue').textContent = `${prefs.perfFps} FPS`;
    for (const [id, field] of Object.entries(keys)) {
      $(id).textContent = editing === id ? '请按组合键…' : display(prefs[field]);
      $(id).setAttribute('aria-pressed', String(editing === id));
    }
    const replay = $('selReplaySeconds');
    if (replay) {
      const want = String(replaySecondsChoices.includes(prefs.replaySeconds) ? prefs.replaySeconds : 120);
      if (String(replay.value) !== want) replay.value = want;
    }
    const help = $('autoReplayHelp');
    if (help) help.textContent = replayHelp(prefs.replaySeconds);
    if (!desktop || !model.desktopReady) return;
    // Lit publishes the HCT roles on update. The native HUD uses those same
    // resolved colors, including high contrast and custom seeds.
    const theme = $('appTheme');
    await theme.updateComplete;
    const roles = ['surface', 'surface-container-high', 'on-surface', 'primary', 'error', 'on-error'];
    const hud = Object.fromEntries(roles.map(role => [role, window.VStarstrapMonet.readComputedHex(theme, '--sys-' + role)]));
    const args = { prefs: effective, theme: { ...model.theme, scheme: model.theme.followSystem ? (window.matchMedia?.('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : model.theme.scheme, contrast: model.contrast, hud } };
    const next = JSON.stringify(args);
    if (next === lastSent) return;
    lastSent = next;
    void invoke('configure_overlay', args).catch(e => { lastSent = null; error(String(e)); });
  }
  function bind() {
    selectSize = bindChoice($('hudSize'), value => change('hudCompact', value === 'compact'));
    selectMax = bindChoice($('danmakuMax'), value => change('danmakuMax', Number(value)));
    for (const button of $('danmakuPosition').querySelectorAll('.danmaku-pos')) {
      button.addEventListener('click', () => {
        if (state().overlay.danmakuPosition !== button.dataset.pos) change('danmakuPosition', button.dataset.pos);
      });
    }
    for (const [id, thumb, output, field, render] of [
      ['danmakuOpacity', 'danmakuOpacityThumb', 'danmakuOpacityValue', 'danmakuOpacity', v => `${v}%`],
      ['perfPingAlert', 'perfPingThumb', 'perfPingValue', 'perfPingMs', v => `${v} ms`],
      ['perfFpsAlert', 'perfFpsThumb', 'perfFpsValue', 'perfFps', v => `${v} FPS`],
    ]) {
      $(id).addEventListener('input', () => {
        const value = Math.round(Number($(thumb).value));
        $(output).textContent = render(value);
        state().overlay[field] = value;
        dirty();
        cancelAnimationFrame(scheduled);
        scheduled = requestAnimationFrame(() => sync());
      });
    }
    $('hudOpacity').addEventListener('input', () => {
      const value = Math.round(Number($('hudOpacityThumb').value));
      $('hudOpacityValue').textContent = `${value}%`;
      state().overlay.hudOpacity = value;
      dirty();
      cancelAnimationFrame(scheduled);
      scheduled = requestAnimationFrame(() => sync());
    });
    for (const [id, field] of Object.entries(switches)) {
      $(id).addEventListener('change', () => change(field, $(id).checked));
    }
    $('swOverlayTemp')?.addEventListener('change', () => {
      state().overlayTempDisabled = $('swOverlayTemp').checked;
      void sync();
    });
    $('swHudTemp')?.addEventListener('change', () => {
      state().hudTempDisabled = $('swHudTemp').checked;
      void sync();
    });
    $('selReplaySeconds')?.addEventListener('change', () => {
      const value = Number($('selReplaySeconds').value);
      if (replaySecondsChoices.includes(value)) change('replaySeconds', value);
    });
    for (const [id, field] of Object.entries(keys)) {
      const end = () => { editing = null; sync(); };
      $(id).addEventListener('click', () => {
        editing = editing === id ? null : id;
        $(id).focus();
        sync();
      });
      $(id).addEventListener('focusout', () => { if (editing === id) end(); });
      $(id).addEventListener('keydown', e => {
        if (editing !== id || e.key === 'Tab') return;
        e.stopPropagation();
        e.preventDefault();
        if (e.repeat || ['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
        if (e.key === 'Escape') return end();
        const chord = keyName(e);
        if (!chord) return error('请搭配 Ctrl、Alt 或 Shift，使用字母、数字或 F1–F11');
        const taken = Object.entries(keys).some(([, other]) => other !== field && state().overlay[other] === chord);
        if (taken) return error('菜单、回放和弹幕回复不能使用相同快捷键');
        $('hotkeyStatus').textContent = '';
        state().overlay[field] = chord;
        dirty();
        end();
      }, true);
    }
    $('flagsRejoin').addEventListener('click', async () => {
      if (!desktop) return error('请在 Windows 桌面版中使用');
      try {
        const { room } = await invoke('overlay_snapshot');
        if (!room?.link) return error('请开启活动追踪，并在单个 Player 中加入公开服务器');
        await rejoin(room.jobId);
      } catch (e) { error(String(e)); }
    });
  }
  async function events() {
    await listen('vstarstrap:hotkey-status', e => { $('hotkeyStatus').textContent = e.payload; });
    await listen('vstarstrap:rejoin', ({payload}) => rejoin(payload.job, payload.rematch));
    await listen('vstarstrap:overlay-replay', e => change('autoReplay', e.payload));
    await listen('vstarstrap:overlay-rpc', e => rpc(e.payload));
    $('stopCapture').addEventListener('click', () => {
      void invoke('overlay_action', { action: 'stop' }).catch(e => error(String(e)));
    });
    await listen('vstarstrap:capture', e => {
      const { recording, replay, monitor, message, encoder, pending, saving } = e.payload;
      $('stopCapture').hidden = !(recording || replay);
      const text = pending ? '正在准备采集…' : recording || replay ?
        [monitor ? '显示器' : '游戏窗口', encoder, recording && '录制中', saving ? '正在保存回放…' : replay && '自动缓冲中'].filter(Boolean).join(' · ') :
        message || '';
      if ($('captureInfo').textContent !== text) $('captureInfo').textContent = text;
    });
  }
  return { bind, events, sync };
}
