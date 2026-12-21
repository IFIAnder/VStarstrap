import "../../scripts/release-guard.js";
import "../../scripts/i18n.js";
import { translateText } from "../../scripts/i18n.js";
import '@m3e/web/theme';
import '@m3e/web/icon-button';
import '@m3e/web/switch';
import '@m3e/web/loading-indicator';
import '@m3e/web/progress-indicator';
import { Channel, invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open } from '@tauri-apps/plugin-dialog';
import './icons.js';
import './monet.js';
import './installer.js';

const api = window.VStarstrapInstallerAPI;
const message = error => String(error?.message || error);

async function connect() {
  if (!isTauri()) {
    api.init();
    return;
  }
  const win = getCurrentWindow();
  const close = () => win.close().catch(error => api.toast(message(error)));
  const minimize = document.getElementById('minimizeBtn');
  minimize.hidden = document.getElementById('closeBtn').hidden = false;
  minimize.addEventListener('click', () => win.minimize());
  api.on('close', close);
  api.on('browseDirectory', async event => {
    event.preventDefault();
    try {
      const path = await open({ directory: true, multiple: false, title: translateText('选择 VStarstrap 安装目录') });
      if (path) api.setInstallPath(path);
    } catch (error) { api.toast(message(error)); }
  });
  api.on('start', async event => {
    event.preventDefault();
    const progress = new Channel();
    progress.onmessage = update => api.setProgress(update);
    try {
      const path = await invoke('installer_execute', { request: event.detail, progress });
      api.complete(path);
    } catch (error) { api.fail(message(error)); }
    finally { progress.onmessage = () => {}; }
  });
  api.on('cancel', () => invoke('installer_cancel').catch(error => api.cancelFailed(message(error))));
  api.on('launch', async () => {
    const button = document.getElementById('completeLaunchBtn');
    button.disabled = true;
    try { await invoke('installer_launch'); await close(); }
    catch (error) { button.disabled = false; api.toast(message(error)); }
  });
  api.on('downloadLatest', async event => {
    event.preventDefault();
    const progress = new Channel();
    progress.onmessage = update => api.setProgress(update);
    try {
      await invoke('installer_download_latest', { progress });
    } catch (error) { api.fail(message(error)); }
    finally { progress.onmessage = () => {}; }
  });

  const info = await invoke('installer_info');
  api.init(info);
  if (!info.uninstallOnly) {
    api.setUpdateChecking(true);
    invoke('installer_check_update')
      .then(update => api.setUpdateInfo(update))
      .catch(() => api.setUpdateInfo(null));
  }
}

connect().catch(error => {
  document.getElementById('closeBtn').addEventListener('click', () => getCurrentWindow().close());
  document.getElementById('heroSub').textContent = message(error);
  document.getElementById('welcomeSplitWrap').hidden = true;
});
