import { getCurrentWindow } from '@tauri-apps/api/window';
import { invoke } from '@tauri-apps/api/core';
import { createVStarLoader } from './vstar-loader.js';
import '../styles/launch.css';

const byId = id => document.getElementById(id);

export function createLaunchWindow({ desktop, onCancel, report }) {
  const win = desktop ? getCurrentWindow() : null;
  const surface = byId('launchWindow');
  const root = document.documentElement;
  root.classList.toggle('desktop', desktop);
  const block = byId('launchBlock');
  const bar = byId('launchProgressBar');
  const log = byId('launchLogBox');
  const toggle = byId('toggleLaunchLogBtn');
  const action = byId('stopLaunchBtn');
  const reopen = byId('showLaunchLogBtn');
  const prompt = byId('launchPrompt');
  const promptTitle = byId('launchPromptTitle');
  const promptText = byId('launchPromptText');
  const promptContinue = byId('launchPromptContinue');
  const promptCancel = byId('launchPromptCancel');
  const sample = block.cloneNode(true);
  for (const el of [sample, ...sample.querySelectorAll('*')]) {
    el.removeAttribute('id');
    el.removeAttribute('aria-controls');
  }
  const stage = byId('splashPreviewBox');
  stage.append(sample);
  const animateLogo = createVStarLoader(block.querySelector('.launch-emblem'));
  // offset* measures the untransformed card. Observing both boxes also covers
  // tab changes, a different style and late font/component layout.
  const fitSample = new ResizeObserver(() => {
    if (!sample.offsetWidth || !sample.offsetHeight) return;
    const scale = Math.min(.72, (stage.clientWidth - 44) / sample.offsetWidth,
      (stage.clientHeight - 36) / sample.offsetHeight);
    sample.style.setProperty('--preview-scale', Math.max(0, scale));
  });
  fitSample.observe(stage);
  fitSample.observe(sample);

  const theme = byId('appTheme');
  const shell = document.querySelector('.app-shell');
  const background = [shell, byId('mobileNav')];
  const scroll = document.querySelector('.scroll-area');
  let unlisten, previousFocus, scrollTop;
  let phase = 'idle';
  let compact = false;
  let drag = null;
  let regionUpdate = Promise.resolve();
  let timer;
  let preview = false;
  let updating = false;
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');

  function syncLogo() {
    animateLogo(!surface.hidden && !document.hidden && !reduced.matches &&
      theme.getAttribute('motion') === 'expressive' && !block.dataset.result);
  }
  document.addEventListener('visibilitychange', syncLogo);

  function style(name) {
    for (const card of [block, sample]) {
      card.dataset.style = name;
      card.querySelector('m3e-linear-progress-indicator').variant =
        name === 'm3e' && !reduced.matches && theme.getAttribute('motion') === 'expressive' ? 'wavy' : 'flat';
      card.querySelector('.launch-actions m3e-button:last-child').variant = name === 'fluent' ? 'outlined' : 'tonal';
    }
    syncLogo();
  }
  reduced.addEventListener('change', () => style(block.dataset.style));

  function setLogs(expanded) {
    log.hidden = !expanded;
    toggle.setAttribute('aria-expanded', String(expanded));
    const name = updating ? '更新日志' : '启动日志';
    toggle.setAttribute('aria-label', (expanded ? '收起' : '展开') + name);
    toggle.querySelector('.log-caption').textContent = expanded ? '收起日志' : name;
    byId('launchLogToggleIcon').innerHTML = window.VStarstrapIcons.svg(expanded ? 'chevronUp' : 'chevronDown');
    if (expanded) log.scrollTop = log.scrollHeight;
  }

  // Never resize or move the HWND at the boundary between two rendered frames.
  // The same card coordinates drive the animation, the Windows hit region and
  // the reverse transition (including after a drag or a log expansion).
  function setRegion(rect = null) {
    if (!win) return;
    regionUpdate = regionUpdate.then(() => invoke('set_launch_region', { rect })).catch(report);
    return regionUpdate;
  }
  // A development reload can replace the page while the native mask is active.
  if (import.meta.env.DEV && win) void setRegion();

  function place(x, y) {
    if (!win) return;
    const roomX = surface.clientWidth - block.offsetWidth;
    const roomY = surface.clientHeight - block.offsetHeight;
    const clamp = (value, room) => Math.round(Math.max(0, Math.min(value ?? room / 2, room)));
    block.style.left = clamp(x, roomX) + 'px';
    block.style.top = clamp(y, roomY) + 'px';
  }

  function fitRegion() {
    if (!win || !compact || drag) return;
    place(block.offsetLeft, block.offsetTop);
    const { left, top, right, bottom } = block.getBoundingClientRect();
    const physical = value => Math.round(value * devicePixelRatio);
    return setRegion({
      left: physical(left), top: physical(top), right: physical(right), bottom: physical(bottom),
      radius: physical(parseFloat(getComputedStyle(block).borderTopLeftRadius))
    });
  }

  if (win) {
    const changes = new ResizeObserver(fitRegion);
    changes.observe(block);
    changes.observe(surface);
    window.addEventListener('resize', fitRegion);
    // Moving the native title bar would also move (or unmaximize) the hidden
    // dashboard. Capture the pointer on the card instead, then re-mask once.
    const chrome = block.querySelector('.launch-chrome');
    chrome.addEventListener('pointerdown', event => {
      if (!compact || drag || event.button !== 0 || event.target.closest('m3e-icon-button')) return;
      chrome.setPointerCapture(event.pointerId);
      drag = { id: event.pointerId, dx: event.clientX - block.offsetLeft, dy: event.clientY - block.offsetTop };
      void setRegion();
    });
    chrome.addEventListener('pointermove', event => {
      if (drag?.id === event.pointerId) place(event.clientX - drag.dx, event.clientY - drag.dy);
    });
    chrome.addEventListener('lostpointercapture', () => {
      drag = null;
      void fitRegion();
    });
  }

  async function morph(entering) {
    if (reduced.matches || document.hidden || !theme.animate) return;
    const { left, top, right, bottom } = block.getBoundingClientRect();
    const radius = getComputedStyle(block).borderTopLeftRadius;
    const full = 'inset(0px 0px 0px 0px round ' + getComputedStyle(theme).borderTopLeftRadius + ')';
    const cut = 'inset(' + [top, theme.clientWidth - right, theme.clientHeight - bottom, left]
      .map(v => v + 'px').join(' ') + ' round ' + radius + ')';
    const duration = theme.getAttribute('motion') === 'expressive' ? (entering ? 395 : 350) : 240;
    const options = { duration, direction: entering ? 'normal' : 'reverse', fill: 'both' };
    const effects = [];
    let timeout;
    root.classList.add('launch-morph');
    try {
      effects.push(theme.animate({ clipPath: [full, cut] }, {
        ...options, easing: 'cubic-bezier(.38, 0, .16, 1)'
      }));
      // Only the outline changes shape. Keep both typeset layers at 1:1 and
      // finish fading one out before revealing the other, in either direction.
      effects.push(shell.animate([
        { opacity: 1, easing: 'ease-out' }, { opacity: 0, offset: .38 }, { opacity: 0 }
      ], options));
      effects.push(block.animate([
        { opacity: 0 }, { opacity: 0, offset: .4, easing: 'ease-out' }, { opacity: 1, offset: .96 }, { opacity: 1 }
      ], options));
      // A minimized WebView can suspend its animation clock mid-transition.
      await Promise.race([
        Promise.allSettled(effects.map(effect => effect.finished)),
        new Promise(resolve => { timeout = setTimeout(resolve, duration + 120); })
      ]);
    } finally {
      clearTimeout(timeout);
      effects.forEach(effect => effect.cancel());
      root.classList.remove('launch-morph');
    }
  }

  async function open(history = false) {
    scrollTop = scroll.scrollTop;
    previousFocus = document.activeElement;
    background.forEach(el => { el.inert = true; });
    reopen.setAttribute('aria-expanded', 'true');
    setLogs(history);
    if (win) {
      unlisten = await win.onCloseRequested(event => {
        event.preventDefault();
        requestClose();
      }).catch(report);
    }
    surface.hidden = false;
    root.classList.add('launch-mode');
    place();
    syncLogo();
    surface.focus({ preventScroll: true });
    if (history) log.scrollTop = log.scrollHeight;
    await morph(true).catch(report);
    if (phase === 'closing') return;
    compact = true;
    await fitRegion();
  }

  async function dismiss(minimize = false) {
    if (phase === 'idle' || phase === 'closing') return;
    phase = 'closing';
    clearTimeout(timer);
    await opening;
    compact = false;
    drag = null;
    await setRegion();
    if (win && minimize) await win.minimize().catch(report);
    reopen.classList.add('visible');
    reopen.setAttribute('aria-expanded', 'false');
    scroll.scrollTop = scrollTop;
    if (!minimize) await morph(false).catch(report);
    root.classList.remove('launch-mode');
    surface.hidden = true;
    syncLogo();
    background.forEach(el => { el.inert = false; });
    previousFocus?.focus?.({ preventScroll: true });
    unlisten?.();
    unlisten = null;
    phase = 'idle';
  }

  let opening;
  let pendingPrompt = null;
  function appendLog(text) {
    const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 10;
    const line = document.createElement('div');
    line.textContent = text;
    log.append(line);
    if (log.childElementCount > 250) log.firstElementChild.remove();
    if (atEnd) log.scrollTop = log.scrollHeight;
  }

  function begin(mode, demo = false) {
    if (pendingPrompt) pendingPrompt(false);
    prompt.hidden = true;
    preview = demo;
    updating = mode === 'update';
    const task = updating ? '更新' : '启动';
    surface.setAttribute('aria-label', `${task}窗口`);
    bar.setAttribute('aria-label', `${task}进度`);
    log.setAttribute('aria-label', `${task}日志`);
    reopen.setAttribute('aria-label', `打开${task}日志`);
    document.querySelector('[for="showLaunchLogBtn"]').textContent = `打开${task}日志`;
    phase = 'running';
    clearTimeout(timer);
    byId('launchClient').textContent = mode === 'studio' ? 'Roblox Studio' : 'Roblox Player';
    block.removeAttribute('data-result');
    log.replaceChildren();
    action.disabled = false;
    action.textContent = preview ? '结束预览' : `取消${task}`;
    opening = open();
    return opening;
  }

  function progress({ pct = 0, title = '正在启动', sub = '', logLine = '', cancellable = true }) {
    // A failed process may hand control back to a cancellable repair pass.
    if (phase === 'submitted' && cancellable) {
      phase = 'running';
      action.disabled = false;
      action.textContent = '取消启动';
    }
    if (phase !== 'running') return;
    const value = Math.min(100, Math.max(0, Math.round(pct)));
    if (byId('launchStepLabel').textContent !== title) byId('launchStepLabel').textContent = title;
    byId('launchSubStatus').textContent = sub;
    byId('launchPctLabel').textContent = `${value}%`;
    bar.value = value;
    if (logLine) appendLog(logLine);
    if (!cancellable) submitted();
  }

  // A launch step that needs the user's answer stays inside the launch window
  // instead of popping a separate dialog (or blocking before the window opens).
  function ask({ title = '', sub = '', confirmLabel = '仍要启动', cancelLabel = '取消启动', logLine = '' } = {}) {
    return new Promise(resolve => {
      if (phase !== 'running') { resolve(false); return; }
      if (pendingPrompt) pendingPrompt(false);
      promptTitle.textContent = title;
      promptText.textContent = sub;
      promptContinue.textContent = confirmLabel;
      promptCancel.textContent = cancelLabel;
      prompt.hidden = false;
      action.disabled = true;
      const settle = value => {
        if (pendingPrompt !== settle) return;
        pendingPrompt = null;
        prompt.hidden = true;
        promptContinue.removeEventListener('click', onContinue);
        promptCancel.removeEventListener('click', onCancel);
        action.disabled = false;
        if (value && logLine) appendLog(logLine);
        resolve(value);
      };
      const onContinue = () => settle(true);
      const onCancel = () => settle(false);
      pendingPrompt = settle;
      promptContinue.addEventListener('click', onContinue);
      promptCancel.addEventListener('click', onCancel);
    });
  }

  function submitted() {
    if (phase !== 'running' && phase !== 'cancelling') return;
    phase = 'submitted';
    action.textContent = '最小化';
    action.disabled = false;
    if (updating) {
      byId('launchStepLabel').textContent = '正在确认客户端版本';
      return;
    }
    byId('launchStepLabel').textContent = '正在打开客户端';
    byId('launchSubStatus').textContent = '已提交启动请求，正在确认进程';
  }

  function finish({ success, cancelled, title, sub }) {
    if (phase === 'idle' || phase === 'closing') return;
    if (pendingPrompt) pendingPrompt(false);
    prompt.hidden = true;
    // Preserve the exact last frame through the return animation. Painting
    // a cancellation as an error first would remove the progress rail and
    // recenter a shorter card for a single frame.
    if (cancelled) {
      void dismiss().then(() => {
        block.dataset.result = 'cancelled';
        byId('launchStepLabel').textContent = preview ? '预览已结束' : title;
        byId('launchSubStatus').textContent = preview ? '未启动客户端' : sub;
        action.disabled = false;
        action.textContent = '返回';
      });
      return;
    }
    phase = 'running';
    progress({ title, sub, pct: success ? 100 : 0, logLine: `${title} · ${sub}` });
    phase = 'done';
    block.dataset.result = success ? 'success' : 'error';
    syncLogo();
    action.disabled = false;
    action.textContent = '返回';
    if (success) timer = setTimeout(() => void dismiss(!preview && !updating), preview || updating ? 950 : 500);
    else {
      setLogs(true);
    }
  }

  function requestClose() {
    if (phase === 'done') return void dismiss();
    if (phase === 'submitted') return void win?.minimize().catch(report);
    if (phase !== 'running') return;
    phase = 'cancelling';
    if (preview) return void onCancel(true);
    byId('launchStepLabel').textContent = updating ? '正在取消更新' : '正在取消启动';
    byId('launchSubStatus').textContent = '正在结束当前操作';
    action.disabled = true;
    action.textContent = '正在取消';
    void onCancel(preview);
  }

  function cancelFailed(error) {
    if (phase !== 'cancelling') return;
    if (String(error).includes('已提交')) return submitted();
    phase = 'running';
    action.disabled = false;
    action.textContent = updating ? '取消更新' : '取消启动';
    byId('launchStepLabel').textContent = '取消失败，请重试';
    byId('launchSubStatus').textContent = String(error);
  }

  action.addEventListener('click', requestClose);
  byId('launchMinimize').hidden = !win;
  byId('launchMinimize').addEventListener('click', () => win?.minimize().catch(report));
  toggle.addEventListener('click', () => {
    if (phase === 'closing') return;
    setLogs(log.hidden);
  });
  reopen.addEventListener('click', () => {
    if (phase !== 'idle') return;
    phase = 'done';
    opening = open(true);
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && phase !== 'idle') {
      event.preventDefault();
      if (pendingPrompt) pendingPrompt(false);
      else requestClose();
    }
  });
  return { begin, progress, ask, finish, style, cancelFailed, get active() { return phase !== 'idle'; } };
}
