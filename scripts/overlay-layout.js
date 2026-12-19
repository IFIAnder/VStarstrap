import { bindChoice } from './overlay-controls.js';
import { invoke } from '@tauri-apps/api/core';

const $ = id => document.getElementById(id);
const defaults = { island: { x: 50, y: 0 }, hud: { x: 100, y: 0 }, menu: { x: 100, y: 50 } };
const help = {
  island: '显示进服、录制、截图和好友申请等通知。',
  hud: '在主界面「集成」中选择胶囊显示项。',
  menu: '控制面板会在下次打开时移到新位置。',
};
const names = ['左上角', '顶部居中', '右上角', '左侧居中', '正中间', '右侧居中', '左下角', '底部居中', '右下角'];
const steps = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const clamp = value => Math.max(0, Math.min(100, value));

// This editor is entirely inside the Alt+F drawer. No mouse listeners on the
// game or the click-through windows. Only an explicit Save crosses IPC.
export function createLayoutEditor({ desktop, feedback, resetFeedback }) {
  const editor = $('layoutEditor');
  const grid = $('layoutGrid');
  const preview = $('layoutPreview');
  const buttons = [...editor.querySelectorAll('[data-step]')];
  let saved = defaults, draft, part = 'island', saving = false;

  function render() {
    const { x, y } = draft[part];
    preview.dataset.part = part;
    preview.dataset.edge = x === 100 ? 'right' : x === 0 ? 'left' : 'floating';
    preview.style.setProperty('--pos-x', `${x}%`);
    preview.style.setProperty('--pos-y', `${y}%`);
    $('layoutX').value = `${x}%`;
    $('layoutY').value = `${y}%`;
    const preset = x % 50 || y % 50 ? -1 : (y * 3 + x) / 50;
    $('layoutPosition').textContent = names[preset] || '自定义';
    $('layoutHelp').textContent = help[part];
    Array.from(grid.children).forEach((cell, i) => cell.setAttribute('aria-pressed', String(i === preset)));
    for (const button of buttons) {
      const [dx, dy] = steps[button.dataset.step];
      button.disabled = x + dx !== clamp(x + dx) || y + dy !== clamp(y + dy);
    }
  }
  function focusPreview() {
    (grid.querySelector('[aria-pressed="true"]') || grid.children[4]).focus({ preventScroll: true });
  }
  function show(edit) {
    $('gameControls').hidden = $('gameFooter').hidden = $('openLayout').hidden = edit;
    document.querySelector('#drawer header .game-mark').hidden = edit;
    editor.hidden = $('layoutActions').hidden = $('layoutBack').hidden = !edit;
    $('openLayout').setAttribute('aria-expanded', String(edit));
    $('menuTitle').textContent = edit ? '叠加层位置' : 'VStarstrap.';
    $('layoutError').hidden = true;
    if (edit) {
      draft = structuredClone(saved);
      editor.scrollTop = 0;
      render();
      focusPreview();
    } else {
      draft = null;
      $('openLayout').focus({ preventScroll: true });
    }
  }
  function move(key, amount) {
    const [dx, dy] = steps[key];
    const { x, y } = draft[part];
    draft[part] = { x: clamp(x + dx * amount), y: clamp(y + dy * amount) };
    render();
  }
  names.forEach((name, i) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.setAttribute('aria-label', name);
    button.addEventListener('click', () => {
      draft[part] = { x: i % 3 * 50, y: Math.floor(i / 3) * 50 };
      render();
    });
    grid.append(button);
  });
  bindChoice($('layoutParts'), value => {
    if (!draft) return;
    part = value;
    render();
  });
  // After a pointer selection the next arrow should nudge the preview, not
  // switch components. Keyboard-only users keep the segment's radio navigation.
  $('layoutParts').addEventListener('click', e => { if (e.detail > 0) focusPreview(); });
  buttons.forEach(button => button.addEventListener('click', e => move(button.dataset.step, e.shiftKey ? 5 : 1)));
  editor.addEventListener('keydown', e => {
    if (saving || e.altKey || e.ctrlKey || e.metaKey || !Object.hasOwn(steps, e.key)) return;
    // Arrow keys within the group select a component, elsewhere they nudge it.
    if ($('layoutParts').contains(e.target)) return;
    e.preventDefault();
    move(e.key, e.shiftKey ? 5 : 1);
  });
  $('openLayout').addEventListener('click', () => { resetFeedback(); show(true); });
  for (const id of ['layoutBack', 'layoutCancel']) $(id).addEventListener('click', () => { if (!saving) show(false); });
  $('layoutReset').addEventListener('click', () => {
    draft[part] = { ...defaults[part] };
    render();
  });
  $('layoutSave').addEventListener('click', async () => {
    if (!draft || saving) return;
    if (!desktop) {
      $('layoutError').textContent = '请在 Windows 桌面版保存位置。';
      $('layoutError').hidden = false;
      return;
    }
    saving = editor.inert = $('layoutActions').inert = true;
    try {
      await invoke('save_overlay_layout', { layout: draft });
      saved = draft;
      show(false);
      feedback('叠加层位置已保存');
    } catch (error) {
      $('layoutError').textContent = `保存失败：${error?.message || error}`;
      $('layoutError').hidden = false;
    } finally {
      saving = editor.inert = $('layoutActions').inert = false;
    }
  });
  return {
    update(layout) {
      // Room and capture updates can arrive mid-edit. Never rebase a draft
      // on those snapshots or bring a stale layout back after a successful save.
      if (layout && !draft && saved === defaults) saved = layout;
    },
  };
}
