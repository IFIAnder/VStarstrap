import { invoke } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { translateText } from './i18n.js';

const byId = id => document.getElementById(id);
const MAX_BYTES = 64 * 1024 ** 2;
const previewFamily = 'VStarstrapGamePreview';
const families = {
  'Builder Sans': "'Inter', 'Noto Sans SC', sans-serif",
  Inter: "'Inter', 'Noto Sans SC', sans-serif",
  'Noto Sans SC': "'Noto Sans SC', sans-serif",
  'JetBrains Mono': "'JetBrains Mono', 'Noto Sans SC', monospace",
  Custom: `'${previewFamily}', 'Noto Sans SC', sans-serif`
};

export function fontLabel(state) {
  return state.font === 'Custom' ? state.customFont?.name || '本地字体' : state.font;
}

// Configuration backups contain only a display name and a content ID, never
// a trusted source path. Desktop imports validate the bytes again in Rust.
export function fontMetadata(custom) {
  if (custom == null) return null;
  const { id, name } = custom;
  if (typeof id !== 'string' || !/^[a-f0-9]{64}$/.test(id) || typeof name !== 'string' ||
      !name.trim() || [...name].length > 128 || /[\x00-\x1f\x7f-\x9f/\\:]/.test(name)) {
    throw new Error('字体信息无效，请重新导入字体');
  }
  return { id, name };
}

async function loadFace(bytes) {
  try {
    return await new FontFace(previewFamily, bytes).load();
  } catch {
    throw new Error('无法读取字体，请选择有效的 TTF、OTF 或 TTC 文件');
  }
}

export function createGameFonts({ desktop, getState, changed }) {
  const select = byId('selFont');
  const input = byId('gameFontFile');
  const pick = byId('importFontBtn');
  const reset = byId('resetFontBtn');
  const status = byId('fontImportStatus');
  const sample = byId('fontPreviewSample');
  const segments = byId('fontScope').querySelectorAll('m3e-button-segment');
  let preview = null;
  let generation = 0;

  function message(text, error = false) {
    status.classList.toggle('is-error', error);
    status.textContent = text;
  }

  function cachePreview(id, face) {
    if (preview) document.fonts.delete(preview.face);
    document.fonts.add(face);
    preview = { id, face };
  }

  async function render() {
    const ticket = ++generation;
    const { font, customFont, fontScope } = getState();
    pick.disabled = false;
    select.value = font;
    reset.disabled = font === 'Builder Sans';
    for (const segment of segments) segment.checked = segment.value === fontScope;
    sample.style.fontFamily = families[font] || families['Builder Sans'];
    byId('fontPreviewLabel').textContent = font === 'Builder Sans' ? '默认字体示意' : '游戏内字体预览';
    if (font !== 'Custom') {
      message(customFont ? `已导入 ${customFont.name}，在字体列表中选择「本地字体」即可使用。` : '支持 TTF、OTF、TTC，单个文件不超过 64 MiB。');
      return;
    }
    if (preview?.id !== customFont?.id || !preview) {
      // Do not show an older file under the new file's name while IPC is pending.
      sample.style.fontFamily = families['Builder Sans'];
      try {
        if (!desktop || !customFont) throw new Error('未找到字体文件，请重新导入或恢复默认');
        message(`正在读取 ${customFont.name}`);
        const bytes = await invoke('read_game_font', { id: customFont.id });
        const face = await loadFace(bytes);
        if (ticket !== generation) return;
        cachePreview(customFont.id, face);
        sample.style.fontFamily = families.Custom;
      } catch (error) {
        if (ticket !== generation) return;
        byId('fontPreviewLabel').textContent = '默认字体示意';
        message(String(error?.message || error), true);
        return;
      }
    }
    message(desktop ? `${customFont.name} · 保存后下次启动 Player 时生效。` : `${customFont.name} · 网页预览仅在本次会话中生效。`);
  }

  function choose(font) {
    getState().font = font;
    void render();
    changed();
  }

  function checkFontFile(name, size) {
    if (!/\.(ttf|otf|ttc)$/i.test(name)) throw new Error('请选择 TTF、OTF 或 TTC 字体文件');
    if (!size || size > MAX_BYTES) throw new Error('字体文件为空或超过 64 MiB');
    if ([...name].length > 128) throw new Error('字体文件名过长，请缩短到 128 个字符以内');
  }

  async function importBytes(name, bytes) {
    const ticket = ++generation;
    pick.disabled = true;
    try {
      const face = await loadFace(bytes);
      if (ticket !== generation) return;
      const id = desktop ? await invoke('import_game_font', new Uint8Array(bytes)) :
        Array.from(new Uint8Array(await crypto.subtle.digest('SHA-256', bytes)), b => b.toString(16).padStart(2, '0')).join('');
      if (ticket !== generation) return;
      getState().customFont = fontMetadata({ name, id });
      cachePreview(id, face);
      choose('Custom');
    } catch (error) {
      if (ticket === generation) message(String(error?.message || error), true);
    } finally {
      if (ticket === generation) pick.disabled = false;
    }
  }

  select.addEventListener('change', () => {
    if (select.value === 'Custom' && !getState().customFont) {
      select.value = getState().font;
      input.click();
    } else if (Object.hasOwn(families, select.value)) choose(select.value);
  });
  reset.addEventListener('click', () => choose('Builder Sans'));
  for (const segment of segments) segment.addEventListener('change', () => {
    if (!segment.checked) return;
    getState().fontScope = segment.value;
    changed();
  });
  pick.addEventListener('click', async () => {
    if (!desktop) { input.click(); return; }
    if (pick.disabled) return;
    pick.disabled = true;
    try {
      // WebView2 never opens its file chooser for a hidden <input type="file">
      // here, so use the native dialog plugin and read the picked file in Rust.
      const path = await open({
        multiple: false,
        title: translateText('选择字体文件'),
        filters: [{ name: translateText('字体文件'), extensions: ['ttf', 'otf', 'ttc'] }]
      });
      if (!path) return;
      const name = String(path).split(/[\\/]/).pop() || '字体文件.ttf';
      checkFontFile(name, 1);
      const bytes = await invoke('read_chosen_file', { path, maxBytes: MAX_BYTES });
      checkFontFile(name, bytes.byteLength);
      await importBytes(name, bytes);
    } catch (error) {
      message(String(error?.message || error), true);
    } finally {
      pick.disabled = false;
    }
  });
  input.addEventListener('change', async () => {
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      checkFontFile(file.name, file.size);
      await importBytes(file.name, await file.arrayBuffer());
    } catch (error) {
      message(String(error?.message || error), true);
    }
  });
  return { render };
}
