(function () {
  const DEFAULT_PATH = '%LocalAppData%\\VStarstrap';

  const MODE_META = {
    install: {
      heroTitle: 'VStarstrap.',
      heroSub: 'Roblox 启动器安装程序',
      primaryBtn: '安装',
      startBtn: '开始安装',
      progressTitle: '正在安装',
      completeTitle: '安装完成',
      steps: ['检查目录', '写入程序文件', '写入快捷方式与协议']
    },
    uninstall: {
      heroTitle: '卸载 VStarstrap.',
      heroSub: '移除程序与快捷方式',
      primaryBtn: '卸载',
      startBtn: '确认卸载',
      progressTitle: '正在卸载',
      completeTitle: '已卸载',
      steps: ['检查进程', '移除协议与快捷方式', '删除程序文件']
    },
    update: {
      heroTitle: 'VStarstrap.',
      heroSub: '正在获取最新版本',
      primaryBtn: '下载最新版',
      startBtn: '下载最新版',
      progressTitle: '正在获取最新版',
      completeTitle: '正在启动新版安装程序',
      steps: ['下载最新安装包', '启动新版安装程序']
    }
  };

  const state = {
    mode: 'install', // 'install' | 'uninstall'
    step: 0,         // 0: start, 1: options, 2: progress, 3: complete
    busy: false,
    progress: 0,
    activeTaskIndex: -1,
    theme: { seed: '#C9B6F2', scheme: 'dark', variant: 'vibrant' },
    options: {
      installPath: DEFAULT_PATH,
      desktopShortcut: true,
      startMenuShortcut: true,
      registerProtocol: true
    },
    uninstallOptions: {
      keepConfig: true,
      restoreProtocol: true
    }
  };

  const listeners = {};
  let installedPath = '';
  let uninstallOnly = false;
  let cancelling = false;
  let installerVersion = '';
  let latestUpdate = null;
  let checkingUpdate = false;
  let updateWaiters = [];
  const error = document.getElementById('operationError');

  function emit(event, payload) {
    let prevented = false;
    const evt = { type: event, detail: payload, preventDefault() { prevented = true; } };
    (listeners[event] || []).forEach(fn => { try { fn(evt); } catch (e) { console.error(e); } });
    return !prevented;
  }

  function toast(msg) {
    const el = document.getElementById('snackbar');
    if (!el) return;
    el.textContent = msg;
    el.classList.add('show');
    clearTimeout(el._t);
    el._t = setTimeout(() => el.classList.remove('show'), 3600);
  }

  function applyTheme() {
    const themeEl = document.getElementById('m3eTheme');
    if (themeEl) {
      themeEl.setAttribute('color', state.theme.seed);
      themeEl.setAttribute('scheme', state.theme.scheme);
      themeEl.setAttribute('variant', state.theme.variant);
    }
    if (window.VStarstrapMonet) {
      window.VStarstrapMonet.apply(state.theme.seed, state.theme.scheme, state.theme.variant);
    }
    const btn = document.getElementById('schemeToggleBtn');
    if (btn) {
      btn.innerHTML = `<span class="ico">${window.VStarstrapIcons.svg(state.theme.scheme === 'dark' ? 'sun' : 'moon')}</span>`;
      btn.setAttribute('aria-label', state.theme.scheme === 'dark' ? '切换到浅色' : '切换到深色');
    }
  }

  function setMode(mode) {
    if (state.busy || state.step === 3 || uninstallOnly || !MODE_META[mode]) return;
    state.mode = mode;
    error.hidden = true;
    renderAll();
    document.getElementById('topbarTitle').focus();
    emit('modeChange', { mode });
  }

  function goToStep(idx) {
    if (state.busy || state.step === 3 || ![0, 1].includes(idx)) return;
    state.step = idx;
    error.hidden = true;
    closeMenus();
    renderAll();
    document.getElementById('topbarTitle').focus();
    emit('stepChange', { step: state.step, mode: state.mode });
  }

  function closeMenus() {
    document.getElementById('welcomeSplitToggle').setAttribute('aria-expanded', 'false');
    document.querySelectorAll('.split-menu.open').forEach(m => m.classList.remove('open'));
    document.querySelectorAll('.split-trailing.open').forEach(b => b.classList.remove('open'));
  }

  function syncSwitch(id, val) {
    const el = document.getElementById(id);
    if (!el) return;
    el.checked = Boolean(val);
  }

  function renderAll() {
    const meta = MODE_META[state.mode];
    const isUninstall = state.mode === 'uninstall';

    document.querySelectorAll('.step-view').forEach((v, i) => v.classList.toggle('active', i === state.step));

    // Rail
    const railLabels = ['开始', '选项', isUninstall ? '卸载' : '安装', '完成'];
    document.querySelectorAll('.step-item').forEach((btn, idx) => {
      btn.classList.toggle('active', idx === state.step);
      btn.classList.toggle('done', idx < state.step);
      btn.disabled = state.busy || state.step === 3 || idx >= 2;
      if (idx === state.step) btn.setAttribute('aria-current', 'step');
      else btn.removeAttribute('aria-current');
      btn.querySelector('.step-label').textContent = railLabels[idx];
      btn.querySelector('.step-badge').innerHTML = idx < state.step
        ? `<span class="ico sm">${window.VStarstrapIcons.svg('check')}</span>`
        : String(idx + 1);
    });

    // Topbar
    const topTitles = ['开始', isUninstall ? '卸载选项' : '安装选项', meta.progressTitle, '完成'];
    document.getElementById('topbarTitle').textContent = topTitles[state.step];

    // Welcome
    document.getElementById('welcomeHero').classList.toggle('mode-uninstall', isUninstall);
    document.getElementById('heroTitle').textContent = meta.heroTitle;
    let heroSubText = !isUninstall && installedPath ? '已安装，可重新安装或更改选项' : meta.heroSub;
    if (!isUninstall && installerVersion) {
      if (latestUpdate?.updateAvailable) {
        heroSubText = `当前安装包 v${installerVersion} · GitHub 最新版 v${latestUpdate.latestVersion}`;
      } else if (checkingUpdate) {
        heroSubText = `v${installerVersion} · 正在检查 GitHub 最新版本…`;
      } else if (latestUpdate) {
        heroSubText = `v${installerVersion} · 已是最新版本`;
      } else {
        heroSubText = `v${installerVersion} · ${heroSubText}`;
      }
    }
    document.getElementById('heroSub').textContent = heroSubText;
    const banner = document.getElementById('updateBanner');
    if (banner) {
      const showBanner = !isUninstall && !uninstallOnly && Boolean(latestUpdate?.updateAvailable && latestUpdate?.installer);
      banner.hidden = !showBanner;
      if (showBanner) {
        document.getElementById('updateBannerTitle').textContent = `发现新版本 v${latestUpdate.latestVersion}`;
        document.getElementById('updateBannerDesc').textContent =
          '自动选择 GitHub 直连或 GH Proxy 加速，校验通过后启动新版安装程序。';
      }
    }
    document.getElementById('welcomeSplitToggle').hidden = uninstallOnly;
    document.getElementById('uninstallPath').textContent = installedPath || '未找到已安装的 VStarstrap';
    document.getElementById('welcomeSplitWrap').classList.toggle('danger', isUninstall);
    document.getElementById('welcomePrimaryBtn').innerHTML =
      `<span class="ico">${window.VStarstrapIcons.svg(isUninstall ? 'trash' : 'download')}</span><span>${!isUninstall && installedPath ? '重新安装' : meta.primaryBtn}</span>`;
    document.getElementById('menuSwitchMode').innerHTML = isUninstall
      ? `<span class="ico sm">${window.VStarstrapIcons.svg('download')}</span><span>切换到安装</span>`
      : `<span class="ico sm">${window.VStarstrapIcons.svg('trash')}</span><span>卸载 VStarstrap.</span>`;

    // Options
    document.getElementById('optionsInstallGroup').style.display = isUninstall ? 'none' : 'flex';
    document.getElementById('optionsUninstallGroup').style.display = isUninstall ? 'flex' : 'none';
    const pathInput = document.getElementById('installPathInput');
    pathInput.disabled = isUninstall;
    pathInput.readOnly = Boolean(installedPath);
    document.getElementById('browsePathBtn').hidden = Boolean(installedPath);
    if (pathInput.value !== state.options.installPath) pathInput.value = state.options.installPath;
    syncSwitch('swDesktop', state.options.desktopShortcut);
    syncSwitch('swStartMenu', state.options.startMenuShortcut);
    syncSwitch('swProtocol', state.options.registerProtocol);
    syncSwitch('swUnKeepCfg', state.uninstallOptions.keepConfig);
    syncSwitch('swUnRestoreProto', state.uninstallOptions.restoreProtocol);

    // Progress
    renderProgress();

    // Complete
    document.getElementById('completeHero').classList.toggle('mode-uninstall', isUninstall);
    document.getElementById('completeTitle').textContent = meta.completeTitle;
    document.getElementById('completePath').textContent = isUninstall ? '' : state.options.installPath;
    document.getElementById('completeLaunchBtn').style.display = isUninstall ? 'none' : 'inline-flex';

    // Bottom Bar
    const bar = document.getElementById('bottomBar');
    if (state.step === 0) {
      bar.innerHTML = `
        <button type="button" class="m3-btn tonal" id="btnCustomize">
          <span class="ico sm">${window.VStarstrapIcons.svg('tune')}</span>
          <span>自定义</span>
        </button>`;
      document.getElementById('btnCustomize').addEventListener('click', () => goToStep(1));
    } else if (state.step === 1) {
      bar.innerHTML = `
        <button type="button" class="m3-btn surface" id="btnBack">
          <span class="ico sm">${window.VStarstrapIcons.svg('arrowLeft')}</span>
          <span>返回</span>
        </button>
        <button type="submit" form="stepOptions" class="m3-btn filled ${isUninstall ? 'danger' : ''}" id="btnRun">
          <span>${meta.startBtn}</span>
          <span class="ico sm">${window.VStarstrapIcons.svg('arrowRight')}</span>
        </button>`;
      document.getElementById('btnBack').addEventListener('click', () => goToStep(0));
      document.getElementById('btnRun').disabled = isUninstall && !installedPath;
    } else if (state.step === 2) {
      bar.innerHTML = `
        <button type="button" class="m3-btn surface" id="btnCancel">
          <span class="ico sm">${window.VStarstrapIcons.svg('close')}</span>
          <span>取消</span>
        </button>`;
      document.getElementById('btnCancel').addEventListener('click', () => cancelExecution());
    } else {
      bar.innerHTML = `
        <button type="button" class="m3-btn tonal" id="btnClose">关闭</button>`;
      document.getElementById('btnClose').addEventListener('click', () => {
        emit('close', { mode: state.mode });
      });
    }
  }

  function renderProgress() {
    const meta = MODE_META[state.mode];
    const isUninstall = state.mode === 'uninstall';
    const pct = Math.max(0, Math.min(100, Math.round(state.progress)));

    document.querySelector('.progress-hero').classList.toggle('danger', isUninstall);
    document.getElementById('progressPct').classList.toggle('danger', isUninstall);
    document.getElementById('progressPct').textContent = pct + '%';
    document.getElementById('installProgress').value = pct;
    document.getElementById('progressStageTitle').textContent =
      state.activeTaskIndex >= 0 ? (meta.steps[state.activeTaskIndex] || meta.progressTitle) : meta.progressTitle;

    const list = document.getElementById('taskStepsList');
    const stage = [state.mode, state.activeTaskIndex, pct === 100].join(':');
    if (list.dataset.stage === stage) return;
    list.dataset.stage = stage;
    list.innerHTML = meta.steps.map((label, idx) => {
      let cls = '', text = '等待';
      if (idx < state.activeTaskIndex || pct === 100) { cls = 'done'; text = '完成'; }
      else if (idx === state.activeTaskIndex) { cls = 'running'; text = '进行中'; }
      return `
        <div class="m3e-list-item">
          <div class="item-title">${label}</div>
          <span class="task-status-chip ${cls}">
            ${cls === 'done' ? `<span class="ico sm">${window.VStarstrapIcons.svg('check')}</span>` : ''}
            <span>${text}</span>
          </span>
        </div>`;
    }).join('');
  }

  function getPayload() {
    return {
      mode: state.mode,
      theme: { ...state.theme },
      options: { ...state.options },
      uninstallOptions: { ...state.uninstallOptions }
    };
  }

  function startLatestDownload() {
    if (state.busy || !latestUpdate?.installer) return;
    cancelling = false;
    error.hidden = true;
    state.mode = 'update';
    state.busy = true;
    state.progress = 0;
    state.activeTaskIndex = 0;
    state.step = 2;
    closeMenus();
    renderAll();
    document.getElementById('topbarTitle').focus();
    emit('downloadLatest', { latestVersion: latestUpdate.latestVersion });
  }

  function startExecution(force = false) {
    if (state.busy || state.step > 1) return;
    if (!force && state.mode === 'install' && !uninstallOnly) {
      if (checkingUpdate) {
        toast('正在检查 GitHub 最新版本…');
        let settled = false;
        const proceed = (timedOut) => {
          if (settled) return;
          settled = true;
          if (!timedOut && latestUpdate?.updateAvailable && latestUpdate?.installer) startLatestDownload();
          else startExecution(true);
        };
        updateWaiters.push(() => proceed(false));
        // 网络不通时不无限等待：4 秒后直接安装当前安装包。
        setTimeout(() => proceed(true), 4000);
        return;
      }
      if (latestUpdate?.updateAvailable && latestUpdate?.installer) {
        startLatestDownload();
        return;
      }
    }
    const input = document.getElementById('installPathInput');
    if (state.mode === 'install' && !input.value.trim()) {
      goToStep(1);
      input.focus();
      input.setCustomValidity('请选择安装位置');
      input.reportValidity();
      return;
    }
    cancelling = false;
    error.hidden = true;
    state.busy = true;
    state.progress = 0;
    state.activeTaskIndex = 0;
    state.step = 2;
    closeMenus();
    renderAll();

    document.getElementById('topbarTitle').focus();
    if (emit('start', getPayload())) {
      window.VStarstrapInstallerAPI.fail('网页仅供预览，请打开 Windows 安装包执行此操作。');
    }
  }

  function completeExecution() {
    if (!state.busy) return;
    state.busy = false;
    state.progress = 100;
    state.activeTaskIndex = MODE_META[state.mode].steps.length;
    state.step = 3;
    renderAll();
    document.getElementById('topbarTitle').focus();
    const status = document.getElementById('snackbar');
    status.classList.remove('show');
    status.textContent = MODE_META[state.mode].completeTitle;
    emit('complete', getPayload());
  }

  function cancelExecution() {
    const button = document.getElementById('btnCancel');
    if (!state.busy || cancelling || button?.disabled) return;
    cancelling = true;
    button.disabled = true;
    button.textContent = '正在取消…';
    emit('cancel', { mode: state.mode });
  }

  function bindSwitch(id, setter) {
    const el = document.getElementById(id);
    el.addEventListener('change', () => {
      setter(el.checked);
      emit('optionsChange', getPayload());
    });
  }

  function initEvents() {
    document.getElementById('stepOptions').addEventListener('submit', event => {
      event.preventDefault();
      startExecution();
    });
    document.getElementById('closeBtn').addEventListener('click', () => {
      if (state.busy) cancelExecution();
      else emit('close');
    });
    document.querySelectorAll('.step-item').forEach((btn, idx) => {
      btn.addEventListener('click', () => goToStep(idx));
    });

    document.getElementById('schemeToggleBtn').addEventListener('click', () => {
      state.theme.scheme = state.theme.scheme === 'dark' ? 'light' : 'dark';
      applyTheme();
    });

    document.getElementById('welcomePrimaryBtn').addEventListener('click', () => {
      if (state.mode === 'install') startExecution();
      else goToStep(1);
    });

    const toggle = document.getElementById('welcomeSplitToggle');
    const menu = document.getElementById('welcomeSplitMenu');
    toggle.addEventListener('click', e => {
      e.stopPropagation();
      const open = !menu.classList.contains('open');
      closeMenus();
      menu.classList.toggle('open', open);
      toggle.classList.toggle('open', open);
      toggle.setAttribute('aria-expanded', String(open));
    });
    document.getElementById('menuCustom').addEventListener('click', () => {
      closeMenus();
      goToStep(1);
    });
    document.getElementById('menuSwitchMode').addEventListener('click', () => {
      closeMenus();
      setMode(state.mode === 'install' ? 'uninstall' : 'install');
    });
    document.addEventListener('click', closeMenus);
    document.getElementById('welcomeSplitWrap').addEventListener('focusout', event => {
      if (!event.currentTarget.contains(event.relatedTarget)) closeMenus();
    });
    document.addEventListener('keydown', event => {
      if (event.key !== 'Escape' || event.isComposing) return;
      if (menu.classList.contains('open')) { closeMenus(); toggle.focus(); }
      else if (state.busy) cancelExecution();
      else if (state.step === 1) goToStep(0);
    });

    const pathInput = document.getElementById('installPathInput');
    pathInput.addEventListener('input', () => {
      error.hidden = true;
      pathInput.setCustomValidity('');
      state.options.installPath = pathInput.value;
      emit('optionsChange', getPayload());
    });
    document.getElementById('browsePathBtn').addEventListener('click', () => {
      if (emit('browseDirectory', { currentPath: state.options.installPath })) {
        toast('请在 Windows 安装包中选择目录');
      }
    });

    document.getElementById('updateDownloadBtn')?.addEventListener('click', () => {
      startLatestDownload();
    });

    document.getElementById('completeLaunchBtn').addEventListener('click', () => {
      emit('launch', getPayload());
    });

    bindSwitch('swDesktop', v => state.options.desktopShortcut = v);
    bindSwitch('swStartMenu', v => state.options.startMenuShortcut = v);
    bindSwitch('swProtocol', v => state.options.registerProtocol = v);
    bindSwitch('swUnKeepCfg', v => state.uninstallOptions.keepConfig = v);
    bindSwitch('swUnRestoreProto', v => state.uninstallOptions.restoreProtocol = v);
  }

  window.VStarstrapInstallerAPI = {
    init({ options, installed, uninstallOnly: removal = false, version = '' } = {}) {
      if (options) Object.assign(state.options, options);
      installedPath = installed ? state.options.installPath : '';
      uninstallOnly = removal;
      installerVersion = version || '';
      // Keep both modes available in browser previews, not on a fresh Windows install.
      document.getElementById('menuSwitchMode').hidden = installed === false;
      if (removal) { state.mode = 'uninstall'; state.step = 1; }
      initEvents();
      renderAll();
      document.querySelectorAll('[inert]').forEach(el => { el.inert = false; });
    },
    getState: () => getPayload(),
    setMode,
    goToStep,
    setInstallPath(path) {
      if (!path || state.busy || installedPath) return;
      error.hidden = true;
      document.getElementById('installPathInput').setCustomValidity('');
      state.options.installPath = String(path);
      renderAll();
    },
    setTheme({ seed, scheme, variant } = {}) {
      if (seed) state.theme.seed = seed;
      if (scheme) state.theme.scheme = scheme;
      if (variant) state.theme.variant = variant;
      applyTheme();
    },
    setProgress({ percent, stepIndex, cancellable = true } = {}) {
      if (!state.busy) return;
      if (!cancellable) {
        const button = document.getElementById('btnCancel');
        button.disabled = true;
        button.textContent = '正在完成…';
      }
      if (typeof percent === 'number') state.progress = percent;
      if (typeof stepIndex === 'number') state.activeTaskIndex = stepIndex;
      renderProgress();
    },
    complete(path) {
      if (path) state.options.installPath = path;
      completeExecution();
    },
    setUpdateChecking(flag) {
      checkingUpdate = Boolean(flag);
      renderAll();
    },
    setUpdateInfo(info) {
      checkingUpdate = false;
      latestUpdate = info || null;
      renderAll();
      const waiters = updateWaiters.splice(0);
      waiters.forEach(fn => { try { fn(); } catch (e) { console.error(e); } });
    },
    fail(msg) {
      const wasUpdate = state.mode === 'update';
      state.busy = false;
      if (wasUpdate) {
        state.mode = 'install';
        goToStep(0);
        if (msg === '操作已取消') return toast(msg);
        toast(`获取最新版失败：${msg || '请重试'}`);
        return;
      }
      goToStep(1);
      if (msg === '操作已取消') return toast(msg);
      error.textContent = msg || '操作失败，请重试。';
      error.hidden = false;
      error.scrollIntoView({ block: 'nearest' });
    },
    cancelFailed(message) {
      if (!state.busy) return;
      cancelling = false;
      const button = document.getElementById('btnCancel');
      button.disabled = false;
      button.textContent = '取消';
      toast(message);
    },
    on(event, fn) {
      if (!listeners[event]) listeners[event] = [];
      listeners[event].push(fn);
      return () => { listeners[event] = listeners[event].filter(h => h !== fn); };
    },
    toast
  };

  window.VStarstrapIcons.hydrate();
  applyTheme();
})();
