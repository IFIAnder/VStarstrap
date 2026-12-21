import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { confirm } from '@tauri-apps/plugin-dialog';
import { translateText } from './i18n.js';

const $ = name => document.getElementById(`rb${name}`);
const labels = {
  friend_request_received: '收到好友申请',
  friend_request_sent: '已发送好友申请',
  friend_request_accepted: '已自动同意好友申请',
  friend_request_exists: '已是好友或申请已存在',
  friend_request_failed: '好友申请发送失败',
};

export async function bindLinker(desktop) {
  let saved, running = false, busy = false, revision = 0;
  const enabled = $('Enabled');
  const unavailable = '请在 Windows 桌面版使用 RB-Linker';
  const hint = (text, error = false) => {
    $('Hint').classList.toggle('is-error', error);
    $('Hint').textContent = text;
  };
  function expand(open) {
    $('Settings').hidden = !open;
    $('Edit').setAttribute('aria-expanded', String(open));
    $('Edit').textContent = open ? '收起' : '配置';
  }
  function controls() {
    enabled.checked = running;
    enabled.toggleAttribute('disabled', busy || !saved);
    for (const id of ['Room', 'Accept', 'Reply', 'Save', 'Forget']) {
      $(id).toggleAttribute('disabled', busy || !saved || running);
    }
    $('LauncherLogin').toggleAttribute('disabled', busy || running);
  }
  function renderConfig(result) {
    saved = result;
    $('Room').value = result.config.biliRoomId || '';
    const name = result.usingLauncher ? result.accountDisplayName || result.accountName || '已登录' : '';
    $('LauncherAccount').hidden = !name;
    $('LauncherAccount').textContent = name ? `使用启动器账号：${name}` : '';
    $('Forget').hidden = !result.hasAccount || result.usingLauncher;
    $('Accept').checked = result.config.autoAccept;
    $('Reply').checked = result.config.sendFeedback;
    controls();
  }
  function resetQr() {
    $('Login').hidden = true;
    $('Qr').removeAttribute('src');
  }
  async function refresh() {
    const request = ++revision;
    const status = await invoke('rb_linker_status');
    if (request !== revision) return;
    const changed = running !== status.running;
    running = status.running;
    controls();
    if (changed) hint(running ? '停止联动后可更改配置。' : '配置已保留。');
    // Login, room and Roblox checks are independent. In particular, a bad
    // room number shouldn't tell the user to scan the same account again.
    $('Verified').hidden = !status.biliVerified;
    const connected = running && status.bilibili === '已连接';
    const label = $('Status');
    label.classList.toggle('is-error', Boolean(status.error || status.biliError));
    label.classList.toggle('is-ok', connected && status.roblox === '已连接');
    let message = status.error;
    if (!message && !running) message = saved?.hasAccount ? `未启动 · 直播间 ${saved.config.biliRoomId}` : '未启动 · 请先登录 Roblox 账号';
    if (!message && !status.biliVerified) message = `B 站：${status.bilibili}`;
    if (!message) message = `直播间：${status.bilibili} · Roblox：${status.roblox}`;
    if (label.textContent !== message) label.textContent = message;
    $('Counts').hidden = !connected;
    if (connected) $('Counts').textContent = `已发送 ${status.sent} · 已同意 ${status.accepted} · 排队 ${status.queued}`;
    if (!status.hasQr) return resetQr();
    const url = await invoke('rb_linker_qr');
    if (request !== revision) return;
    if (!url?.startsWith('data:image/svg+xml;base64,')) return resetQr();
    $('Qr').src = url;
    $('Login').hidden = false;
  }
  function failure(error) {
    resetQr();
    $('Verified').hidden = $('Counts').hidden = true;
    $('Status').classList.remove('is-ok');
    $('Status').classList.add('is-error');
    $('Status').textContent = String(error);
  }
  async function save() {
    const room = $('Room').value.trim();
    if (!/^[1-9]\d*$/.test(room) || !Number.isSafeInteger(Number(room))) throw new Error('请输入有效的直播间号');
    if (!saved.hasAccount) throw new Error('请先在启动器右上角登录 Roblox 账号');
    const config = {
      ...saved.config, biliRoomId: Number(room),
      autoAccept: $('Accept').checked, sendFeedback: $('Reply').checked,
    };
    // The launcher account is read by the backend at start; only the
    // non-secret RB-Linker settings are stored here.
    if (JSON.stringify(config) !== JSON.stringify(saved.config)) {
      renderConfig(await invoke('rb_linker_save_config', { config, account: null }));
    }
    hint('联动配置已保存。');
  }
  async function action(run) {
    if (busy) return;
    busy = true;
    controls();
    try {
      await run();
      await refresh();
    } catch (error) {
      expand(true);
      hint(String(error?.message || error), true);
    } finally {
      busy = false;
      controls();
    }
  }
  $('Edit').addEventListener('click', () => expand($('Settings').hidden));
  $('LauncherLogin').addEventListener('click', () => {
    document.getElementById('accountChip')?.click();
  });
  controls();
  if (!desktop) return hint(unavailable);
  enabled.addEventListener('change', () => {
    const start = enabled.checked;
    void action(async () => {
      if (start) {
        await save();
        await invoke('rb_linker_start');
        expand(false);
      } else {
        resetQr();
        await invoke('rb_linker_stop');
      }
    });
  });
  $('Save').addEventListener('click', () => action(save));
  $('Forget').addEventListener('click', () => action(async () => {
    if (!await confirm(translateText('清除此设备保存的 B 站和 Roblox 登录信息？直播间号和联动设置将保留。'), { title: 'RB-Linker', kind: 'warning' })) return;
    await invoke('rb_linker_logout');
    renderConfig(await invoke('rb_linker_get_config'));
    $('Last').hidden = true;
    hint('已清除本机登录信息。');
  }));
  try {
    await listen('rb-linker-event', ({ payload }) => {
      if (!Object.hasOwn(labels, payload.type)) return;
      $('Last').textContent = `${labels[payload.type]} · ${payload.roblox_username || payload.roblox_input || payload.roblox_id}`;
      $('Last').hidden = false;
    });
    await listen('rb-linker-status', () => refresh().catch(failure));
    renderConfig(await invoke('rb_linker_get_config'));
    await refresh();
  } catch (error) { failure(error); }
}
