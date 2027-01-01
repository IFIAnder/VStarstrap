import "./release-guard.js";
import { setLanguage, translateText } from './i18n.js';
import { version as appVersion } from '../package.json';
import './components.js';
import { bindLinker } from './linker.js';
import { createOverlaySettings, overlayDefaults } from './overlay-settings.js';
import './icons.js';
import './monet.js';
import { createGameFonts, fontLabel, fontMetadata } from './game-fonts.js';
import { createLaunchWindow } from './launch-window.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open, confirm } from '@tauri-apps/plugin-dialog';
import { getCurrentWindow } from '@tauri-apps/api/window';

(function () {
  const { svg: svgIcon, hydrate: hydrateIcons } = window.VStarstrapIcons;

  const PAGE_TITLES = {
    home: '概览',
    history: '游戏历史',
    integrations: '集成',
    engine: '引擎',
    fastflags: 'FastFlags',
    mods: 'Mods',
    appearance: '外观',
    profiles: '场景档案',
    deployment: '更新与缓存',
    tools: '工具',
    about: '关于'
  };

  const PAGE_ICONS = {
    home: 'dashboard',
    history: 'clock',
    integrations: 'hub',
    engine: 'tune',
    fastflags: 'flag',
    mods: 'puzzle',
    appearance: 'palette',
    profiles: 'layers',
    deployment: 'cloud',
    tools: 'wrench',
    about: 'info'
  };

  const CHANNEL_DESCRIPTIONS = {
    LIVE: 'LIVE 为官方正式分支，日常游玩最稳定',
    zlive: 'zlive 为预发布测试分支，略早于正式版推送更新',
    zcanary: 'zcanary 为金丝雀实验分支，可能存在不稳定变更',
    zintegration: 'zintegration 为内部集成分支，仅建议排查兼容性时使用'
  };

  const FALLBACK_ALLOWED_FLAGS = [
    'DFIntCSGLevelOfDetailSwitchingDistance',
    'DFIntCSGLevelOfDetailSwitchingDistanceL12',
    'DFIntCSGLevelOfDetailSwitchingDistanceL23',
    'DFIntCSGLevelOfDetailSwitchingDistanceL34',
    'FFlagHandleAltEnterFullscreenManually',
    'DFFlagTextureQualityOverrideEnabled',
    'DFIntTextureQualityOverride',
    'FIntDebugForceMSAASamples',
    'DFFlagDisableDPIScale',
    'FFlagDebugGraphicsPreferD3D11',
    'FFlagDebugSkyGray',
    'DFFlagDebugPauseVoxelizer',
    'DFIntDebugFRMQualityLevelOverride',
    'FIntFRMMaxGrassDistance',
    'FIntFRMMinGrassDistance',
    'FFlagDebugGraphicsPreferVulkan',
    'FFlagDebugGraphicsPreferOpenGL',
    'FIntGrassMovementReducedMotionFactor'
  ];

  const DEFAULT_STATE = {
    activePage: 'home',
    sidebarCollapsed: false,
    dirty: false,
    theme: {
      color: '#C9B6F2',
      scheme: 'dark',
      variant: 'vibrant',
      expressiveMotion: true,
      splashStyle: 'm3e',
      followSystem: false
    },
    contrast: 'standard',
    language: 'zh-CN',
    overlay: overlayDefaults,
    integrations: {
      activityTracking: true,
      serverLocation: true,
      discordRpc: false,
      discordAppId: '',
      discordJoin: false,
      multiInstance: false,
      boosterCheck: false
    },
    customApps: [],
    engine: {
      fps: 0,
      renderer: 'Automatic',
      lighting: 'Game',
      texture: 'Auto',
      msaa: 'Auto',
      disableShadows: false,
      disableAltEnter: false
    },
    fastFlags: [],
    ffSearch: '',
    ffCategory: 'all',
    modsSearch: '',
    font: 'Builder Sans',
    customFont: null,
    fontScope: 'all',
    mods: [],
    deployment: {
      channel: 'LIVE',
      autoUpdate: true,
      pinnedPlayerVersion: '',
      pinnedStudioVersion: ''
    },
    cacheItems: [],
    recentGames: [],
    lastServer: null,
    gameHistory: [],
    gameStats: [],
    playDaily: [],
    pinnedPlaces: [],
    profiles: [],
    activeProfile: '',
    toolsView: 'home',
    launcherAutoUpdate: true,
    trayIcon: true,
    friendsNotify: true,
    friendsNotifyGameOnly: false,
    friendsNotifyInGameOnly: false,
    friendsNotifyPinnedOnly: false,
    backgrounds: {
      ui: { image: '', fill: 'auto', blur: 0, opacity: 100 },
      launch: { image: '', fill: 'auto', blur: 0, opacity: 100 }
    },
    audioTools: { format: 'ogg', outputDir: '', customDir: '', grouping: 'time' },
    audio: {
      items: [],
      sources: [],
      scanned: false,
      scanning: false,
      exporting: false,
      search: '',
      limit: 100,
      listExpanded: false,
      playingId: '',
      selected: {},
      results: {},
      progress: { done: 0, total: 0 },
      lastExport: '',
      scannedFiles: 0,
      elapsedMs: 0,
      defaultOutputDir: ''
    },
    imageTools: { format: 'original', outputDir: '', customDir: '', grouping: 'time' },
    images: {
      items: [],
      sources: [],
      scanned: false,
      scanning: false,
      exporting: false,
      search: '',
      limit: 100,
      listExpanded: false,
      selected: {},
      results: {},
      progress: { done: 0, total: 0 },
      lastExport: '',
      scannedFiles: 0,
      elapsedMs: 0,
      defaultOutputDir: ''
    },
    capabilities: null,
    playerAllowedFlags: [...FALLBACK_ALLOWED_FLAGS],
    playerAllowlistUpdatedAt: null,
    lastUpdateInfo: null
  };

  const SYSTEM_LIGHT_QUERY = '(prefers-color-scheme: light)';

  function systemScheme() {
    try {
      return window.matchMedia(SYSTEM_LIGHT_QUERY).matches ? 'light' : 'dark';
    } catch (_) {
      return 'dark';
    }
  }

  function effectiveScheme() {
    if (state.theme?.followSystem) return systemScheme();
    return state.theme?.scheme === 'light' ? 'light' : 'dark';
  }

  function normalizeLastServer(value) {
    if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
    const placeId = String(value.placeId ?? '').trim();
    const jobId = String(value.jobId ?? '').trim();
    if (!/^\d{1,20}$/.test(placeId)) return null;
    return {
      placeId,
      jobId: /^[A-Za-z0-9-]{8,64}$/.test(jobId) ? jobId : '',
      title: String(value.title ?? '').trim().slice(0, 120),
      updatedAt: typeof value.updatedAt === 'string' ? value.updatedAt : ''
    };
  }

  const clone = obj => JSON.parse(JSON.stringify(obj));
  const isTauri = Boolean(window.__TAURI_INTERNALS__);
  let state = clone(DEFAULT_STATE);
  let activityLabel = '';
  let clientStatus = { playerRunning: false, studioRunning: false };
  let launching = false;
  let updatingPlayer = false;
  let updateTarget = 'player';
  let updateLabel = '正在更新 Player';
  let demoTimer = null;
  let launchReady = false;
  let cancelRequested = false;
  let joinStatus = null;
  const splash = createLaunchWindow({
    desktop: isTauri,
    report: error => showSnackbar(`窗口操作失败：${error?.message || error}`, 'alert'),
    onCancel(demo) {
      if (demo) return finishLaunch({ error: '启动流程已取消' });
      cancelRequested = true;
      if (launchReady) void runOperation('stopLaunch');
    }
  });
  const gameFonts = createGameFonts({
    desktop: isTauri,
    getState: () => state,
    changed() { updateKPIs(); markDirty(true); }
  });
  let revision = 0;
  let snackTimer = null;
  let activitySync = Promise.resolve();
  let activitySyncRevision = 0;
  const overlay = createOverlaySettings({
    desktop: isTauri, state: () => state, dirty: markDirty,
    error: text => showSnackbar(text, 'alert'),
    rpc(active) {
      state.integrations.discordRpc = active;
      if (!active) state.integrations.discordJoin = false;
      syncControls();
      updateKPIs();
      markDirty();
      void configureActivityRuntime();
    },
    async rejoin(rejoinJob, rematch = false) {
      if (!rejoinJob || launching || splash.active) return;
      try {
        const main = getCurrentWindow();
        if (await main.isMinimized()) await main.unminimize();
      } catch (error) { showSnackbar(String(error), 'alert'); }
      await triggerLaunch('player', { rejoinJob, rematch });
    }
  });

  // Load local-only UI preferences (contrast & pinned places) safely
  try {
    const savedContrast = localStorage.getItem('vstarstrap_contrast_v1');
    if (['standard', 'medium', 'high'].includes(savedContrast)) state.contrast = savedContrast;
    const savedPins = JSON.parse(localStorage.getItem('vstarstrap_pinned_places_v1') || '[]');
    if (Array.isArray(savedPins)) state.pinnedPlaces = savedPins.filter(p => p && /^\d+$/.test(String(p.id))).slice(0, 12);
  } catch (_) {}

  /* Public bridge hooks for desktop backend integration (Tauri / Electron / WebView) */
  const handlers = {
    onLaunch: null,
    onStopLaunch: null,
    onCheckUpdate: null,
    onSaveConfig: null,
    onScanCache: null,
    onCleanCache: null,
    onImportMod: null
  };

  // Keep the title bar usable even while the backend is loading.
  function setAppLoading(loading) {
    document.querySelectorAll('.nav-rail, .top-bar-right, .scroll-area, .floating-toolbar-dock, .mobile-bar')
      .forEach(element => { element.inert = loading; });
  }

  const tauri = {
    async call(command, args) {
      if (!isTauri) return null;
      return invoke(command, args);
    },
    async hydrate() {
      if (!isTauri) return;
      try {
        let legacyConfig = null;
        try { legacyConfig = JSON.parse(localStorage.getItem('vstarstrap_config_v1')); } catch (_) {}
        const backend = await this.call('load_backend_state', { legacyConfig });
        if (!backend) return;
        applyBackendSnapshot(backend);
        try { localStorage.removeItem('vstarstrap_config_v1'); } catch (_) {}
        markDirty(false);
        const link = backend.capabilities?.protocolLaunch;
        if (link?.Err) showSnackbar(link.Err, 'alert');
        else if (link?.Ok) void triggerLaunch('player', { fromProtocol: true });
      } catch (error) {
        showStartupError(error);
      } finally {
        setAppLoading(false);
      }
    },
    async bindEvents() {
      if (!isTauri) return;
      await overlay.events();
      await listen('vstarstrap:launch-progress', event => setLaunchProgress(event.payload || {}));
      await listen('vstarstrap:client-state', event => {
        const before = selectedInstallation();
        const previous = clientStatus;
        clientStatus = { ...clientStatus, ...event.payload };
        const current = selectedInstallation();
        if (current?.player !== before?.player) clearUpdateInfo();
        if (previous.playerRunning !== clientStatus.playerRunning || previous.studioRunning !== clientStatus.studioRunning ||
            current?.player !== before?.player || current?.studio !== before?.studio) updateKPIs();
      });
      await listen('vstarstrap:toast', event => {
        const payload = event.payload || {};
        showSnackbar(payload.text || '已完成', payload.icon || 'checkCircle');
      });
      await listen('vstarstrap:launch-result', event => finishLaunch(event.payload || {}));
      await listen('vstarstrap:launch-requested', event => handleExternalLaunch(event.payload || {}));
      await listen('vstarstrap:update-result', event => finishPlayerUpdate(event.payload, true));
      await listen('vstarstrap:update-error', event => finishPlayerUpdate(event.payload, false));
      await listen('vstarstrap:allowlist-updated', event => {
        const payload = event.payload || {};
        state.playerAllowedFlags = Array.isArray(payload.flags) && payload.flags.length ? payload.flags : [...FALLBACK_ALLOWED_FLAGS];
        state.playerAllowlistUpdatedAt = payload.updatedAt || null;
        populateAllowlistDatalist();
        applyEngineCapabilities();
        renderFastFlags();
        updateKPIs();
      });
      await listen('vstarstrap:app-update-progress', event => {
        const { percent, version } = event.payload;
        if (!appUpdateBusy || !Number.isFinite(percent)) return;
        const bar = document.getElementById('appUpdateProgress');
        bar.hidden = false;
        bar.value = percent;
        document.getElementById('appUpdateStatusLine').textContent = percent >= 100
          ? `正在校验 v${version} 安装包` : `正在下载 v${version} · ${percent}%`;
        if (appVersionsDialog.open && appUpdateBusy) appVersionsStatus.textContent = percent >= 100
          ? `正在校验 v${version} 安装包…` : `正在下载 v${version} · ${percent}%`;
      });
      await listen('vstarstrap:audio-progress', event => onAudioProgress(event.payload || {}));
      await listen('vstarstrap:image-progress', event => onImageProgress(event.payload || {}));
      await listen('vstarstrap:recent-games-updated', event => {
        const payload = event.payload || {};
        state.recentGames = Array.isArray(payload.games) ? payload.games : state.recentGames;
        renderRecentGames();
      });
      await listen('vstarstrap:game-history-updated', event => {
        const payload = event.payload || {};
        state.gameHistory = Array.isArray(payload.history) ? payload.history : [];
        state.gameStats = Array.isArray(payload.stats) ? payload.stats : [];
        state.playDaily = Array.isArray(payload.daily) ? payload.daily : state.playDaily;
        renderGameHistory();
      });
      await listen('vstarstrap:play-daily-updated', event => {
        const payload = event.payload || {};
        state.playDaily = Array.isArray(payload.daily) ? payload.daily : state.playDaily;
        renderGameHistory();
      });
      await listen('vstarstrap:last-server-updated', event => {
        state.lastServer = normalizeLastServer(event.payload);
        updateLastServerMenu();
      });
      await listen('vstarstrap:discord-join', event => {
        joinStatus = state.integrations.discordJoin ? event.payload : null;
        renderJoinStatus();
      });
      await listen('vstarstrap:activity', event => {
        const activity = event.payload || {};
        const title = activity.title || 'Roblox';
        const region = activity.region ? ` · ${activity.region}` : '';
        activityLabel = activity.active ? `${title}${region}` : '';
        updateKPIs();
        if (activity.active && activity.changed) showSnackbar(`正在游玩：${title}${region}`);
      });
    }
  };

  function setUpdateButtonsDisabled(disabled) {
    for (const id of ['menuCheckUpdate', 'menuReinstallPlayer', 'menuReinstallStudio', 'checkUpdatePageBtn']) {
      const el = document.getElementById(id);
      if (el) el.disabled = disabled;
    }
  }

  function showStartupError(error) {
    state.desktopReady = false;
    setAppLoading(false);
    document.getElementById('heroTitle').textContent = '无法读取本地配置';
    document.getElementById('heroSubLine').textContent = String(error?.message || error);
    document.getElementById('topChannelText').textContent = '后端未就绪';
    for (const id of ['heroLaunchBtn', 'heroSplitToggle', 'saveConfigBtn', 'saveAndLaunchBtn', 'resetConfigBtn']) {
      const el = document.getElementById(id);
      if (el) el.disabled = true;
    }
  }

  function mergeMods(scanned) {
    const edits = new Map(state.mods.map(m => [m.id, m.enabled]));
    state.mods = scanned.map(m => ({ ...m, enabled: edits.get(m.id) ?? m.enabled }));
    renderMods();
    updateKPIs();
  }

  async function confirmAction(text) {
    return isTauri ? confirm(translateText(text), { title: 'VStarstrap.', kind: 'warning' }) : window.confirm(translateText(text));
  }

  async function runOperation(event, payload) {
    let launchReserved = false;
    const handlerKey = {
      launch: 'onLaunch',
      stopLaunch: 'onStopLaunch',
      checkUpdate: 'onCheckUpdate',
      saveConfig: 'onSaveConfig',
      scanCache: 'onScanCache',
      cleanCache: 'onCleanCache',
      importMod: 'onImportMod'
    }[event];
    const handler = handlerKey ? handlers[handlerKey] : null;
    try {
      if (typeof handler === 'function') return await handler(payload);
      if (!isTauri) throw new Error('请在 VStarstrap 桌面版中使用此功能');
      if (!state.desktopReady) throw new Error('桌面后端未就绪，请检查配置后重新打开');

      if (event === 'saveConfig' || event === 'launch') {
        const snapshot = revision;
        const config = event === 'launch' ? payload.config : payload;
        if (event === 'launch') {
          await tauri.call('begin_launch');
          launchReserved = true;
          launchReady = true;
          if (cancelRequested) throw new Error('启动流程已取消');
        }
        await tauri.call('save_config', { config });
        if (snapshot === revision) markDirty(false);
        if (event === 'saveConfig') {
          showSnackbar('配置已保存');
        } else {
          await tauri.call('launch', { request: payload });
          launchReserved = false;
        }
        return true;
      }
      if (event === 'stopLaunch') {
        await tauri.call('stop_launch');
        return true;
      }
      if (event === 'checkUpdate') return await updatePlayer(payload);
      if (event === 'clearHistory') {
        await tauri.call('clear_history');
        state.recentGames = [];
        renderRecentGames();
        showSnackbar('已清空本地游玩记录');
        return true;
      }
      if (event === 'scanCache') {
        state.cacheItems = await tauri.call('scan_cache') || [];
        renderCacheItems();
        updateKPIs();
        showSnackbar('缓存目录扫描完成');
        return state.cacheItems;
      }
      if (event === 'cleanCache') {
        if (!payload.length) { showSnackbar('请先选择要清理的缓存', 'alert'); return []; }
        if (!await confirmAction(`将删除以下目录中的文件，无法撤销：\n${payload.map(c => c.path).join('\n')}`)) return;
        state.cacheItems = await tauri.call('clean_cache', { ids: payload.map(c => c.id) }) || [];
        renderCacheItems();
        updateKPIs();
        showSnackbar('已清理选中的缓存');
        return state.cacheItems;
      }
      if (event === 'scanMods') {
        mergeMods(await tauri.call('scan_mods') || []);
        showSnackbar('Mods 扫描完成');
        return state.mods;
      }
      if (event === 'openModsFolder') return await tauri.call('open_mods_folder');
      if (event === 'importMod') {
        const sourcePath = await open({ directory: true, multiple: false, title: translateText('选择包含 content 或 shaders 的 Mod 文件夹') });
        if (!sourcePath) return null;
        mergeMods(await tauri.call('import_mod', { sourcePath }) || []);
        showSnackbar('已导入资源包，开启后于下次启动应用');
        return state.mods;
      }
      throw new Error(`未知操作：${event}`);
    } catch (error) {
      if (event === 'checkUpdate' && updatingPlayer) {
        return finishPlayerUpdate({ channel: payload, message: error?.message || String(error) }, false);
      }
      if (event === 'stopLaunch') {
        splash.cancelFailed(error?.message || error);
        return null;
      }
      if (event === 'launch') {
        if (launchReserved) await tauri.call('abort_launch').catch(() => {});
        finishLaunch({ mode: payload?.mode, error: error?.message || String(error) });
      } else {
        showSnackbar(error?.message || String(error), 'alert');
      }
      return null;
    }
  }

  function applyBackendSnapshot(backend) {
    if (!backend) return;
    const savedContrast = state.contrast;
    const savedPins = state.pinnedPlaces;
    if (backend.config) state = hydrateState(backend.config);
    state.contrast = savedContrast;
    state.pinnedPlaces = savedPins;
    state.recentGames = Array.isArray(backend.recentGames) ? backend.recentGames : state.recentGames;
    state.gameHistory = Array.isArray(backend.gameHistory) ? backend.gameHistory : state.gameHistory;
    state.gameStats = Array.isArray(backend.gameStats) ? backend.gameStats : state.gameStats;
    state.playDaily = Array.isArray(backend.playDaily) ? backend.playDaily : state.playDaily;
    state.mods = Array.isArray(backend.mods) ? backend.mods : state.mods;
    state.cacheItems = Array.isArray(backend.cacheItems) ? backend.cacheItems : state.cacheItems;
    state.desktopReady = true;
    state.capabilities = backend.capabilities || null;
    state.playerAllowedFlags = Array.isArray(backend.playerAllowedFlags) && backend.playerAllowedFlags.length
      ? backend.playerAllowedFlags
      : [...FALLBACK_ALLOWED_FLAGS];
    state.playerAllowlistUpdatedAt = backend.playerAllowlistUpdatedAt || null;
    setLanguage(state.language || 'zh-CN');
    initRender();
  }

  function applyIntegrationCapabilities() {
    for (const id of ['swActivityTracking', 'swServerLocation', 'swDiscordRpc', 'swDiscordJoin', 'swMultiInstance', 'swBoosterCheck']) {
      const control = document.getElementById(id);
      if (control) {
        control.disabled = false;
        control.removeAttribute('title');
      }
    }
  }

  function applyEngineCapabilities() {
    const allowed = new Set(state.playerAllowedFlags || []);
    const allowlistDate = state.playerAllowlistUpdatedAt
      ? new Date(state.playerAllowlistUpdatedAt).toLocaleDateString()
      : '本机允许列表';
    document.getElementById('engineAllowlistStatus').textContent =
      `Player FastFlags 允许列表：${allowed.size} 项（${allowlistDate}）。VStarstrap 会尝试写入所有格式有效的设置，客户端可能忽略列表外的项。`;
  }

  function configureActivityRuntime() {
    if (!isTauri || !state.desktopReady) return Promise.resolve();
    const ticket = ++activitySyncRevision;
    const integrations = clone(state.integrations);
    activitySync = activitySync.catch(() => {}).then(() =>
      tauri.call('configure_activity', { integrations })
    ).catch(error => {
      if (ticket === activitySyncRevision) showSnackbar(`无法更新活动追踪：${error?.message || error}`, 'alert');
    });
    return activitySync;
  }

  function selectSegment(containerId, matches) {
    document.querySelectorAll(`#${containerId} m3e-button-segment`).forEach(segment => {
      segment.checked = matches(segment);
    });
  }

  function hydrateState(config) {
    const next = clone(DEFAULT_STATE);
    for (const [key, value] of Object.entries(config || {})) {
      if (!Object.hasOwn(next, key) || value === undefined) continue;
      if (key === 'customFont') next.customFont = fontMetadata(value);
      else if (next[key] && typeof next[key] === 'object' && value && typeof value === 'object' && !Array.isArray(value)) {
        next[key] = { ...next[key], ...value };
      } else next[key] = value;
    }
    if (!config?.fontScope && ['Inter', 'Noto Sans SC', 'JetBrains Mono'].includes(next.font)) next.fontScope = 'builder';
    if (!['all', 'builder'].includes(next.fontScope) || (next.font === 'Custom' && !next.customFont)) throw new Error('游戏字体设置不完整');
    next.fastFlags = flagsToRows(config?.fastFlags || {});
    next.profiles = (Array.isArray(next.profiles) ? next.profiles : [])
      .filter(profile => profile && typeof profile === 'object' && typeof profile.name === 'string' && profile.name.trim())
      .map(profile => ({
        id: typeof profile.id === 'string' && profile.id ? profile.id : `profile-${Math.random().toString(36).slice(2, 10)}`,
        name: profile.name.trim().slice(0, 40),
        createdAt: typeof profile.createdAt === 'string' ? profile.createdAt : null,
        updatedAt: typeof profile.updatedAt === 'string' ? profile.updatedAt : null,
        snapshot: profile.snapshot && typeof profile.snapshot === 'object' && !Array.isArray(profile.snapshot) ? profile.snapshot : {}
      }));
    const audioTools = next.audioTools && typeof next.audioTools === 'object' ? next.audioTools : {};
    next.audioTools = {
      format: audioTools.format === 'mp3' ? 'mp3' : 'ogg',
      outputDir: typeof audioTools.outputDir === 'string' ? audioTools.outputDir : '',
      customDir: typeof audioTools.customDir === 'string' ? audioTools.customDir : '',
      grouping: ['time', 'duration', 'none'].includes(audioTools.grouping) ? audioTools.grouping : 'time'
    };
    next.audio = clone(DEFAULT_STATE.audio);
    const imageTools = next.imageTools && typeof next.imageTools === 'object' ? next.imageTools : {};
    next.imageTools = {
      format: ['original', 'png', 'jpg'].includes(imageTools.format) ? imageTools.format : 'original',
      outputDir: typeof imageTools.outputDir === 'string' ? imageTools.outputDir : '',
      customDir: typeof imageTools.customDir === 'string' ? imageTools.customDir : '',
      grouping: ['time', 'size', 'none'].includes(imageTools.grouping) ? imageTools.grouping : 'time'
    };
    next.images = clone(DEFAULT_STATE.images);
    next.toolsView = 'home';
    next.language = ['zh-CN', 'zh-TW', 'en'].includes(config?.language) ? config.language : 'zh-CN';
    next.launcherAutoUpdate = config?.launcherAutoUpdate !== false;
    next.theme = { ...next.theme, followSystem: config?.theme?.followSystem === true };
    next.lastServer = normalizeLastServer(config?.lastServer);
    next.trayIcon = config?.trayIcon !== false;
    next.friendsNotify = config?.friendsNotify !== false;
    next.friendsNotifyGameOnly = config?.friendsNotifyGameOnly === true;
    next.friendsNotifyInGameOnly = config?.friendsNotifyInGameOnly === true;
    next.friendsNotifyPinnedOnly = config?.friendsNotifyPinnedOnly === true;
    next.playDaily = Array.isArray(config?.playDaily) ? config.playDaily : [];
    next.backgrounds = {
      ui: normalizeBackground(next.backgrounds?.ui),
      launch: normalizeBackground(next.backgrounds?.launch)
    };
    return next;
  }

  function flagsToRows(obj) {
    return Object.entries(obj || {}).map(([name, value], i) => ({
      id: `ff-backend-${i}-${name}`,
      name,
      value: value === true ? 'True' : value === false ? 'False' : String(value),
      original: value,
      category: inferFlagCategory(name)
    }));
  }

  function inferFlagCategory(name) {
    if (/Render|Graphics|MSAA|Texture|FRM|Shadow|Grass|Voxel|CSG|Sky/i.test(name)) return 'render';
    if (/UI|Fullscreen|Motion|DPI/i.test(name)) return 'ui';
    if (/Http|Network|Replication/i.test(name)) return 'network';
    return 'custom';
  }

  function escapeHTML(value) {
    return String(value ?? '').replace(/[&<>"']/g, character => ({
      '&': '&amp;',
      '<': '&lt;',
      '>': '&gt;',
      '"': '&quot;',
      "'": '&#39;'
    })[character]);
  }

  function getSwitchState(el) {
    return Boolean(el?.checked);
  }

  function setSwitchState(el, value) {
    if (!el) return;
    el.checked = Boolean(value);
    if (!customElements.get('m3e-switch')) el.toggleAttribute('checked', el.checked);
  }

  function showSnackbar(text, iconName = 'checkCircle') {
    const bar = document.getElementById('snackbar');
    document.getElementById('snackbarText').textContent = text;
    document.getElementById('snackbarIcon').innerHTML = svgIcon(iconName);
    bar.classList.add('show');
    clearTimeout(snackTimer);
    snackTimer = setTimeout(() => bar.classList.remove('show'), iconName === 'alert' ? 6000 : 3000);
  }

  function markDirty(dirty = true) {
    if (dirty) revision++;
    state.dirty = dirty;
    document.getElementById('dirtyPill').classList.toggle('show', dirty);
  }

  function updateMonetHexes() {
    requestAnimationFrame(() => {
      document.querySelectorAll('#monetStrip .monet-cell').forEach(cell => {
        const hex = window.VStarstrapMonet.readComputedHex(cell);
        const out = cell.querySelector('.monet-hex');
        if (out && hex) out.textContent = hex;
      });
    });
  }

  function applyTheme() {
    const themeEl = document.getElementById('appTheme');
    const scheme = effectiveScheme();
    themeEl.setAttribute('color', state.theme.color);
    themeEl.setAttribute('scheme', scheme);
    themeEl.setAttribute('variant', state.theme.variant);
    themeEl.setAttribute('contrast', state.contrast || 'standard');
    themeEl.setAttribute('motion', state.theme.expressiveMotion ? 'expressive' : 'standard');

    window.VStarstrapMonet.apply(state.theme.color, scheme, state.theme.variant);
    overlay.sync();

    const isLight = scheme === 'light';
    const quickIcon = document.getElementById('quickThemeIcon');
    quickIcon.dataset.ico = isLight ? 'moon' : 'sun';
    quickIcon.innerHTML = svgIcon(quickIcon.dataset.ico);
    document.getElementById('quickThemeBtn').setAttribute('aria-label', isLight ? '切换到深色' : '切换到浅色');
    document.getElementById('customSeedPicker').value = state.theme.color;
    document.getElementById('selThemeVariant').value = state.theme.variant;
    const languageSelect = document.getElementById('selLanguage');
    if (languageSelect) languageSelect.value = state.language || 'zh-CN';
    setSwitchState(document.getElementById('swExpressiveMotion'), state.theme.expressiveMotion);
    setSwitchState(document.getElementById('swFollowSystem'), state.theme.followSystem === true);

    selectSegment('schemeChips', segment => segment.dataset.scheme === scheme);
    selectSegment('contrastChips', segment => segment.dataset.contrast === state.contrast);
    document.querySelectorAll('#seedSwatches .swatch-tile').forEach(btn => {
      const match = btn.dataset.color.toLowerCase() === state.theme.color.toLowerCase();
      btn.classList.toggle('active', match);
      btn.innerHTML = match ? `<span class="ico sm">${svgIcon('check')}</span>` : '';
    });

    splash.style(state.theme.splashStyle);
    selectSegment('splashStyleChips', segment => segment.dataset.style === state.theme.splashStyle);
    updateMonetHexes();
    applyBackgrounds();
  }

  const BACKGROUND_FILL_OPTIONS = ['auto', 'tile', 'center', 'stretch'];

  function defaultBackground() {
    return { image: '', fill: 'auto', blur: 0, opacity: 100 };
  }

  function normalizeBackground(raw) {
    const source = raw && typeof raw === 'object' ? raw : {};
    const next = defaultBackground();
    if (typeof source.image === 'string') next.image = source.image;
    if (BACKGROUND_FILL_OPTIONS.includes(source.fill)) next.fill = source.fill;
    const blur = Number(source.blur);
    if (Number.isFinite(blur)) next.blur = Math.min(30, Math.max(0, Math.round(blur)));
    const opacity = Number(source.opacity);
    if (Number.isFinite(opacity)) next.opacity = Math.min(100, Math.max(0, Math.round(opacity)));
    return next;
  }

  function backgroundURL(name) {
    if (!name || !isTauri) return '';
    try {
      return window.__TAURI_INTERNALS__.convertFileSrc(name, 'vstarbg');
    } catch (_) {
      return `http://vstarbg.localhost/${encodeURIComponent(name)}`;
    }
  }

  function paintBackdrop(imageEl, layerEl, config) {
    const url = backgroundURL(config.image);
    const active = Boolean(url);
    if (layerEl) layerEl.hidden = !active;
    if (!imageEl) return active;
    const fill = BACKGROUND_FILL_OPTIONS.includes(config.fill) ? config.fill : 'auto';
    imageEl.dataset.fill = fill;
    imageEl.style.backgroundImage = active ? `url("${url}")` : '';
    imageEl.style.filter = active && config.blur > 0 ? `blur(${config.blur}px)` : '';
    imageEl.style.opacity = active ? String(config.opacity / 100) : '';
    return active;
  }

  function applyBackgrounds() {
    const ui = normalizeBackground(state.backgrounds?.ui);
    const hasUi = paintBackdrop(document.getElementById('uiBackdropImage'), document.getElementById('uiBackdrop'), ui);
    document.body.classList.toggle('has-ui-bg', hasUi);
    const launch = normalizeBackground(state.backgrounds?.launch);
    const launchActive = Boolean(backgroundURL(launch.image));
    document.querySelectorAll('.launch-block').forEach(block => {
      const layer = block.querySelector('.launch-backdrop');
      paintBackdrop(layer?.querySelector('.launch-backdrop-image'), layer, launch);
      block.classList.toggle('has-launch-bg', launchActive);
    });
    syncBackgroundControls();
  }

  function syncBackgroundControls() {
    const entries = [
      ['ui', 'selUiBgFill', 'uiBgBlurThumb', 'uiBgBlurValue', 'uiBgOpacityThumb', 'uiBgOpacityValue', 'removeUiBgBtn'],
      ['launch', 'selLaunchBgFill', 'launchBgBlurThumb', 'launchBgBlurValue', 'launchBgOpacityThumb', 'launchBgOpacityValue', 'removeLaunchBgBtn']
    ];
    for (const [key, fillId, blurId, blurValueId, opacityId, opacityValueId, removeId] of entries) {
      const config = normalizeBackground(state.backgrounds?.[key]);
      const fill = document.getElementById(fillId);
      if (fill && fill.value !== config.fill) fill.value = config.fill;
      const blur = document.getElementById(blurId);
      if (blur) blur.value = config.blur;
      const blurValue = document.getElementById(blurValueId);
      if (blurValue) blurValue.textContent = `${config.blur} px`;
      const opacity = document.getElementById(opacityId);
      if (opacity) opacity.value = config.opacity;
      const opacityValue = document.getElementById(opacityValueId);
      if (opacityValue) opacityValue.textContent = `${config.opacity}%`;
      const remove = document.getElementById(removeId);
      if (remove) remove.hidden = !config.image;
    }
  }

  async function pickBackground(target) {
    const label = target === 'ui' ? '启动器界面背景' : '启动窗口背景';
    if (!isTauri) { showSnackbar(`请在 VStarstrap 桌面版中选择${label}`, 'alert'); return; }
    let path;
    try {
      path = await open({
        multiple: false,
        title: translateText(`选择${label}`),
        filters: [{ name: translateText('图片'), extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp', 'avif'] }]
      });
    } catch (error) {
      showSnackbar(`无法打开文件选择器：${String(error?.message || error)}`, 'alert');
      return;
    }
    if (!path || typeof path !== 'string') return;
    try {
      const image = await invoke('import_background', { target, source: path });
      state.backgrounds[target] = { ...normalizeBackground(state.backgrounds[target]), image };
      applyBackgrounds();
      markDirty(true);
      showSnackbar(`已设置${label}`);
    } catch (error) {
      showSnackbar(String(error?.message || error), 'alert');
    }
  }

  async function removeBackground(target) {
    const label = target === 'ui' ? '启动器界面背景' : '启动窗口背景';
    if (!isTauri) { showSnackbar(`请在 VStarstrap 桌面版中移除${label}`, 'alert'); return; }
    try {
      await invoke('remove_background', { target });
    } catch (error) {
      showSnackbar(String(error?.message || error), 'alert');
      return;
    }
    state.backgrounds[target] = { ...normalizeBackground(state.backgrounds[target]), image: '' };
    applyBackgrounds();
    markDirty(true);
    showSnackbar(`已移除${label}`);
  }

  function updateBackgroundField(target, patch, { apply = true } = {}) {
    const next = { ...normalizeBackground(state.backgrounds[target]), ...patch };
    state.backgrounds[target] = normalizeBackground(next);
    if (apply) applyBackgrounds();
    else syncBackgroundControls();
    markDirty(true);
  }

  function rgbToHsl(r, g, b) {
    r /= 255; g /= 255; b /= 255;
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    const l = (max + min) / 2;
    let h = 0;
    let s = 0;
    if (max !== min) {
      const d = max - min;
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
      if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
      else if (max === g) h = (b - r) / d + 2;
      else h = (r - g) / d + 4;
      h *= 60;
    }
    return [h, s, l];
  }

  function hslToHex(h, s, l) {
    const c = (1 - Math.abs(2 * l - 1)) * s;
    const hp = (((h % 360) + 360) % 360) / 60;
    const x = c * (1 - Math.abs((hp % 2) - 1));
    let r = 0; let g = 0; let b = 0;
    if (hp < 1) [r, g, b] = [c, x, 0];
    else if (hp < 2) [r, g, b] = [x, c, 0];
    else if (hp < 3) [r, g, b] = [0, c, x];
    else if (hp < 4) [r, g, b] = [0, x, c];
    else if (hp < 5) [r, g, b] = [x, 0, c];
    else [r, g, b] = [c, 0, x];
    const m = l - c / 2;
    const channel = value => Math.round((value + m) * 255).toString(16).padStart(2, '0');
    return `#${channel(r)}${channel(g)}${channel(b)}`.toUpperCase();
  }

  // Pick a seed colour from the background image: weight every pixel by how
  // colourful and mid-toned it is, then take the circular mean of the hues.
  // The result keeps a pastel lightness so the M3E palette stays close to the
  // lavender default.
  async function extractSeedFromBackground() {
    const ui = normalizeBackground(state.backgrounds?.ui);
    const launch = normalizeBackground(state.backgrounds?.launch);
    const name = ui.image || launch.image;
    if (!name) { showSnackbar('请先设置启动器界面或启动窗口的背景图片', 'alert'); return; }
    const url = backgroundURL(name);
    if (!url) { showSnackbar('请在 VStarstrap 桌面版中使用背景取色', 'alert'); return; }
    const button = document.getElementById('bgSeedBtn');
    if (button) button.disabled = true;
    try {
      const response = await fetch(url);
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const bitmap = await createImageBitmap(await response.blob());
      const size = 64;
      const canvas = document.createElement('canvas');
      canvas.width = size;
      canvas.height = size;
      const context = canvas.getContext('2d', { willReadFrequently: true });
      context.drawImage(bitmap, 0, 0, size, size);
      bitmap.close?.();
      const pixels = context.getImageData(0, 0, size, size).data;
      let cos = 0;
      let sin = 0;
      for (let i = 0; i < pixels.length; i += 4) {
        const [h, s, l] = rgbToHsl(pixels[i], pixels[i + 1], pixels[i + 2]);
        if (s < 0.12 || l < 0.08 || l > 0.94) continue;
        const weight = s * (1 - Math.abs(l - 0.55) * 1.2);
        if (weight <= 0) continue;
        const angle = (h * Math.PI) / 180;
        cos += Math.cos(angle) * weight;
        sin += Math.sin(angle) * weight;
      }
      if (!cos && !sin) throw new Error('背景图里没有足够的颜色信息');
      let hue = (Math.atan2(sin, cos) * 180) / Math.PI;
      if (hue < 0) hue += 360;
      const seed = hslToHex(hue, 0.68, 0.82);
      state.theme = { ...state.theme, color: seed, followSystem: false };
      applyTheme();
      markDirty(true);
      showSnackbar(`已从背景图生成主题色 ${seed}`, 'palette');
    } catch (error) {
      showSnackbar(`背景取色失败：${String(error?.message || error)}`, 'alert');
    } finally {
      if (button) button.disabled = false;
    }
  }

  function bindBackgrounds() {
    const entries = [
      ['ui', 'pickUiBgBtn', 'removeUiBgBtn', 'selUiBgFill', 'uiBgBlur', 'uiBgBlurThumb', 'uiBgBlurValue', 'uiBgOpacity', 'uiBgOpacityThumb', 'uiBgOpacityValue'],
      ['launch', 'pickLaunchBgBtn', 'removeLaunchBgBtn', 'selLaunchBgFill', 'launchBgBlur', 'launchBgBlurThumb', 'launchBgBlurValue', 'launchBgOpacity', 'launchBgOpacityThumb', 'launchBgOpacityValue']
    ];
    for (const [target, pickId, removeId, fillId, sliderId, blurThumbId, blurValueId, opacitySliderId, opacityThumbId, opacityValueId] of entries) {
      document.getElementById(pickId)?.addEventListener('click', () => { void pickBackground(target); });
      document.getElementById(removeId)?.addEventListener('click', () => { void removeBackground(target); });
      document.getElementById(fillId)?.addEventListener('change', event => {
        updateBackgroundField(target, { fill: event.target.value });
      });
      const onBlur = () => {
        const thumb = document.getElementById(blurThumbId);
        const value = Math.min(30, Math.max(0, Math.round(Number(thumb?.value ?? 0))));
        const out = document.getElementById(blurValueId);
        if (out) out.textContent = `${value} px`;
        updateBackgroundField(target, { blur: value });
      };
      document.getElementById(sliderId)?.addEventListener('input', onBlur);
      document.getElementById(blurThumbId)?.addEventListener('input', onBlur);
      const onOpacity = () => {
        const thumb = document.getElementById(opacityThumbId);
        const value = Math.min(100, Math.max(0, Math.round(Number(thumb?.value ?? 100))));
        const out = document.getElementById(opacityValueId);
        if (out) out.textContent = `${value}%`;
        updateBackgroundField(target, { opacity: value });
      };
      document.getElementById(opacitySliderId)?.addEventListener('input', onOpacity);
      document.getElementById(opacityThumbId)?.addEventListener('input', onOpacity);
    }
    document.getElementById('bgSeedBtn')?.addEventListener('click', () => { void extractSeedFromBackground(); });
  }

  // Pages are rendered on first visit so startup stays light even with large
  // FastFlag/mod lists. The home page is still the default active page.
  const renderedPages = new Set();
  const pageRenderers = {
    home: () => { renderPinnedPlaces(); renderRecentGames(); },
    history: renderGameHistory,
    integrations: renderCustomApps,
    fastflags: renderFastFlags,
    mods: () => { renderMods(); void gameFonts.render(); },
    deployment: renderCacheItems,
    tools: () => { renderToolsView(); renderAudioTools(); renderImageTools(); }
  };
  function renderPageIfNeeded(pageId) {
    if (renderedPages.has(pageId)) return;
    const render = pageRenderers[pageId];
    if (!render) return;
    renderedPages.add(pageId);
    render();
  }

  function switchPage(pageId) {
    if (!PAGE_TITLES[pageId]) return;
    if (pageId !== state.activePage) document.querySelector('.scroll-area').scrollTop = 0;
    state.activePage = pageId;
    document.getElementById('topBarTitle').textContent = PAGE_TITLES[pageId];
    document.querySelectorAll('.page-view').forEach(v => v.classList.toggle('active', v.id === 'page-' + pageId));
    document.querySelectorAll('#desktopNav .rail-item').forEach(b => b.classList.toggle('active', b.dataset.page === pageId));
    document.querySelectorAll('#mobileNav .mobile-btn').forEach(b => b.classList.toggle('active', b.dataset.page === pageId));
    renderPageIfNeeded(pageId);
  }

  function upsertFastFlag(name, value, category) {
    const existing = state.fastFlags.find(f => f.name === name);
    if (existing) { existing.value = String(value); delete existing.original; }
    else state.fastFlags.unshift({ id: 'ff-' + Date.now() + Math.random().toString(16).slice(2, 5), name, value: String(value), category });
  }

  function removeFastFlags(names) {
    const set = new Set(names);
    state.fastFlags = state.fastFlags.filter(f => !set.has(f.name));
  }

  const rendererFlags = {
    'Direct3D 11': 'FFlagDebugGraphicsPreferD3D11',
    'Direct3D 10': 'FFlagDebugGraphicsPreferD3D11FL10',
    Vulkan: 'FFlagDebugGraphicsPreferVulkan',
    OpenGL: 'FFlagDebugGraphicsPreferOpenGL'
  };
  const lightingFlags = {
    Voxel: 'FFlagDebugForceFutureIsBrightPhase1',
    ShadowMap: 'FFlagDebugForceFutureIsBrightPhase2',
    Future: 'FFlagDebugForceFutureIsBrightPhase3'
  };
  const textureKeys = ['DFFlagTextureQualityOverrideEnabled', 'DFIntTextureQualityOverride'];
  const altEnterKey = 'FFlagHandleAltEnterFullscreenManually';
  const msaaKey = 'FIntDebugForceMSAASamples';
  const shadowIntensityKey = 'FIntRenderShadowIntensity';
  const dpiScaleKey = 'DFFlagDisableDPIScale';
  const grassKeys = ['FIntFRMMaxGrassDistance', 'FIntFRMMinGrassDistance', 'FIntGrassMovementReducedMotionFactor'];
  const graySkyKey = 'FFlagDebugSkyGray';

  function syncEngineToFlags(key) {
    const groups = {
      renderer: Object.values(rendererFlags),
      lighting: Object.values(lightingFlags),
      texture: textureKeys,
      msaa: [msaaKey],
      disableShadows: [shadowIntensityKey],
      disableAltEnter: [altEnterKey]
    };
    if (!groups[key]) return;
    removeFastFlags(groups[key]);
    const value = state.engine[key];
    if (key === 'renderer' && rendererFlags[value]) upsertFastFlag(rendererFlags[value], 'True', 'render');
    if (key === 'lighting' && lightingFlags[value]) upsertFastFlag(lightingFlags[value], 'True', 'render');
    if (key === 'texture' && value !== 'Auto') {
      upsertFastFlag(textureKeys[0], 'True', 'render');
      upsertFastFlag(textureKeys[1], value, 'render');
    }
    if (key === 'msaa' && value !== 'Auto') upsertFastFlag(msaaKey, value, 'render');
    if (key === 'disableShadows' && value) upsertFastFlag(shadowIntensityKey, '0', 'render');
    if (key === 'disableAltEnter' && value) upsertFastFlag(altEnterKey, 'False', 'ui');
  }

  function syncFlagsToEngine() {
    const flags = buildFlagsJson();
    const yes = name => String(flags[name]).toLowerCase() === 'true';
    const choices = Object.keys(rendererFlags).filter(name => yes(rendererFlags[name]));
    state.engine.renderer = choices.length === 1 ? choices[0] : 'Automatic';
    const lighting = Object.entries(lightingFlags).filter(([, flag]) => yes(flag));
    state.engine.lighting = lighting.length === 1 ? lighting[0][0] : 'Game';
    state.engine.disableShadows = String(flags[shadowIntensityKey]) === '0';
    state.engine.disableAltEnter = String(flags[altEnterKey]).toLowerCase() === 'false';
    const texture = String(flags[textureKeys[1]]);
    state.engine.texture = yes(textureKeys[0]) && /^[0-3]$/.test(texture) ? texture : 'Auto';
    const msaa = String(flags[msaaKey]);
    state.engine.msaa = /^[124]$/.test(msaa) ? msaa : 'Auto';

    setSwitchState(document.getElementById('swDisableDpi'), yes(dpiScaleKey));
    setSwitchState(document.getElementById('swReduceGrass'), String(flags.FIntFRMMaxGrassDistance) === '0');
    setSwitchState(document.getElementById('swGraySky'), yes(graySkyKey));

    syncQuickFlagChips(flags);
    syncControls();
    if (state.desktopReady) applyEngineCapabilities();
  }

  function syncQuickFlagChips(flags) {
    document.querySelectorAll('#quickFlagChips m3e-filter-chip').forEach(chip => {
      const name = chip.dataset.quickFlag;
      const expected = String(chip.dataset.quickVal).toLowerCase();
      const current = flags[name];
      chip.selected = current !== undefined && String(current).toLowerCase() === expected;
    });
  }

  function applyEnginePreset(presetId, options = {}) {
    if (presetId === 'balanced') {
      state.engine.fps = 0;
      state.engine.renderer = 'Automatic';
      state.engine.lighting = 'Game';
      state.engine.texture = 'Auto';
      state.engine.msaa = 'Auto';
      state.engine.disableShadows = false;
      state.engine.disableAltEnter = false;
      ['renderer', 'lighting', 'texture', 'msaa', 'disableShadows', 'disableAltEnter'].forEach(syncEngineToFlags);
      removeFastFlags([dpiScaleKey, graySkyKey, ...grassKeys]);
      if (!options.silent) showSnackbar('已应用「默认均衡」方案');
    } else if (presetId === 'lowend') {
      state.engine.fps = 120;
      state.engine.renderer = 'Direct3D 11';
      state.engine.lighting = 'Game';
      state.engine.texture = '1';
      state.engine.msaa = '1';
      state.engine.disableShadows = true;
      state.engine.disableAltEnter = false;
      ['renderer', 'lighting', 'texture', 'msaa', 'disableShadows', 'disableAltEnter'].forEach(syncEngineToFlags);
      upsertFastFlag('FIntFRMMaxGrassDistance', '0', 'render');
      upsertFastFlag('FIntFRMMinGrassDistance', '0', 'render');
      upsertFastFlag('FIntGrassMovementReducedMotionFactor', '0', 'render');
      removeFastFlags([dpiScaleKey, graySkyKey]);
      if (!options.silent) showSnackbar('已应用「低配流畅」方案');
    } else if (presetId === 'competitive') {
      state.engine.fps = 240;
      state.engine.renderer = 'Direct3D 11';
      state.engine.lighting = 'Game';
      state.engine.texture = 'Auto';
      state.engine.msaa = '1';
      state.engine.disableShadows = false;
      state.engine.disableAltEnter = true;
      ['renderer', 'lighting', 'texture', 'msaa', 'disableShadows', 'disableAltEnter'].forEach(syncEngineToFlags);
      upsertFastFlag(dpiScaleKey, 'True', 'ui');
      upsertFastFlag(graySkyKey, 'True', 'render');
      removeFastFlags(grassKeys);
      if (!options.silent) showSnackbar('已应用「高帧竞技」方案');
    } else if (presetId === 'quality') {
      state.engine.fps = 144;
      state.engine.renderer = 'Direct3D 11';
      state.engine.lighting = 'Future';
      state.engine.texture = '3';
      state.engine.msaa = '4';
      state.engine.disableShadows = false;
      state.engine.disableAltEnter = false;
      ['renderer', 'lighting', 'texture', 'msaa', 'disableShadows', 'disableAltEnter'].forEach(syncEngineToFlags);
      upsertFastFlag(dpiScaleKey, 'True', 'ui');
      removeFastFlags([graySkyKey, ...grassKeys]);
      if (!options.silent) showSnackbar('已应用「高清画质」方案');
    }

    document.querySelectorAll('#enginePresetGrid .preset-tile').forEach(tile => {
      tile.classList.toggle('active', tile.dataset.enginePreset === presetId);
    });
    flagsEdited();
  }

  function flagsEdited() {
    syncFlagsToEngine();
    renderFastFlags();
    updateKPIs();
    markDirty(true);
  }

  /* ── Scene profiles ─────────────────────────────────────────────────── */

  const THEME_VARIANTS = ['tonal-spot', 'vibrant', 'expressive', 'monochrome'];
  const SPLASH_STYLES = ['m3e', 'fluent', 'vista', 'minimal'];
  const CONTRAST_LEVELS = ['standard', 'medium', 'high'];

  const BUILTIN_PROFILES = [
    {
      id: 'balanced', title: '默认均衡',
      apply() {
        applyEnginePreset('balanced', { silent: true });
        state.integrations = clone(DEFAULT_STATE.integrations);
        state.overlay = clone(overlayDefaults);
      }
    },
    {
      id: 'lowend', title: '低配流畅',
      apply() {
        applyEnginePreset('lowend', { silent: true });
        state.integrations = clone(DEFAULT_STATE.integrations);
        state.overlay = clone(overlayDefaults);
      }
    },
    {
      id: 'competitive', title: '高帧竞技',
      apply() {
        applyEnginePreset('competitive', { silent: true });
        state.integrations = clone(DEFAULT_STATE.integrations);
        state.overlay = clone(overlayDefaults);
      }
    },
    {
      id: 'quality', title: '高清画质',
      apply() {
        applyEnginePreset('quality', { silent: true });
        state.integrations = clone(DEFAULT_STATE.integrations);
        state.overlay = clone(overlayDefaults);
      }
    },
    {
      id: 'stream', title: '直播录制',
      apply() {
        applyEnginePreset('balanced', { silent: true });
        state.overlay = { ...clone(overlayDefaults), enabled: true, hud: true, autoReplay: true, hudRegion: true, hudPerformance: true, hudClock: true, hudCapture: true };
        state.integrations = { ...clone(DEFAULT_STATE.integrations), activityTracking: true, serverLocation: true };
        if (/^[1-9][0-9]{15,19}$/.test(String(state.integrations.discordAppId || '').trim())) state.integrations.discordRpc = true;
      }
    },
    {
      id: 'clean', title: '纯净模式',
      apply() {
        applyEnginePreset('balanced', { silent: true });
        state.integrations = clone(DEFAULT_STATE.integrations);
        state.overlay = { ...clone(overlayDefaults), enabled: false, hud: false, autoReplay: false };
      }
    }
  ];

  function sanitizeTheme(theme) {
    const next = { ...DEFAULT_STATE.theme, ...(theme && typeof theme === 'object' ? theme : {}) };
    if (!/^#[0-9a-f]{6}$/i.test(String(next.color))) next.color = DEFAULT_STATE.theme.color;
    if (!['light', 'dark'].includes(next.scheme)) next.scheme = DEFAULT_STATE.theme.scheme;
    if (!THEME_VARIANTS.includes(next.variant)) next.variant = DEFAULT_STATE.theme.variant;
    if (!SPLASH_STYLES.includes(next.splashStyle)) next.splashStyle = DEFAULT_STATE.theme.splashStyle;
    next.expressiveMotion = next.expressiveMotion !== false;
    return next;
  }

  function currentProfileSnapshot() {
    return {
      theme: clone(state.theme),
      contrast: state.contrast || 'standard',
      engine: clone(state.engine),
      fastFlags: buildFlagsJson(),
      integrations: clone(state.integrations),
      overlay: clone(state.overlay),
      font: state.font,
      fontScope: state.fontScope,
      deployment: clone(state.deployment)
    };
  }

  function applyProfileSnapshot(snapshot) {
    if (!snapshot || typeof snapshot !== 'object' || Array.isArray(snapshot)) return false;
    const plain = value => value && typeof value === 'object' && !Array.isArray(value);
    state.theme = sanitizeTheme(snapshot.theme);
    state.contrast = CONTRAST_LEVELS.includes(snapshot.contrast) ? snapshot.contrast : 'standard';
    state.engine = { ...DEFAULT_STATE.engine, ...(plain(snapshot.engine) ? snapshot.engine : {}) };
    state.fastFlags = flagsToRows(plain(snapshot.fastFlags) ? snapshot.fastFlags : {});
    state.integrations = { ...DEFAULT_STATE.integrations, ...(plain(snapshot.integrations) ? snapshot.integrations : {}) };
    state.overlay = { ...overlayDefaults, ...(plain(snapshot.overlay) ? snapshot.overlay : {}) };
    if (typeof snapshot.font === 'string' && snapshot.font) state.font = snapshot.font;
    state.fontScope = snapshot.fontScope === 'builder' ? 'builder' : 'all';
    if (plain(snapshot.deployment)) state.deployment = { ...DEFAULT_STATE.deployment, ...snapshot.deployment };
    return true;
  }

  function profileSummary(profile) {
    const snapshot = profile.snapshot || {};
    const flagCount = snapshot.fastFlags && typeof snapshot.fastFlags === 'object' ? Object.keys(snapshot.fastFlags).length : 0;
    const scheme = snapshot.theme?.scheme === 'light' ? '浅色' : '深色';
    const fps = snapshot.engine?.fps === FPS_UNLIMITED ? '无限制' : snapshot.engine?.fps ? `${snapshot.engine.fps} FPS` : '默认帧率';
    return `${scheme} · ${fps} · ${flagCount} 项 FastFlags`;
  }

  function renderProfiles() {
    const list = document.getElementById('profileList');
    if (!list) return;
    const badge = document.getElementById('badgeProfiles');
    if (badge) badge.textContent = String(state.profiles.length);
    document.querySelectorAll('#builtinProfileGrid .preset-tile').forEach(tile => {
      tile.classList.toggle('active', state.activeProfile === `builtin:${tile.dataset.builtinProfile}`);
    });
    if (!state.profiles.length) {
      list.innerHTML = `<div class="empty-block">
        <span class="ico" data-ico="bookmark"></span>
        <strong>还没有自定义档案</strong>
        <span class="item-desc">调好设置后，在上方输入名称并点击「保存当前为档案」。</span>
      </div>`;
      hydrateIcons(list);
      return;
    }
    list.innerHTML = state.profiles.map(profile => {
      const active = state.activeProfile === profile.id;
      const stamp = profile.updatedAt ? new Date(profile.updatedAt).toLocaleString('zh-CN', { hour12: false }) : '';
      const name = escapeHTML(profile.name);
      return `<div class="m3e-list-item profile-item" data-profile-id="${escapeHTML(profile.id)}">
        <div class="item-copy">
          <div class="item-title">${name}${active ? ' <span class="profile-current">当前</span>' : ''}</div>
          <div class="item-desc">${escapeHTML(profileSummary(profile))}${stamp ? ' · 更新于 ' + escapeHTML(stamp) : ''}</div>
        </div>
        <div class="profile-actions">
          <m3e-button variant="${active ? 'filled' : 'tonal'}" data-profile-action="apply">应用</m3e-button>
          <m3e-button variant="outlined" data-profile-action="update">覆盖更新</m3e-button>
          <m3e-icon-button variant="standard" data-profile-action="delete" aria-label="删除档案 ${name}">
            <span class="ico sm" data-ico="trash"></span>
          </m3e-icon-button>
        </div>
      </div>`;
    }).join('');
    hydrateIcons(list);
  }

  function saveProfileFromInput() {
    const input = document.getElementById('profileNameInput');
    const name = String(input.value || '').trim().slice(0, 40);
    if (!name) {
      showSnackbar('请先输入档案名称', 'alert');
      input.focus();
      return;
    }
    const now = new Date().toISOString();
    const existing = state.profiles.find(profile => profile.name === name);
    if (existing) {
      existing.snapshot = currentProfileSnapshot();
      existing.updatedAt = now;
      state.activeProfile = existing.id;
      showSnackbar(`已覆盖档案「${name}」`);
    } else {
      const id = `profile-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
      state.profiles.unshift({ id, name, createdAt: now, updatedAt: now, snapshot: currentProfileSnapshot() });
      state.activeProfile = id;
      showSnackbar(`已保存档案「${name}」`);
    }
    input.value = '';
    renderProfiles();
    markDirty(true);
  }

  async function applyProfileById(id) {
    const profile = state.profiles.find(item => item.id === id);
    if (!profile) return;
    if (state.dirty && !await confirmAction(`应用档案「${profile.name}」会覆盖当前未保存的设置，继续吗？`)) return;
    if (!applyProfileSnapshot(profile.snapshot)) {
      showSnackbar('档案内容无法读取', 'alert');
      return;
    }
    state.activeProfile = profile.id;
    initRender();
    markDirty(true);
    showSnackbar(`已应用档案「${profile.name}」，保存配置后持久生效`);
  }

  async function updateProfileById(id) {
    const profile = state.profiles.find(item => item.id === id);
    if (!profile) return;
    if (!await confirmAction(`用当前设置覆盖档案「${profile.name}」？`)) return;
    profile.snapshot = currentProfileSnapshot();
    profile.updatedAt = new Date().toISOString();
    state.activeProfile = profile.id;
    renderProfiles();
    markDirty(true);
    showSnackbar(`已更新档案「${profile.name}」`);
  }

  async function deleteProfileById(id) {
    const profile = state.profiles.find(item => item.id === id);
    if (!profile) return;
    if (!await confirmAction(`删除档案「${profile.name}」？此操作不可撤销。`)) return;
    state.profiles = state.profiles.filter(item => item.id !== id);
    if (state.activeProfile === id) state.activeProfile = '';
    renderProfiles();
    markDirty(true);
    showSnackbar(`已删除档案「${profile.name}」`);
  }

  async function applyBuiltinProfile(id) {
    const profile = BUILTIN_PROFILES.find(item => item.id === id);
    if (!profile) return;
    if (state.dirty && !await confirmAction(`应用内置场景「${profile.title}」会覆盖当前未保存的设置，继续吗？`)) return;
    profile.apply();
    state.activeProfile = `builtin:${id}`;
    initRender();
    markDirty(true);
    showSnackbar(`已应用「${profile.title}」场景，保存配置后持久生效`);
  }

  /* ── Tools: Roblox cached audio extraction ─────────────────────────── */

  const AUDIO_DURATION_BUCKETS = [
    ['short', '短音效（30 秒内）'],
    ['medium', '中等（30 秒–2 分钟）'],
    ['long', '长音频（2–5 分钟）'],
    ['verylong', '超长（5 分钟以上）'],
    ['unknown', '未知时长']
  ];
  const AUDIO_TIME_BUCKETS = [
    ['today', '今天'],
    ['yesterday', '昨天'],
    ['week', '近 7 天'],
    ['month', '近 30 天'],
    ['older', '更早'],
    ['unknown', '未知时间']
  ];

  function startOfLocalDay(ms) {
    const date = new Date(ms);
    return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
  }

  function formatAudioDate(ms) {
    if (typeof ms !== 'number' || !Number.isFinite(ms)) return '未知日期';
    const date = new Date(ms);
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  }

  function formatAudioSize(bytes) {
    if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) return '—';
    if (bytes >= 1024 * 1024 * 1024) return `${(bytes / 1024 / 1024 / 1024).toFixed(2)} GB`;
    if (bytes >= 1024 * 1024) return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  function formatAudioDuration(ms) {
    if (typeof ms !== 'number' || !Number.isFinite(ms) || ms <= 0) return '未知时长';
    const seconds = Math.round(ms / 1000);
    if (seconds < 60) return `${Math.max(1, seconds)} 秒`;
    const minutes = Math.floor(seconds / 60);
    const rest = seconds % 60;
    if (minutes >= 60) return `${Math.floor(minutes / 60)} 小时 ${minutes % 60} 分`;
    return `${minutes} 分 ${String(rest).padStart(2, '0')} 秒`;
  }

  function audioDurationBucket(item) {
    const ms = item && typeof item.durationMs === 'number' ? item.durationMs : null;
    if (ms === null || !Number.isFinite(ms)) return 'unknown';
    if (ms < 30000) return 'short';
    if (ms < 120000) return 'medium';
    if (ms < 300000) return 'long';
    return 'verylong';
  }

  function audioTimeBucket(item) {
    const ms = item && typeof item.mtimeMs === 'number' ? item.mtimeMs : null;
    if (ms === null || !Number.isFinite(ms)) return 'unknown';
    const today = startOfLocalDay(Date.now());
    if (ms >= today) return 'today';
    if (ms >= today - 86400000) return 'yesterday';
    if (ms >= today - 6 * 86400000) return 'week';
    if (ms >= today - 29 * 86400000) return 'month';
    return 'older';
  }

  function audioBucketLabel(grouping, key) {
    if (grouping === 'duration') {
      const found = AUDIO_DURATION_BUCKETS.find(bucket => bucket[0] === key);
      return found ? found[1] : '未知时长';
    }
    const found = AUDIO_TIME_BUCKETS.find(bucket => bucket[0] === key);
    const label = found ? found[1] : '未知时间';
    if (key === 'today') return `${label} · ${formatAudioDate(Date.now())}`;
    if (key === 'yesterday') return `${label} · ${formatAudioDate(Date.now() - 86400000)}`;
    return label;
  }

  function filteredAudioItems() {
    const audio = state.audio;
    const query = String(audio.search || '').trim().toLowerCase();
    const items = Array.isArray(audio.items) ? audio.items : [];
    return query
      ? items.filter(item => `${item.name} ${item.codec} ${item.format}`.toLowerCase().includes(query))
      : items;
  }

  function groupedAudioItems() {
    const items = filteredAudioItems();
    const grouping = state.audioTools.grouping || 'time';
    if (grouping === 'none') return [{ key: 'all', label: '', showLabel: false, items }];
    const map = new Map();
    for (const item of items) {
      const key = grouping === 'duration' ? audioDurationBucket(item) : audioTimeBucket(item);
      if (!map.has(key)) map.set(key, []);
      map.get(key).push(item);
    }
    const order = (grouping === 'duration' ? AUDIO_DURATION_BUCKETS : AUDIO_TIME_BUCKETS).map(bucket => bucket[0]);
    return order.filter(key => map.has(key)).map(key => ({
      key,
      label: audioBucketLabel(grouping, key),
      showLabel: true,
      items: map.get(key)
    }));
  }

  function audioSelectedIds() {
    return Object.keys(state.audio.selected || {}).filter(id => state.audio.selected[id]);
  }

  /* ── Tools home (tool cards) ───────────────────────────────────────── */

  function renderToolsView() {
    const view = ['audio', 'image'].includes(state.toolsView) ? state.toolsView : 'home';
    const home = document.getElementById('toolHomeView');
    const audioView = document.getElementById('audioToolView');
    const imageView = document.getElementById('imageToolView');
    if (home) home.hidden = view !== 'home';
    if (audioView) audioView.hidden = view !== 'audio';
    if (imageView) imageView.hidden = view !== 'image';
    document.querySelectorAll('#toolCards .preset-tile').forEach(tile => {
      const active = tile.dataset.tool === view;
      tile.classList.toggle('active', active);
      tile.setAttribute('aria-pressed', active ? 'true' : 'false');
    });
  }

  function openTool(tool) {
    if (!['audio', 'image'].includes(tool)) return;
    if (state.toolsView !== tool) {
      state.toolsView = tool;
      const area = document.querySelector('.scroll-area');
      if (area) area.scrollTop = 0;
    }
    renderToolsView();
    if (tool === 'audio') renderAudioTools();
    else renderImageTools();
  }

  function leaveTool() {
    state.toolsView = 'home';
    const area = document.querySelector('.scroll-area');
    if (area) area.scrollTop = 0;
    renderToolsView();
  }

  function bindToolHome() {
    document.querySelectorAll('#toolCards .preset-tile').forEach(tile => {
      tile.addEventListener('click', () => openTool(tile.dataset.tool));
    });
    document.getElementById('audioToolBackBtn').addEventListener('click', () => {
      stopAudioPreview();
      leaveTool();
    });
    document.getElementById('imageToolBackBtn').addEventListener('click', () => leaveTool());
  }

  /* ── Tools: audio preview through the vstaraudio scheme ─────────────── */

  function audioPreviewURL(item) {
    const internals = window.__TAURI_INTERNALS__;
    if (!internals || typeof internals.convertFileSrc !== 'function' || !item || !item.id) return '';
    try {
      return internals.convertFileSrc(item.id, 'vstaraudio');
    } catch {
      return '';
    }
  }

  function updateAudioPlayUI() {
    const list = document.getElementById('audioList');
    if (!list) return;
    list.querySelectorAll('[data-audio-play]').forEach(btn => {
      const playing = btn.dataset.audioPlay === state.audio.playingId;
      btn.classList.toggle('playing', playing);
      btn.textContent = playing ? '■ 停止' : '▶ 试听';
      btn.setAttribute('aria-pressed', playing ? 'true' : 'false');
    });
  }

  function stopAudioPreview() {
    const el = document.getElementById('audioPreview');
    if (el) {
      try { el.pause(); } catch { /* ignore */ }
      el.removeAttribute('src');
      el.load();
    }
    state.audio.playingId = '';
    updateAudioPlayUI();
  }

  async function toggleAudioPreview(id) {
    const el = document.getElementById('audioPreview');
    if (!el) return;
    if (state.audio.playingId === id) {
      stopAudioPreview();
      return;
    }
    const item = state.audio.items.find(entry => entry.id === id);
    if (!item) return;
    const url = audioPreviewURL(item);
    if (!url) {
      showSnackbar('当前环境不支持音频试听', 'alert');
      return;
    }
    state.audio.playingId = id;
    updateAudioPlayUI();
    el.src = url;
    try {
      await el.play();
    } catch (error) {
      state.audio.playingId = '';
      updateAudioPlayUI();
      showSnackbar(`无法试听该音频：${error?.message || error}`, 'alert');
    }
  }

  function updateAudioCollapsedNote() {
    const note = document.getElementById('audioCollapsedNote');
    if (!note) return;
    const audio = state.audio;
    const total = filteredAudioItems().length;
    const selected = audioSelectedIds().length;
    const visible = total > 0 && !audio.listExpanded;
    note.hidden = !visible;
    if (visible) note.textContent = `共 ${total} 个音频，当前已选 ${selected} 个（默认全选，可直接导出）。点击「展开列表」逐个试听与调整选择。`;
  }

  function audioRowHTML(item) {
    const selected = Boolean(state.audio.selected[item.id]);
    const result = state.audio.results[item.id];
    const badge = result
      ? (result.ok ? '<span class="audio-badge is-ok">已导出</span>' : '<span class="audio-badge is-error">导出失败</span>')
      : '';
    const errorLine = result && !result.ok ? `<div class="item-desc is-error">${escapeHTML(result.error || '导出失败')}</div>` : '';
    const name = escapeHTML(item.name || '');
    const playing = state.audio.playingId === item.id;
    return `<div class="audio-row${selected ? ' selected' : ''}" data-audio-row="${escapeHTML(item.id)}">
      <input class="audio-check" type="checkbox" data-audio-check="${escapeHTML(item.id)}" ${selected ? 'checked' : ''} aria-label="选择音频 ${name}" />
      <div class="audio-row-main">
        <div class="audio-row-title mono">${name}</div>
        <div class="audio-row-meta">
          <span class="audio-badge">${escapeHTML(String(item.format || '').toUpperCase())} · ${escapeHTML(item.codec || '')}</span>
          <span class="audio-badge">${escapeHTML(formatAudioDuration(item.durationMs))}</span>
          <span class="audio-badge">${escapeHTML(formatAudioDate(item.mtimeMs))}</span>
          <span class="audio-badge">${escapeHTML(formatAudioSize(item.sizeBytes))}</span>
        </div>
        ${errorLine}
      </div>
      <div class="audio-row-actions">${badge}<button type="button" class="audio-play-btn${playing ? ' playing' : ''}" data-audio-play="${escapeHTML(item.id)}" aria-pressed="${playing ? 'true' : 'false'}" aria-label="试听或停止 ${name}">${playing ? '■ 停止' : '▶ 试听'}</button></div>
    </div>`;
  }

  function updateAudioSelectionUI() {
    const list = document.getElementById('audioList');
    if (list) {
      list.querySelectorAll('[data-audio-check]').forEach(box => {
        const selected = Boolean(state.audio.selected[box.dataset.audioCheck]);
        box.checked = selected;
        box.closest('.audio-row')?.classList.toggle('selected', selected);
      });
    }
    const count = audioSelectedIds().length;
    const hint = document.getElementById('audioSelectHint');
    if (hint) hint.textContent = `已选 ${count} 个`;
    const all = document.getElementById('audioSelectAll');
    if (all) {
      const filtered = filteredAudioItems();
      all.checked = filtered.length > 0 && filtered.every(item => state.audio.selected[item.id]);
      all.indeterminate = count > 0 && !all.checked;
    }
    updateAudioCollapsedNote();
    renderAudioExportState();
  }

  function renderAudioExportState() {
    const audio = state.audio;
    const count = audioSelectedIds().length;
    const busy = Boolean(audio.exporting);
    const exportBtn = document.getElementById('audioExportBtn');
    if (exportBtn) exportBtn.disabled = busy || count === 0 || audio.scanning;
    const cancelBtn = document.getElementById('audioCancelExportBtn');
    if (cancelBtn) cancelBtn.hidden = !busy;
    const scanBtn = document.getElementById('scanAudioBtn');
    if (scanBtn) scanBtn.disabled = Boolean(audio.scanning || busy);
    const clearBtn = document.getElementById('clearAudioCacheBtn');
    if (clearBtn) clearBtn.disabled = Boolean(audio.scanning || busy);
    const bar = document.getElementById('audioExportProgress');
    if (bar) {
      bar.hidden = !busy;
      bar.value = audio.progress.total ? Math.round((audio.progress.done / audio.progress.total) * 100) : 0;
    }
    const summary = document.getElementById('audioExportSummary');
    if (summary) {
      if (busy) summary.textContent = `正在导出 ${audio.progress.done} / ${audio.progress.total}…`;
      else if (audio.lastExport) summary.textContent = audio.lastExport;
      else summary.textContent = count ? `已选 ${count} 个音频，点击右侧按钮开始导出。` : '先在上方选择要导出的音频。';
    }
  }

  function renderAudioList() {
    const list = document.getElementById('audioList');
    if (!list) return;
    const audio = state.audio;
    const groups = groupedAudioItems();
    const total = groups.reduce((sum, group) => sum + group.items.length, 0);
    const limit = Math.max(50, Number(audio.limit) || 100);
    const expanded = Boolean(audio.listExpanded) && total > 0;
    let rendered = 0;
    if (expanded) {
      const parts = [];
      for (const group of groups) {
        if (rendered >= limit) break;
        const shown = group.items.slice(0, limit - rendered);
        rendered += shown.length;
        if (group.showLabel) {
          parts.push(`<div class="audio-group-head"><span class="audio-group-title">${escapeHTML(group.label)}</span><span class="audio-group-count">${group.items.length} 个</span></div>`);
        }
        parts.push(`<div class="audio-group-rows">${shown.map(audioRowHTML).join('')}</div>`);
      }
      list.innerHTML = parts.join('');
    } else {
      list.innerHTML = '';
    }
    list.hidden = !expanded;
    const emptyEl = document.getElementById('audioEmpty');
    if (emptyEl) {
      emptyEl.hidden = total > 0;
      const title = emptyEl.querySelector('.item-title');
      const desc = emptyEl.querySelector('.item-desc');
      if (title) title.textContent = audio.scanned ? '没有符合条件的音频' : '还没有扫描结果';
      if (desc) {
        desc.textContent = audio.scanned
          ? (audio.items.length ? '换个关键词试试，或切换分类方式。' : 'Roblox 缓存中没有识别到音频。可以进入游戏让音频先被加载，再回来扫描。')
          : '点击上方「扫描缓存」，从 Roblox 缓存中识别已加载的游戏音频。';
      }
    }
    const more = document.getElementById('audioLoadMoreBtn');
    if (more) {
      more.hidden = !expanded || rendered >= total;
      more.textContent = `显示更多（剩余 ${Math.max(0, total - rendered)} 个）`;
    }
    const toggle = document.getElementById('audioToggleListBtn');
    if (toggle) {
      toggle.hidden = total === 0;
      toggle.textContent = expanded ? '收起列表' : '展开列表';
      toggle.setAttribute('aria-expanded', expanded ? 'true' : 'false');
    }
    const info = document.getElementById('audioRenderInfo');
    if (info) {
      info.textContent = total
        ? `共 ${audio.items.length} 个音频 · 当前列表 ${total} 个${expanded ? ` · 已显示 ${rendered} 个` : ' · 列表已折叠'}`
        : (audio.scanned ? `共 ${audio.items.length} 个音频` : '');
    }
    updateAudioSelectionUI();
  }

  function renderAudioScanSummary(scan) {
    const summary = document.getElementById('audioScanSummary');
    if (!summary) return;
    const audio = state.audio;
    if (!audio.scanned) {
      summary.textContent = '尚未扫描 Roblox 缓存。';
      return;
    }
    const scannedFiles = scan?.scannedFiles ?? audio.scannedFiles ?? 0;
    const elapsed = scan?.elapsedMs ?? audio.elapsedMs ?? 0;
    const timed = audio.items.filter(item => typeof item.durationMs === 'number' && item.durationMs > 0).length;
    summary.textContent = `共检查 ${scannedFiles} 个缓存文件，识别出 ${audio.items.length} 个音频（${timed} 个已解析时长）· 用时 ${(elapsed / 1000).toFixed(1)} 秒。`;
  }

  function renderAudioSources() {
    const list = document.getElementById('audioSourceList');
    if (!list) return;
    const sources = Array.isArray(state.audio.sources) ? state.audio.sources : [];
    list.hidden = !sources.length;
    list.innerHTML = sources.map(source => `<div class="m3e-list-item audio-source-item">
      <div class="item-copy">
        <div class="item-title">${escapeHTML(source.label)}</div>
        <div class="item-desc audio-source-path">${escapeHTML(source.path)}</div>
      </div>
      <div class="audio-source-meta">
        <span class="audio-badge${source.audio ? ' is-ok' : ''}">${source.audio} 个音频</span>
        <span class="audio-badge">${source.files} 个文件</span>
        ${source.cache ? '<span class="audio-badge">可清空</span>' : ''}
      </div>
    </div>`).join('');
  }

  function updateAudioOutputHint() {
    const hint = document.getElementById('audioOutputHint');
    if (!hint) return;
    const dir = String(state.audioTools.outputDir || '').trim();
    const format = state.audioTools.format === 'mp3' ? 'mp3' : 'ogg';
    const base = dir || '导出目录';
    hint.textContent = `按「日期 / 时长」分文件夹保存：${base}\\2026-12-20\\短音效（30 秒内）\\音频.${format}`;
  }

  function syncAudioControls() {
    const tools = state.audioTools;
    const formatSel = document.getElementById('selAudioFormat');
    if (formatSel) formatSel.value = tools.format === 'mp3' ? 'mp3' : 'ogg';
    const outputInput = document.getElementById('audioOutputDirInput');
    if (outputInput) outputInput.value = tools.outputDir || '';
    const customInput = document.getElementById('audioCustomDirInput');
    if (customInput) customInput.value = tools.customDir || '';
    document.querySelectorAll('#audioGroupingChips m3e-button-segment').forEach(segment => {
      segment.checked = (segment.dataset.grouping || 'time') === (tools.grouping || 'time');
    });
  }

  function renderAudioTools() {
    syncAudioControls();
    renderAudioScanSummary();
    renderAudioSources();
    updateAudioOutputHint();
    renderAudioList();
  }

  function applyAudioScan(scan) {
    const audio = state.audio;
    audio.items = Array.isArray(scan.items) ? scan.items : [];
    audio.sources = Array.isArray(scan.sources) ? scan.sources : [];
    audio.scanned = true;
    audio.scanning = false;
    audio.exporting = false;
    audio.limit = 100;
    audio.search = '';
    audio.listExpanded = false;
    audio.playingId = '';
    audio.selected = Object.fromEntries(audio.items.map(item => [item.id, true]));
    audio.results = {};
    audio.progress = { done: 0, total: 0 };
    audio.lastExport = '';
    audio.scannedFiles = Number(scan.scannedFiles) || 0;
    audio.elapsedMs = Number(scan.elapsedMs) || 0;
    audio.defaultOutputDir = scan.defaultOutputDir || '';
    const searchInput = document.getElementById('audioSearchInput');
    if (searchInput) searchInput.value = '';
    if (audio.defaultOutputDir && !state.audioTools.outputDir) {
      state.audioTools.outputDir = audio.defaultOutputDir;
      const outputInput = document.getElementById('audioOutputDirInput');
      if (outputInput) outputInput.value = audio.defaultOutputDir;
    }
    renderAudioScanSummary(scan);
    renderAudioSources();
    updateAudioOutputHint();
    renderAudioList();
  }

  async function pickAudioDirectory(current) {
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中选择目录', 'alert');
      return null;
    }
    try {
      const picked = await open({ directory: true, multiple: false, title: translateText('选择目录') });
      return typeof picked === 'string' && picked ? picked : null;
    } catch (error) {
      showSnackbar(`无法打开目录选择器：${error?.message || error}`, 'alert');
      return null;
    }
  }

  async function scanAudio() {
    const audio = state.audio;
    if (audio.scanning || audio.exporting) return;
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中扫描 Roblox 缓存', 'alert');
      return;
    }
    audio.scanning = true;
    renderAudioExportState();
    const summary = document.getElementById('audioScanSummary');
    if (summary) summary.textContent = '正在扫描 Roblox 缓存，请稍候…';
    try {
      const extraDirs = state.audioTools.customDir ? [state.audioTools.customDir] : [];
      const scan = await tauri.call('scan_audio', { extraDirs });
      if (!scan) throw new Error('没有收到扫描结果');
      applyAudioScan(scan);
      showSnackbar(`已识别 ${scan.items.length} 个音频（用时 ${((scan.elapsedMs || 0) / 1000).toFixed(1)} 秒）`);
    } catch (error) {
      showSnackbar(`扫描失败：${error?.message || error}`, 'alert');
      if (summary) summary.textContent = `扫描失败：${String(error?.message || error)}`;
    } finally {
      audio.scanning = false;
      renderAudioExportState();
    }
  }

  async function clearAudioCache() {
    const audio = state.audio;
    if (audio.scanning || audio.exporting) return;
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中清理缓存', 'alert');
      return;
    }
    const ok = await confirmAction('清空 Roblox 缓存中的音频？只会删除 rbx-storage 与临时缓存里已识别的音频文件，不影响 Roblox 客户端安装文件。清理后进入游戏重新加载音频，再回来扫描即可只看到刚加载的音频。');
    if (!ok) return;
    audio.scanning = true;
    renderAudioExportState();
    const summary = document.getElementById('audioScanSummary');
    if (summary) summary.textContent = '正在清理 Roblox 音频缓存…';
    try {
      const result = await tauri.call('clear_audio_cache', { extraDirs: state.audioTools.customDir ? [state.audioTools.customDir] : [] });
      if (!result) throw new Error('没有收到清理结果');
      applyAudioScan(result.scan);
      const failed = Array.isArray(result.failed) ? result.failed.length : 0;
      showSnackbar(`已删除 ${result.removed} 个缓存音频，释放 ${formatAudioSize(result.freedBytes)}${failed ? `；${failed} 个删除失败` : ''}`);
    } catch (error) {
      showSnackbar(`清理缓存失败：${error?.message || error}`, 'alert');
      if (summary) summary.textContent = `清理失败：${String(error?.message || error)}`;
    } finally {
      audio.scanning = false;
      renderAudioExportState();
    }
  }

  function setAudioSelection(id, checked) {
    if (!id) return;
    if (checked) state.audio.selected[id] = true;
    else delete state.audio.selected[id];
    updateAudioSelectionUI();
  }

  function onAudioProgress(payload) {
    const audio = state.audio;
    if (!audio.exporting) return;
    const done = Number(payload.done) || 0;
    const total = Number(payload.total) || audio.progress.total || 0;
    audio.progress = { done, total };
    if (payload.id) {
      audio.results[payload.id] = payload.ok
        ? { ok: true, output: payload.output || '' }
        : { ok: false, error: payload.error || '导出失败' };
    }
    const bar = document.getElementById('audioExportProgress');
    if (bar) {
      bar.hidden = false;
      bar.value = total ? Math.round((done / total) * 100) : 0;
    }
    const summary = document.getElementById('audioExportSummary');
    if (summary) summary.textContent = `正在导出 ${done} / ${total}…`;
  }

  async function exportSelectedAudio() {
    const audio = state.audio;
    if (audio.scanning || audio.exporting) return;
    const ids = audioSelectedIds();
    if (!ids.length) {
      showSnackbar('请先勾选要导出的音频', 'alert');
      return;
    }
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中导出音频', 'alert');
      return;
    }
    const outputDir = String(state.audioTools.outputDir || '').trim();
    if (!outputDir) {
      showSnackbar('请先选择导出目录', 'alert');
      return;
    }
    if (ids.length > 50 && !await confirmAction(`将导出 ${ids.length} 个音频，每个文件都需要单独转码，可能需要几分钟。继续吗？`)) return;
    audio.exporting = true;
    audio.progress = { done: 0, total: ids.length };
    audio.lastExport = '';
    audio.results = {};
    renderAudioList();
    try {
      const result = await tauri.call('export_audio', { ids, format: state.audioTools.format, outputDir });
      if (!result) throw new Error('没有收到导出结果');
      const failed = Array.isArray(result.failed) ? result.failed.length : 0;
      const exported = Number(result.exported) || 0;
      audio.lastExport = `导出${result.cancelled ? '已取消' : '完成'}：成功 ${exported} 个${failed ? `，失败 ${failed} 个` : ''}，位置 ${result.outputDir || outputDir}`;
      showSnackbar(`已导出 ${exported} 个音频${failed ? `，${failed} 个失败` : ''}`, failed ? 'alert' : 'checkCircle');
    } catch (error) {
      audio.lastExport = `导出失败：${String(error?.message || error)}`;
      showSnackbar(`导出失败：${error?.message || error}`, 'alert');
    } finally {
      audio.exporting = false;
      renderAudioExportState();
      renderAudioList();
    }
  }

  function bindAudioTools() {
    document.getElementById('scanAudioBtn').addEventListener('click', () => { void scanAudio(); });
    document.getElementById('clearAudioCacheBtn').addEventListener('click', () => { void clearAudioCache(); });

    const customInput = document.getElementById('audioCustomDirInput');
    customInput.addEventListener('input', () => {
      state.audioTools.customDir = customInput.value.trim();
      markDirty(true);
    });
    document.getElementById('audioCustomDirBtn').addEventListener('click', async () => {
      const picked = await pickAudioDirectory(state.audioTools.customDir);
      if (!picked) return;
      state.audioTools.customDir = picked;
      customInput.value = picked;
      markDirty(true);
    });

    const searchInput = document.getElementById('audioSearchInput');
    searchInput.addEventListener('input', () => {
      state.audio.search = searchInput.value;
      state.audio.limit = 100;
      renderAudioList();
    });
    document.getElementById('audioSearchBar').addEventListener('clear', () => {
      state.audio.search = '';
      searchInput.value = '';
      state.audio.limit = 100;
      renderAudioList();
    });

    document.querySelectorAll('#audioGroupingChips m3e-button-segment').forEach(segment => {
      segment.addEventListener('change', () => {
        if (!segment.checked) return;
        state.audioTools.grouping = segment.dataset.grouping || 'time';
        state.audio.limit = 100;
        markDirty(true);
        renderAudioList();
      });
    });

    document.getElementById('audioSelectAll').addEventListener('change', event => {
      const checked = Boolean(event.currentTarget.checked);
      for (const item of filteredAudioItems()) {
        if (checked) state.audio.selected[item.id] = true;
        else delete state.audio.selected[item.id];
      }
      updateAudioSelectionUI();
    });
    document.getElementById('audioClearSelectionBtn').addEventListener('click', () => {
      state.audio.selected = {};
      updateAudioSelectionUI();
    });
    document.getElementById('audioToggleListBtn').addEventListener('click', () => {
      state.audio.listExpanded = !state.audio.listExpanded;
      if (!state.audio.listExpanded) stopAudioPreview();
      renderAudioList();
    });
    document.getElementById('audioList').addEventListener('change', event => {
      const box = event.target.closest('[data-audio-check]');
      if (box) setAudioSelection(box.dataset.audioCheck, box.checked);
    });
    document.getElementById('audioList').addEventListener('click', event => {
      if (event.target.closest('input[type="checkbox"]')) return;
      const play = event.target.closest('[data-audio-play]');
      if (play) { void toggleAudioPreview(play.dataset.audioPlay); return; }
      const row = event.target.closest('[data-audio-row]');
      if (row) setAudioSelection(row.dataset.audioRow, !state.audio.selected[row.dataset.audioRow]);
    });
    const previewEl = document.getElementById('audioPreview');
    if (previewEl) {
      previewEl.addEventListener('ended', () => { state.audio.playingId = ''; updateAudioPlayUI(); });
      previewEl.addEventListener('error', () => {
        if (!state.audio.playingId) return;
        state.audio.playingId = '';
        updateAudioPlayUI();
        showSnackbar('无法试听该音频，缓存文件可能已失效', 'alert');
      });
    }
    document.getElementById('audioLoadMoreBtn').addEventListener('click', () => {
      state.audio.limit = Math.max(50, Number(state.audio.limit) || 100) + 100;
      renderAudioList();
    });

    document.getElementById('selAudioFormat').addEventListener('change', event => {
      state.audioTools.format = event.target?.value === 'mp3' ? 'mp3' : 'ogg';
      updateAudioOutputHint();
      markDirty(true);
    });
    const outputInput = document.getElementById('audioOutputDirInput');
    outputInput.addEventListener('input', () => {
      state.audioTools.outputDir = outputInput.value.trim();
      updateAudioOutputHint();
      markDirty(true);
    });
    document.getElementById('audioOutputDirBtn').addEventListener('click', async () => {
      const picked = await pickAudioDirectory(state.audioTools.outputDir || state.audio.defaultOutputDir || '');
      if (!picked) return;
      state.audioTools.outputDir = picked;
      outputInput.value = picked;
      updateAudioOutputHint();
      markDirty(true);
    });

    document.getElementById('audioExportBtn').addEventListener('click', () => { void exportSelectedAudio(); });
    document.getElementById('audioCancelExportBtn').addEventListener('click', () => {
      if (!state.audio.exporting) return;
      void tauri.call('cancel_audio_export').catch(() => {});
      const summary = document.getElementById('audioExportSummary');
      if (summary) summary.textContent = '正在取消导出…';
    });
  }

  /* ── Tools: Roblox cached image / decal extraction ─────────────────── */

  const IMAGE_SIZE_BUCKETS = [
    ['icon', '小图标（≤128px）'],
    ['small', '常规图（129–512px）'],
    ['large', '大图（513–1024px）'],
    ['huge', '超大图（>1024px）'],
    ['unknown', '未知尺寸']
  ];

  function imageSizeBucket(item) {
    const width = Number(item && item.width);
    const height = Number(item && item.height);
    if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return 'unknown';
    const longest = Math.max(width, height);
    if (longest <= 128) return 'icon';
    if (longest <= 512) return 'small';
    if (longest <= 1024) return 'large';
    return 'huge';
  }

  function formatImageDimensions(item) {
    const width = Number(item && item.width);
    const height = Number(item && item.height);
    if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return '未知尺寸';
    return `${width}×${height}`;
  }

  function imageBucketLabel(grouping, key) {
    if (grouping === 'size') {
      const found = IMAGE_SIZE_BUCKETS.find(bucket => bucket[0] === key);
      return found ? found[1] : '未知尺寸';
    }
    return audioBucketLabel('time', key);
  }

  function filteredImageItems() {
    const images = state.images;
    const query = String(images.search || '').trim().toLowerCase();
    const items = Array.isArray(images.items) ? images.items : [];
    return query
      ? items.filter(item => `${item.name} ${item.codec} ${item.format} ${item.width || ''}x${item.height || ''}`.toLowerCase().includes(query))
      : items;
  }

  function groupedImageItems() {
    const items = filteredImageItems();
    const grouping = state.imageTools.grouping || 'time';
    if (grouping === 'none') return [{ key: 'all', label: '', showLabel: false, items }];
    const map = new Map();
    for (const item of items) {
      const key = grouping === 'size' ? imageSizeBucket(item) : audioTimeBucket(item);
      if (!map.has(key)) map.set(key, []);
      map.get(key).push(item);
    }
    const order = (grouping === 'size' ? IMAGE_SIZE_BUCKETS : AUDIO_TIME_BUCKETS).map(bucket => bucket[0]);
    return order.filter(key => map.has(key)).map(key => ({
      key,
      label: imageBucketLabel(grouping, key),
      showLabel: true,
      items: map.get(key)
    }));
  }

  function imageSelectedIds() {
    return Object.keys(state.images.selected || {}).filter(id => state.images.selected[id]);
  }

  function imageThumbURL(item) {
    const internals = window.__TAURI_INTERNALS__;
    if (!internals || typeof internals.convertFileSrc !== 'function' || !item || !item.id) return '';
    try {
      return internals.convertFileSrc(item.id, 'vstarimage');
    } catch {
      return '';
    }
  }

  function imagePreviewURL(item) {
    const internals = window.__TAURI_INTERNALS__;
    if (!internals || typeof internals.convertFileSrc !== 'function' || !item || !item.id) return '';
    try {
      return internals.convertFileSrc(item.id, 'vstarimage');
    } catch {
      return '';
    }
  }

  function openImagePreview(id) {
    const item = state.images.items.find(entry => entry.id === id);
    if (!item) return;
    const dialog = document.getElementById('imagePreviewDialog');
    const img = document.getElementById('imagePreviewImg');
    const title = document.getElementById('imagePreviewTitle');
    const meta = document.getElementById('imagePreviewMeta');
    if (!dialog || !img) return;
    const url = imagePreviewURL(item);
    if (!url) {
      showSnackbar('当前环境不支持图像预览', 'alert');
      return;
    }
    const name = item.name || '图像预览';
    if (title) title.textContent = name;
    img.alt = name;
    img.src = url;
    if (meta) {
      meta.textContent = [formatImageDimensions(item), String(item.format || '').toUpperCase(), formatAudioSize(item.sizeBytes), formatAudioDate(item.mtimeMs)].filter(Boolean).join(' · ');
    }
    if (!dialog.open) dialog.showModal();
  }

  function updateImageCollapsedNote() {
    const note = document.getElementById('imageCollapsedNote');
    if (!note) return;
    const images = state.images;
    const total = filteredImageItems().length;
    const selected = imageSelectedIds().length;
    const visible = total > 0 && !images.listExpanded;
    note.hidden = !visible;
    if (visible) note.textContent = `共 ${total} 张图像，当前已选 ${selected} 张（默认全选，可直接导出）。点击「展开列表」逐个预览与调整选择。`;
  }

  function imageCardHTML(item) {
    const selected = Boolean(state.images.selected[item.id]);
    const result = state.images.results[item.id];
    const badge = result
      ? (result.ok ? '<span class="audio-badge is-ok">已导出</span>' : '<span class="audio-badge is-error">导出失败</span>')
      : '';
    const errorLine = result && !result.ok ? `<div class="item-desc is-error">${escapeHTML(result.error || '导出失败')}</div>` : '';
    const name = escapeHTML(item.name || '');
    const url = escapeHTML(imageThumbURL(item));
    const thumb = url
      ? `<img loading="lazy" decoding="async" src="${url}" alt="${name}" data-image-thumb />`
      : '<span class="image-thumb-fallback">无预览</span>';
    return `<div class="image-card${selected ? ' selected' : ''}" data-image-row="${escapeHTML(item.id)}">
      <div class="image-thumb" data-image-preview="${escapeHTML(item.id)}" title="点击预览大图">
        ${thumb}
        <input class="audio-check image-check" type="checkbox" data-image-check="${escapeHTML(item.id)}" ${selected ? 'checked' : ''} aria-label="选择图像 ${name}" />
      </div>
      <div class="image-card-body">
        <div class="image-card-title mono" title="${name}">${name}</div>
        <div class="audio-row-meta">
          <span class="audio-badge">${escapeHTML(String(item.format || '').toUpperCase())}</span>
          <span class="audio-badge">${escapeHTML(formatImageDimensions(item))}</span>
          <span class="audio-badge">${escapeHTML(formatAudioSize(item.sizeBytes))}</span>
        </div>
        <div class="image-card-meta">
          <span>${escapeHTML(formatAudioDate(item.mtimeMs))}</span>
          ${badge}
        </div>
        ${errorLine}
      </div>
    </div>`;
  }

  function updateImageSelectionUI() {
    const list = document.getElementById('imageList');
    if (list) {
      list.querySelectorAll('[data-image-check]').forEach(box => {
        const selected = Boolean(state.images.selected[box.dataset.imageCheck]);
        box.checked = selected;
        box.closest('.image-card')?.classList.toggle('selected', selected);
      });
    }
    const count = imageSelectedIds().length;
    const hint = document.getElementById('imageSelectHint');
    if (hint) hint.textContent = `已选 ${count} 个`;
    const all = document.getElementById('imageSelectAll');
    if (all) {
      const filtered = filteredImageItems();
      all.checked = filtered.length > 0 && filtered.every(item => state.images.selected[item.id]);
      all.indeterminate = count > 0 && !all.checked;
    }
    updateImageCollapsedNote();
    renderImageExportState();
  }

  function renderImageExportState() {
    const images = state.images;
    const count = imageSelectedIds().length;
    const busy = Boolean(images.exporting);
    const exportBtn = document.getElementById('imageExportBtn');
    if (exportBtn) exportBtn.disabled = busy || count === 0 || images.scanning;
    const cancelBtn = document.getElementById('imageCancelExportBtn');
    if (cancelBtn) cancelBtn.hidden = !busy;
    const scanBtn = document.getElementById('scanImageBtn');
    if (scanBtn) scanBtn.disabled = Boolean(images.scanning || busy);
    const clearBtn = document.getElementById('clearImageCacheBtn');
    if (clearBtn) clearBtn.disabled = Boolean(images.scanning || busy);
    const bar = document.getElementById('imageExportProgress');
    if (bar) {
      bar.hidden = !busy;
      bar.value = images.progress.total ? Math.round((images.progress.done / images.progress.total) * 100) : 0;
    }
    const summary = document.getElementById('imageExportSummary');
    if (summary) {
      if (busy) summary.textContent = `正在导出 ${images.progress.done} / ${images.progress.total}…`;
      else if (images.lastExport) summary.textContent = images.lastExport;
      else summary.textContent = count ? `已选 ${count} 张图像，点击右侧按钮开始导出。` : '先在上方选择要导出的图像。';
    }
  }

  function renderImageList() {
    const list = document.getElementById('imageList');
    if (!list) return;
    const images = state.images;
    const groups = groupedImageItems();
    const total = groups.reduce((sum, group) => sum + group.items.length, 0);
    const limit = Math.max(50, Number(images.limit) || 100);
    const expanded = Boolean(images.listExpanded) && total > 0;
    let rendered = 0;
    if (expanded) {
      const parts = [];
      for (const group of groups) {
        if (rendered >= limit) break;
        const shown = group.items.slice(0, limit - rendered);
        rendered += shown.length;
        if (group.showLabel) {
          parts.push(`<div class="audio-group-head"><span class="audio-group-title">${escapeHTML(group.label)}</span><span class="audio-group-count">${group.items.length} 个</span></div>`);
        }
        parts.push(`<div class="image-grid">${shown.map(imageCardHTML).join('')}</div>`);
      }
      list.innerHTML = parts.join('');
    } else {
      list.innerHTML = '';
    }
    list.hidden = !expanded;
    const emptyEl = document.getElementById('imageEmpty');
    if (emptyEl) {
      emptyEl.hidden = total > 0;
      const title = emptyEl.querySelector('.item-title');
      const desc = emptyEl.querySelector('.item-desc');
      if (title) title.textContent = images.scanned ? '没有符合条件的图像' : '还没有图像结果';
      if (desc) {
        desc.textContent = images.scanned
          ? (images.items.length ? '换个关键词试试，或切换分类方式。' : 'Roblox 缓存中没有识别到图像。可以进入游戏让缩略图与贴图先被加载，再回来扫描。')
          : '点击上方「扫描图像」，从 Roblox 缓存中识别游戏缩略图、图标与印花贴图。';
      }
    }
    const more = document.getElementById('imageLoadMoreBtn');
    if (more) {
      more.hidden = !expanded || rendered >= total;
      more.textContent = `显示更多（剩余 ${Math.max(0, total - rendered)} 个）`;
    }
    const toggle = document.getElementById('imageToggleListBtn');
    if (toggle) {
      toggle.hidden = total === 0;
      toggle.textContent = expanded ? '收起列表' : '展开列表';
      toggle.setAttribute('aria-expanded', expanded ? 'true' : 'false');
    }
    const info = document.getElementById('imageRenderInfo');
    if (info) {
      info.textContent = total
        ? `共 ${images.items.length} 张图像 · 当前列表 ${total} 张${expanded ? ` · 已显示 ${rendered} 张` : ' · 列表已折叠'}`
        : (images.scanned ? `共 ${images.items.length} 张图像` : '');
    }
    updateImageSelectionUI();
  }

  function renderImageScanSummary(scan) {
    const summary = document.getElementById('imageScanSummary');
    if (!summary) return;
    const images = state.images;
    if (!images.scanned) {
      summary.textContent = '尚未扫描图像缓存。';
      return;
    }
    const scannedFiles = scan?.scannedFiles ?? images.scannedFiles ?? 0;
    const elapsed = scan?.elapsedMs ?? images.elapsedMs ?? 0;
    const sized = images.items.filter(item => typeof item.width === 'number' && item.width > 0 && typeof item.height === 'number' && item.height > 0).length;
    summary.textContent = `共检查 ${scannedFiles} 个缓存文件，识别出 ${images.items.length} 张图像（${sized} 张已解析尺寸）· 用时 ${(elapsed / 1000).toFixed(1)} 秒。`;
  }

  function renderImageSources() {
    const list = document.getElementById('imageSourceList');
    if (!list) return;
    const sources = Array.isArray(state.images.sources) ? state.images.sources : [];
    list.hidden = !sources.length;
    list.innerHTML = sources.map(source => `<div class="m3e-list-item audio-source-item">
      <div class="item-copy">
        <div class="item-title">${escapeHTML(source.label)}</div>
        <div class="item-desc audio-source-path">${escapeHTML(source.path)}</div>
      </div>
      <div class="audio-source-meta">
        <span class="audio-badge${source.images ? ' is-ok' : ''}">${source.images} 张图像</span>
        <span class="audio-badge">${source.files} 个文件</span>
        ${source.cache ? '<span class="audio-badge">可清空</span>' : ''}
      </div>
    </div>`).join('');
  }

  function updateImageOutputHint() {
    const hint = document.getElementById('imageOutputHint');
    if (!hint) return;
    const dir = String(state.imageTools.outputDir || '').trim();
    const format = ['original', 'png', 'jpg'].includes(state.imageTools.format) ? state.imageTools.format : 'original';
    const ext = format === 'original' ? 'webp' : format;
    const base = dir || '导出目录';
    hint.textContent = `按「日期 / 尺寸」分文件夹保存：${base}\\2026-12-20\\常规图（129–512px）\\图片.${ext}`;
  }

  function syncImageControls() {
    const tools = state.imageTools;
    const formatSel = document.getElementById('selImageFormat');
    if (formatSel) formatSel.value = ['original', 'png', 'jpg'].includes(tools.format) ? tools.format : 'original';
    const outputInput = document.getElementById('imageOutputDirInput');
    if (outputInput) outputInput.value = tools.outputDir || '';
    const customInput = document.getElementById('imageCustomDirInput');
    if (customInput) customInput.value = tools.customDir || '';
    document.querySelectorAll('#imageGroupingChips m3e-button-segment').forEach(segment => {
      segment.checked = (segment.dataset.grouping || 'time') === (tools.grouping || 'time');
    });
  }

  function renderImageTools() {
    syncImageControls();
    renderImageScanSummary();
    renderImageSources();
    updateImageOutputHint();
    renderImageList();
  }

  function applyImageScan(scan) {
    const images = state.images;
    images.items = Array.isArray(scan.items) ? scan.items : [];
    images.sources = Array.isArray(scan.sources) ? scan.sources : [];
    images.scanned = true;
    images.scanning = false;
    images.exporting = false;
    images.limit = 100;
    images.search = '';
    images.listExpanded = false;
    images.selected = Object.fromEntries(images.items.map(item => [item.id, true]));
    images.results = {};
    images.progress = { done: 0, total: 0 };
    images.lastExport = '';
    images.scannedFiles = Number(scan.scannedFiles) || 0;
    images.elapsedMs = Number(scan.elapsedMs) || 0;
    images.defaultOutputDir = scan.defaultOutputDir || '';
    const searchInput = document.getElementById('imageSearchInput');
    if (searchInput) searchInput.value = '';
    if (images.defaultOutputDir && !state.imageTools.outputDir) {
      state.imageTools.outputDir = images.defaultOutputDir;
      const outputInput = document.getElementById('imageOutputDirInput');
      if (outputInput) outputInput.value = images.defaultOutputDir;
    }
    renderImageScanSummary(scan);
    renderImageSources();
    updateImageOutputHint();
    renderImageList();
  }

  async function scanImages() {
    const images = state.images;
    if (images.scanning || images.exporting) return;
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中扫描 Roblox 缓存', 'alert');
      return;
    }
    images.scanning = true;
    renderImageExportState();
    const summary = document.getElementById('imageScanSummary');
    if (summary) summary.textContent = '正在扫描 Roblox 图像缓存，请稍候…';
    try {
      const extraDirs = state.imageTools.customDir ? [state.imageTools.customDir] : [];
      const scan = await tauri.call('scan_images', { extraDirs });
      if (!scan) throw new Error('没有收到扫描结果');
      applyImageScan(scan);
      showSnackbar(`已识别 ${scan.items.length} 张图像（用时 ${((scan.elapsedMs || 0) / 1000).toFixed(1)} 秒）`);
    } catch (error) {
      showSnackbar(`扫描失败：${error?.message || error}`, 'alert');
      if (summary) summary.textContent = `扫描失败：${String(error?.message || error)}`;
    } finally {
      images.scanning = false;
      renderImageExportState();
    }
  }

  async function clearImageCache() {
    const images = state.images;
    if (images.scanning || images.exporting) return;
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中清理缓存', 'alert');
      return;
    }
    const ok = await confirmAction('清空 Roblox 缓存中的图像？只会删除 rbx-storage 与临时缓存里已识别的图像文件，不影响 Roblox 客户端安装文件与内置贴图。清理后进入游戏重新加载缩略图与贴图，再回来扫描即可只看到刚加载的图像。');
    if (!ok) return;
    images.scanning = true;
    renderImageExportState();
    const summary = document.getElementById('imageScanSummary');
    if (summary) summary.textContent = '正在清理 Roblox 图像缓存…';
    try {
      const result = await tauri.call('clear_image_cache', { extraDirs: state.imageTools.customDir ? [state.imageTools.customDir] : [] });
      if (!result) throw new Error('没有收到清理结果');
      applyImageScan(result.scan);
      const failed = Array.isArray(result.failed) ? result.failed.length : 0;
      showSnackbar(`已删除 ${result.removed} 张缓存图像，释放 ${formatAudioSize(result.freedBytes)}${failed ? `；${failed} 个删除失败` : ''}`);
    } catch (error) {
      showSnackbar(`清理缓存失败：${error?.message || error}`, 'alert');
      if (summary) summary.textContent = `清理失败：${String(error?.message || error)}`;
    } finally {
      images.scanning = false;
      renderImageExportState();
    }
  }

  function setImageSelection(id, checked) {
    if (!id) return;
    if (checked) state.images.selected[id] = true;
    else delete state.images.selected[id];
    updateImageSelectionUI();
  }

  function onImageProgress(payload) {
    const images = state.images;
    if (!images.exporting) return;
    const done = Number(payload.done) || 0;
    const total = Number(payload.total) || images.progress.total || 0;
    images.progress = { done, total };
    if (payload.id) {
      images.results[payload.id] = payload.ok
        ? { ok: true, output: payload.output || '' }
        : { ok: false, error: payload.error || '导出失败' };
    }
    const bar = document.getElementById('imageExportProgress');
    if (bar) {
      bar.hidden = false;
      bar.value = total ? Math.round((done / total) * 100) : 0;
    }
    const summary = document.getElementById('imageExportSummary');
    if (summary) summary.textContent = `正在导出 ${done} / ${total}…`;
  }

  async function exportSelectedImages() {
    const images = state.images;
    if (images.scanning || images.exporting) return;
    const ids = imageSelectedIds();
    if (!ids.length) {
      showSnackbar('请先勾选要导出的图像', 'alert');
      return;
    }
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中导出图像', 'alert');
      return;
    }
    const outputDir = String(state.imageTools.outputDir || '').trim();
    if (!outputDir) {
      showSnackbar('请先选择导出目录', 'alert');
      return;
    }
    if (ids.length > 50 && !await confirmAction(`将导出 ${ids.length} 张图像，转换为 PNG / JPG 时需要逐张处理，可能需要几分钟。继续吗？`)) return;
    images.exporting = true;
    images.progress = { done: 0, total: ids.length };
    images.lastExport = '';
    images.results = {};
    renderImageList();
    try {
      const result = await tauri.call('export_images', { ids, format: state.imageTools.format, outputDir });
      if (!result) throw new Error('没有收到导出结果');
      const failed = Array.isArray(result.failed) ? result.failed.length : 0;
      const exported = Number(result.exported) || 0;
      images.lastExport = `导出${result.cancelled ? '已取消' : '完成'}：成功 ${exported} 张${failed ? `，失败 ${failed} 张` : ''}，位置 ${result.outputDir || outputDir}`;
      showSnackbar(`已导出 ${exported} 张图像${failed ? `，${failed} 张失败` : ''}`, failed ? 'alert' : 'checkCircle');
    } catch (error) {
      images.lastExport = `导出失败：${String(error?.message || error)}`;
      showSnackbar(`导出失败：${error?.message || error}`, 'alert');
    } finally {
      images.exporting = false;
      renderImageExportState();
      renderImageList();
    }
  }

  function bindImageTools() {
    document.getElementById('scanImageBtn').addEventListener('click', () => { void scanImages(); });
    document.getElementById('clearImageCacheBtn').addEventListener('click', () => { void clearImageCache(); });

    const customInput = document.getElementById('imageCustomDirInput');
    customInput.addEventListener('input', () => {
      state.imageTools.customDir = customInput.value.trim();
      markDirty(true);
    });
    document.getElementById('imageCustomDirBtn').addEventListener('click', async () => {
      const picked = await pickAudioDirectory(state.imageTools.customDir);
      if (!picked) return;
      state.imageTools.customDir = picked;
      customInput.value = picked;
      markDirty(true);
    });

    const searchInput = document.getElementById('imageSearchInput');
    searchInput.addEventListener('input', () => {
      state.images.search = searchInput.value;
      state.images.limit = 100;
      renderImageList();
    });
    document.getElementById('imageSearchBar').addEventListener('clear', () => {
      state.images.search = '';
      searchInput.value = '';
      state.images.limit = 100;
      renderImageList();
    });

    document.querySelectorAll('#imageGroupingChips m3e-button-segment').forEach(segment => {
      segment.addEventListener('change', () => {
        if (!segment.checked) return;
        state.imageTools.grouping = segment.dataset.grouping || 'time';
        state.images.limit = 100;
        markDirty(true);
        renderImageList();
      });
    });

    document.getElementById('imageSelectAll').addEventListener('change', event => {
      const checked = Boolean(event.currentTarget.checked);
      for (const item of filteredImageItems()) {
        if (checked) state.images.selected[item.id] = true;
        else delete state.images.selected[item.id];
      }
      updateImageSelectionUI();
    });
    document.getElementById('imageClearSelectionBtn').addEventListener('click', () => {
      state.images.selected = {};
      updateImageSelectionUI();
    });
    document.getElementById('imageToggleListBtn').addEventListener('click', () => {
      state.images.listExpanded = !state.images.listExpanded;
      renderImageList();
    });
    const imageList = document.getElementById('imageList');
    imageList.addEventListener('change', event => {
      const box = event.target.closest('[data-image-check]');
      if (box) setImageSelection(box.dataset.imageCheck, box.checked);
    });
    imageList.addEventListener('click', event => {
      if (event.target.closest('input[type="checkbox"]')) return;
      const preview = event.target.closest('[data-image-preview]');
      if (preview) { openImagePreview(preview.dataset.imagePreview); return; }
      const card = event.target.closest('[data-image-row]');
      if (card) setImageSelection(card.dataset.imageRow, !state.images.selected[card.dataset.imageRow]);
    });
    imageList.addEventListener('error', event => {
      if (event.target && event.target.tagName === 'IMG') event.target.classList.add('failed');
    }, true);
    document.getElementById('imageLoadMoreBtn').addEventListener('click', () => {
      state.images.limit = Math.max(50, Number(state.images.limit) || 100) + 100;
      renderImageList();
    });

    document.getElementById('selImageFormat').addEventListener('change', event => {
      const value = event.target?.value;
      state.imageTools.format = ['original', 'png', 'jpg'].includes(value) ? value : 'original';
      updateImageOutputHint();
      markDirty(true);
    });
    const outputInput = document.getElementById('imageOutputDirInput');
    outputInput.addEventListener('input', () => {
      state.imageTools.outputDir = outputInput.value.trim();
      updateImageOutputHint();
      markDirty(true);
    });
    document.getElementById('imageOutputDirBtn').addEventListener('click', async () => {
      const picked = await pickAudioDirectory(state.imageTools.outputDir || state.images.defaultOutputDir || '');
      if (!picked) return;
      state.imageTools.outputDir = picked;
      outputInput.value = picked;
      updateImageOutputHint();
      markDirty(true);
    });

    document.getElementById('imageExportBtn').addEventListener('click', () => { void exportSelectedImages(); });
    document.getElementById('imageCancelExportBtn').addEventListener('click', () => {
      if (!state.images.exporting) return;
      void tauri.call('cancel_image_export').catch(() => {});
      const summary = document.getElementById('imageExportSummary');
      if (summary) summary.textContent = '正在取消导出…';
    });
  }

  /* ── FastFlags diagnostics ──────────────────────────────────────────── */

  function renderFlagDiagnostics() {
    const el = document.getElementById('flagDiagnostics');
    if (!el) return;
    const flags = buildFlagsJson();
    const yes = name => String(flags[name]).toLowerCase() === 'true';
    const issues = [];
    const activeRenderers = Object.entries(rendererFlags).filter(([, name]) => yes(name)).map(([label]) => label);
    if (activeRenderers.length > 1) issues.push(`同时开启了 ${activeRenderers.length} 个渲染器偏好（${activeRenderers.join(' / ')}），客户端只会采用其中一个。`);
    const activeLighting = Object.entries(lightingFlags).filter(([, name]) => yes(name)).map(([label]) => label);
    if (activeLighting.length > 1) issues.push(`同时开启了 ${activeLighting.length} 个光照阶段（${activeLighting.join(' / ')}），请只保留一个。`);
    if (yes(textureKeys[0]) !== (flags[textureKeys[1]] !== undefined)) issues.push('纹理质量覆盖开关与 DFIntTextureQualityOverride 不匹配，建议重新在引擎页选择纹理质量。');
    if (flags[textureKeys[1]] !== undefined && !/^[0-3]$/.test(String(flags[textureKeys[1]]))) issues.push('DFIntTextureQualityOverride 的值应为 0–3。');
    if (flags[msaaKey] !== undefined && !/^[124]$/.test(String(flags[msaaKey]))) issues.push('FIntDebugForceMSAASamples 只支持 1、2 或 4。');
    if (flags.FIntFRMMaxGrassDistance !== undefined && !/^\d+$/.test(String(flags.FIntFRMMaxGrassDistance))) issues.push('FIntFRMMaxGrassDistance 应为非负整数。');
    el.hidden = false;
    if (!issues.length) {
      el.className = 'status-banner is-ok';
      el.innerHTML = '<strong>FastFlags 检查通过</strong><span>未发现渲染器、光照、纹理或 MSAA 冲突。</span>';
    } else {
      el.className = 'status-banner is-warning';
      el.innerHTML = `<strong>发现 ${issues.length} 处可能冲突</strong><ul>${issues.map(issue => `<li>${escapeHTML(issue)}</li>`).join('')}</ul>`;
    }
  }

  /* ── Command palette ────────────────────────────────────────────────── */

  let paletteCommands = [];
  let paletteMatches = [];
  let paletteIndex = 0;

  function buildCommands() {
    const commands = [];
    for (const [page, title] of Object.entries(PAGE_TITLES)) {
      commands.push({
        id: `page:${page}`, group: '页面', title, desc: `跳转到「${title}」`,
        icon: PAGE_ICONS[page] || 'dashboard', run: () => switchPage(page)
      });
    }
    commands.push(
      { id: 'action:save', group: '操作', title: '保存配置', desc: '写入当前全部设置', icon: 'checkCircle', hint: 'Ctrl+S', run: () => runOperation('saveConfig', getConfig()) },
      { id: 'action:saveLaunch', group: '操作', title: '保存并启动 Roblox', desc: '保存设置后启动 Player', icon: 'play', run: () => triggerLaunch('player') },
      { id: 'action:launch', group: '操作', title: '启动 Roblox Player', desc: '使用当前配置启动', icon: 'gamepad', run: () => triggerLaunch('player') },
      { id: 'action:studio', group: '操作', title: '启动 Roblox Studio', desc: '打开 Studio', icon: 'wrench', run: () => triggerLaunch('studio') },
      { id: 'action:theme', group: '操作', title: state.theme.scheme === 'light' ? '切换到深色模式' : '切换到浅色模式', desc: '快速切换明暗', icon: state.theme.scheme === 'light' ? 'moon' : 'sun', run: () => { state.theme.scheme = state.theme.scheme === 'light' ? 'dark' : 'light'; applyTheme(); markDirty(true); } },
      { id: 'action:json', group: '操作', title: '编辑 FastFlags JSON', desc: '打开 JSON 编辑器', icon: 'code', run: openJsonModal },
      { id: 'action:update', group: '操作', title: '检查 Player 更新', desc: `当前渠道：${state.deployment.channel}`, icon: 'cloud', run: () => runOperation('checkUpdate', state.deployment.channel) },
      { id: 'action:versions', group: '操作', title: '选择启动器版本', desc: '升级、降级或重新安装 VStarstrap', icon: 'download', run: openAppVersions }
    );
    for (const profile of BUILTIN_PROFILES) {
      commands.push({ id: `builtin:${profile.id}`, group: '场景', title: `应用内置场景：${profile.title}`, desc: '引擎、集成与录制策略', icon: 'layers', run: () => applyBuiltinProfile(profile.id) });
    }
    for (const profile of state.profiles) {
      commands.push({ id: `profile:${profile.id}`, group: '档案', title: `应用档案：${profile.name}`, desc: profileSummary(profile), icon: 'bookmark', run: () => applyProfileById(profile.id) });
    }
    return commands;
  }

  function renderCommandList(query) {
    const list = document.getElementById('commandList');
    if (!list) return;
    const needle = String(query || '').trim().toLowerCase();
    paletteMatches = paletteCommands.filter(command => !needle || `${command.title} ${command.desc || ''} ${command.group}`.toLowerCase().includes(needle));
    if (!paletteMatches.length) {
      paletteIndex = -1;
      list.innerHTML = '<div class="command-empty">没有匹配的命令</div>';
      return;
    }
    if (paletteIndex < 0 || paletteIndex >= paletteMatches.length) paletteIndex = 0;
    list.innerHTML = paletteMatches.map((command, index) => `<button type="button" class="command-item${index === paletteIndex ? ' active' : ''}" role="option" aria-selected="${index === paletteIndex}" data-command-index="${index}">
      <span class="command-ico"><span class="ico sm" data-ico="${command.icon || 'command'}"></span></span>
      <span class="command-copy">
        <span class="command-title">${escapeHTML(command.title)}</span>
        ${command.desc ? `<span class="command-desc">${escapeHTML(command.desc)}</span>` : ''}
      </span>
      ${command.hint ? `<span class="command-hint">${escapeHTML(command.hint)}</span>` : ''}
    </button>`).join('');
    hydrateIcons(list);
  }

  function runPaletteCommand(index) {
    const command = paletteMatches[index];
    if (!command) return;
    const dialog = document.getElementById('commandPalette');
    if (dialog.open) dialog.close();
    try {
      const result = command.run();
      if (result && typeof result.catch === 'function') result.catch(error => showSnackbar(String(error?.message || error), 'alert'));
    } catch (error) {
      showSnackbar(String(error?.message || error), 'alert');
    }
  }

  function openCommandPalette() {
    const dialog = document.getElementById('commandPalette');
    if (!dialog || dialog.open || splash.active) return;
    paletteCommands = buildCommands();
    paletteIndex = 0;
    const input = document.getElementById('commandInput');
    input.value = '';
    renderCommandList('');
    dialog.showModal();
    requestAnimationFrame(() => input.focus());
  }

  function bindCommandPalette() {
    const dialog = document.getElementById('commandPalette');
    const input = document.getElementById('commandInput');
    const list = document.getElementById('commandList');
    document.getElementById('commandPaletteBtn').addEventListener('click', openCommandPalette);
    input.addEventListener('input', () => {
      paletteIndex = 0;
      renderCommandList(input.value);
    });
    input.addEventListener('keydown', event => {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        event.preventDefault();
        if (!paletteMatches.length) return;
        paletteIndex = (paletteIndex + (event.key === 'ArrowDown' ? 1 : -1) + paletteMatches.length) % paletteMatches.length;
        renderCommandList(input.value);
        list.querySelector('.command-item.active')?.scrollIntoView({ block: 'nearest' });
      } else if (event.key === 'Enter') {
        event.preventDefault();
        runPaletteCommand(paletteIndex);
      }
    });
    list.addEventListener('click', event => {
      const item = event.target.closest('[data-command-index]');
      if (item) runPaletteCommand(Number(item.dataset.commandIndex));
    });
    list.addEventListener('mouseover', event => {
      const item = event.target.closest('[data-command-index]');
      if (!item) return;
      const index = Number(item.dataset.commandIndex);
      if (index !== paletteIndex) {
        paletteIndex = index;
        renderCommandList(input.value);
      }
    });
    if (!('closedBy' in HTMLDialogElement.prototype)) {
      const outside = event => {
        const rect = dialog.getBoundingClientRect();
        return event.target === dialog && (event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom);
      };
      let pressedOutside = false;
      dialog.addEventListener('pointerdown', event => { pressedOutside = outside(event); });
      dialog.addEventListener('pointerup', event => { if (pressedOutside && outside(event)) dialog.close(); });
    }
  }

  function parsePlaceInput(raw) {
    const trimmed = String(raw || '').trim();
    if (!trimmed) return null;
    if (/^[1-9][0-9]{0,19}$/.test(trimmed)) return { id: trimmed, label: `Place ${trimmed}` };
    const urlMatch = trimmed.match(/roblox\.com\/(?:[a-z]{2}\/)?games\/([1-9][0-9]{0,19})(?:\/([^/?#]+))?/i);
    if (urlMatch) {
      const id = urlMatch[1];
      const slug = urlMatch[2] ? decodeURIComponent(urlMatch[2]).replace(/-/g, ' ') : `Place ${id}`;
      return { id, label: slug.slice(0, 32) };
    }
    const placeParam = trimmed.match(/placeId=([1-9][0-9]{0,19})/i);
    if (placeParam) return { id: placeParam[1], label: `Place ${placeParam[1]}` };
    return null;
  }

  function savePinnedPlaces() {
    try { localStorage.setItem('vstarstrap_pinned_places_v1', JSON.stringify(state.pinnedPlaces)); } catch (_) {}
  }

  function renderPinnedPlaces() {
    const row = document.getElementById('pinnedPlacesRow');
    if (!row) return;
    if (!state.pinnedPlaces.length) {
      row.innerHTML = '';
      return;
    }
    row.innerHTML = state.pinnedPlaces.map(p => `
      <span class="pinned-chip">
        <button class="pinned-chip-launch" type="button" data-pin-launch="${escapeHTML(p.id)}">
          <span class="ico sm">${svgIcon('gamepad')}</span>
          <span>${escapeHTML(p.label)}</span>
        </button>
        <button class="pinned-chip-remove" type="button" data-pin-remove="${escapeHTML(p.id)}" aria-label="移除收藏">
          <span class="ico sm">${svgIcon('close')}</span>
        </button>
      </span>
    `).join('');
    row.querySelectorAll('[data-pin-launch]').forEach(btn => {
      btn.addEventListener('click', () => triggerLaunch('player', { gameId: btn.dataset.pinLaunch }));
    });
    row.querySelectorAll('[data-pin-remove]').forEach(btn => {
      btn.addEventListener('click', () => {
        state.pinnedPlaces = state.pinnedPlaces.filter(p => p.id !== btn.dataset.pinRemove);
        savePinnedPlaces();
        renderPinnedPlaces();
      });
    });
  }

  function clearUpdateInfo() {
    if (state.lastUpdateInfo?.message === document.getElementById('snackbarText').textContent) {
      document.getElementById('snackbar').classList.remove('show');
    }
    state.lastUpdateInfo = null;
  }

  function selectedInstallation() {
    const installations = clientStatus.installations ?? state.capabilities?.installations;
    return installations?.[state.deployment.channel];
  }

  function renderDeploymentStatus() {
    const channel = state.deployment.channel;
    const desc = document.getElementById('channelDescText');
    if (desc) desc.textContent = CHANNEL_DESCRIPTIONS[channel] || 'Roblox 客户端部署分支';

    const pill = document.getElementById('installStatusPill');
    const heroBadge = document.getElementById('heroInstallBadge');
    const heroChannel = document.getElementById('heroChannelBadge');
    if (heroChannel) heroChannel.textContent = `${channel} 分支`;

    const installation = selectedInstallation();
    const status = { installed: 'Player 已安装', missing: 'Player 未安装', damaged: 'Player 文件损坏' };
    const player = status[installation?.player] || (isTauri ? '正在检测客户端' : '网页预览模式');
    const studio = installation?.studio === 'installed' ? ' · Studio 已安装' :
      installation?.studio === 'damaged' ? ' · Studio 待修复' : '';
    if (pill) pill.textContent = player;
    if (heroBadge) heroBadge.textContent = player + studio;

    const updateLine = document.getElementById('updateStatusLine');
    const last = state.lastUpdateInfo?.channel === channel ? state.lastUpdateInfo.message : null;
    if (updateLine) updateLine.textContent = last || (installation?.player === 'damaged'
      ? '检查更新时会自动修复客户端并验证数字签名。'
      : '检查后自动安装或更新，不会启动游戏。');
  }

  function validateDiscordAppIdUI() {
    const input = document.getElementById('discordAppId');
    const hint = document.getElementById('discordAppIdHint');
    if (!input || !hint) return;
    const val = input.value.trim();
    input.required = state.integrations.discordRpc;
    const valid = /^[1-9][0-9]{15,19}$/.test(val) && BigInt(val) <= 18446744073709551615n;
    const invalid = val ? !valid : input.required;
    input.setAttribute('aria-invalid', String(invalid));
    hint.classList.toggle('is-error', invalid);
    hint.classList.toggle('is-ok', valid);
    if (!val) {
      hint.textContent = input.required
        ? '已开启 Discord Rich Presence，请填写 16–20 位纯数字 Application ID。'
        : '填写自己应用的 16–20 位纯数字 ID，不需要令牌或密钥。';
    } else {
      hint.textContent = valid
        ? 'ID 格式有效。若 Discord 仍显示原应用名，请使用专门为启动器创建的应用 ID。'
        : '请输入有效的 16–20 位 Discord 应用 ID，不能以 0 开头。';
    }
  }

  function renderJoinStatus() {
    const enabled = state.integrations.discordJoin && state.integrations.discordRpc && state.integrations.activityTracking;
    document.getElementById('discordJoinStatus').hidden = !enabled;
    if (!enabled) joinStatus = null;
    const status = joinStatus?.status;
    const messages = {
      restricted: '已识别为私人或预留服务器，不分享加入链接。',
      offline: 'Discord 未连接，仍可手动复制当前服务器链接。',
      pending: '已获取加入链接，等待 Discord 接收活动。',
      accepted: 'Discord 已接收带加入链接的活动。请让好友在你的完整资料卡中查看。',
      rejected: 'Discord 未接受加入按钮，可手动复制当前服务器链接。'
    };
    document.getElementById('discordJoinMessage').textContent = messages[status] ||
      (document.getElementById('discordAppId').getAttribute('aria-invalid') === 'true'
        ? '请先填写有效的 Discord Application ID。' : '等待加入公开服务器');
    document.getElementById('copyJoinLinkBtn').hidden = !enabled || !joinStatus?.url;
  }

  function updateKPIs() {
    document.getElementById('kpiFps').textContent = state.engine.fps === FPS_UNLIMITED ? '无限制' : state.engine.fps === 0 ? '默认' : String(state.engine.fps);
    document.getElementById('kpiRenderer').textContent = state.engine.renderer === 'Automatic' ? '自动渲染' : state.engine.renderer;
    document.getElementById('heroSubLine').textContent = `${state.deployment.channel} 渠道 · ${state.engine.fps === FPS_UNLIMITED ? '无限制' : state.engine.fps === 0 ? '默认帧率' : state.engine.fps + ' FPS'} · ${state.engine.renderer === 'Automatic' ? '自动渲染' : state.engine.renderer}`;
    document.getElementById('kpiFlags').textContent = String(state.fastFlags.length);
    document.getElementById('badgeFlags').textContent = String(state.fastFlags.length);

    const allowedSet = new Set(state.playerAllowedFlags || []);
    const allowedCount = state.fastFlags.filter(f => allowedSet.has(f.name)).length;
    document.getElementById('kpiFlagsSub').textContent = state.fastFlags.length
      ? `${allowedCount} 项在允许列表内`
      : '已配置项';

    const enabledMods = state.mods.filter(m => m.enabled).length;
    document.getElementById('kpiMods').textContent = String(enabledMods);
    document.getElementById('badgeMods').textContent = String(enabledMods);
    const font = document.getElementById('kpiFont');
    font.textContent = font.title = fontLabel(state);

    document.getElementById('badgeIntegrations').textContent = String(Object.values(state.integrations).filter(v => v === true).length);

    const selectedCache = state.cacheItems.reduce((s, c) => s + (c.selected ? Number(c.sizeMB ?? c.sizeMb ?? 0) : 0), 0);
    const totalCache = state.cacheItems.reduce((s, c) => s + Number(c.sizeMB ?? c.sizeMb ?? 0), 0);
    document.getElementById('kpiCache').textContent = String(Number(totalCache.toFixed(1)));
    document.getElementById('cacheTotalText').textContent = `${Number(selectedCache.toFixed(1))} MB`;

    if (state.desktopReady !== false) {
      const clientLabel = clientStatus.studioRunning ? 'Studio 运行中' : clientStatus.playerRunning ? 'Player 运行中' : '';
      const status = activityLabel || clientLabel || (updatingPlayer ? '更新中' : launching ? '启动中' : isTauri ? (state.desktopReady ? '就绪' : '正在连接') : '网页预览');
      const pill = document.getElementById('topChannelText');
      pill.textContent = `${state.deployment.channel} · ${status}`;
      pill.title = pill.textContent;
      document.getElementById('heroTitle').textContent = updatingPlayer ? updateLabel : launching ? '正在启动' : activityLabel ? '正在游玩' : clientStatus.studioRunning ? 'Roblox Studio 运行中' : clientStatus.playerRunning ? 'Roblox 正在运行' : state.desktopReady ? 'VStarstrap. 已就绪' : 'VStarstrap.';
    }
    document.querySelector('#splashPreviewBox .launch-sub').textContent = `更新渠道 · ${state.deployment.channel}`;
    renderDeploymentStatus();
  }

  // Only fetch visible history rows. A title/region update can rebuild the list
  // while a request is pending, so share it by place ID, never by row index.
  const recentIcons = new Map();
  function makeGameIconObserver() {
    const observer = new IntersectionObserver(entries => {
      for (const { target, isIntersecting } of entries) {
        if (!isIntersecting || !target.isConnected) continue;
        observer.unobserve(target);
        const placeId = target.dataset.place;
        if (!recentIcons.has(placeId)) {
          recentIcons.set(placeId, invoke('recent_game_icon', { placeId }).catch(() => null));
        }
        const request = recentIcons.get(placeId);
        request.then(src => {
          if (!target.isConnected || recentIcons.get(placeId) !== request) return;
          if (!src?.startsWith('data:image/png;base64,')) {
            recentIcons.delete(placeId);
            return;
          }
          const img = new Image(48, 48);
          img.alt = '';
          img.draggable = false;
          img.decoding = 'async';
          img.onload = () => target.replaceChildren(img);
          img.onerror = () => { if (recentIcons.get(placeId) === request) recentIcons.delete(placeId); };
          img.src = src;
        });
      }
    });
    return observer;
  }
  function observeGameIcons(observer, root) {
    if (!isTauri || !observer || !root) return;
    root.querySelectorAll('.game-avatar').forEach(avatar => {
      if (/^[1-9]\d{0,19}$/.test(avatar.dataset.place)) observer.observe(avatar);
    });
  }
  const recentIconObserver = isTauri && makeGameIconObserver();
  const historyIconObserver = isTauri && makeGameIconObserver();

  function renderRecentGames() {
    const el = document.getElementById('recentGamesList');
    if (isTauri) recentIconObserver.disconnect();
    const places = new Set(state.recentGames.map(g => String(g.id)));
    for (const id of recentIcons.keys()) if (!places.has(id)) recentIcons.delete(id);
    if (!state.recentGames.length) {
      el.innerHTML = `<div class="empty-block"><div class="item-title">暂无游玩记录</div><div class="item-desc">在「集成」中开启活动追踪后，新加入的体验会自动记录在这里，随时一键重进。</div></div>`;
      return;
    }
    el.innerHTML = state.recentGames.map(g => `
      <div class="m3e-list-item">
        <div style="display: flex; align-items: center; gap: 16px; min-width: 0;">
          <div class="game-avatar" aria-hidden="true" data-place="${escapeHTML(g.id || '')}"><span class="ico">${svgIcon('gamepad')}</span></div>
          <div class="item-copy">
            <div class="item-title">${escapeHTML(g.title)}</div>
            <div class="item-desc">${escapeHTML([g.region, Number.isNaN(Date.parse(g.time)) ? g.time : new Date(g.time).toLocaleString()].filter(Boolean).join(' · '))}</div>
          </div>
        </div>
        <m3e-button variant="tonal" data-join-game="${escapeHTML(g.id || g.title)}" aria-label="加入 ${escapeHTML(g.title)}">加入</m3e-button>
      </div>
    `).join('');
    observeGameIcons(recentIconObserver, el);
    el.querySelectorAll('[data-join-game]').forEach(btn => {
      btn.addEventListener('click', () => triggerLaunch('player', { gameId: btn.dataset.joinGame }));
    });
  }

  // ---- Roblox account (quick login code) & friends entry ----
  let accountStatus = { loggedIn: false, profile: null, accounts: [] };
  let accountLogin = { code: '', qr: '', expiresAt: 0, status: 'idle', timer: null, requesting: false, adding: false };

  function accountProfile() {
    return accountStatus.profile || null;
  }

  function renderAccountChip() {
    const chip = document.getElementById('accountChip');
    const avatar = document.getElementById('accountAvatar');
    const name = document.getElementById('accountName');
    if (!chip) return;
    const profile = accountProfile();
    if (!profile) {
      chip.hidden = true;
      return;
    }
    chip.hidden = false;
    if (avatar) {
      avatar.src = profile.avatarUrl || '';
      avatar.hidden = !profile.avatarUrl;
    }
    if (name) name.textContent = profile.displayName || profile.name || '已登录';
  }

  function renderAccountDialog() {
    const profile = accountProfile();
    const loginView = document.getElementById('accountLoginView');
    const profileView = document.getElementById('accountProfileView');
    if (!loginView || !profileView) return;
    const showLogin = !profile || accountLogin.adding || Boolean(accountLogin.code);
    loginView.hidden = !showLogin;
    profileView.hidden = showLogin;
    const title = document.getElementById('accountDialogTitle');
    if (title) title.textContent = profile && !showLogin ? 'Roblox 账号' : (profile ? '登录其他 Roblox 账号' : '登录 Roblox 账号');
    if (profile) {
      const avatar = document.getElementById('accountProfileAvatar');
      if (avatar) {
        avatar.src = profile.avatarUrl || '';
        avatar.hidden = !profile.avatarUrl;
      }
      const display = document.getElementById('accountProfileDisplayName');
      if (display) display.textContent = profile.displayName || profile.name || 'Roblox 用户';
      const name = document.getElementById('accountProfileName');
      if (name) name.textContent = profile.name ? `@${profile.name}` : '';
    }
    const accounts = Array.isArray(accountStatus.accounts) ? accountStatus.accounts : [];
    const switcher = document.getElementById('accountSwitcher');
    if (switcher) switcher.hidden = accounts.length <= 1;
    const accountsList = document.getElementById('accountAccountsList');
    if (accountsList) {
      accountsList.innerHTML = accounts.map(account => {
        const name = account.displayName || account.name || 'Roblox 用户';
        const username = account.name && account.name !== name ? `@${account.name}` : '';
        const initial = name.trim().charAt(0).toUpperCase() || '?';
        const avatar = account.avatarUrl
          ? `<img class="account-row-avatar" src="${escapeHTML(account.avatarUrl)}" alt="" width="36" height="36" loading="lazy" />`
          : `<span class="account-row-avatar account-row-fallback" aria-hidden="true">${escapeHTML(initial)}</span>`;
        return `
        <div class="account-row${account.active ? ' is-active' : ''}" data-account-id="${Number(account.userId)}">
          ${avatar}
          <div class="account-row-copy">
            <strong>${escapeHTML(name)}</strong>
            <span>${escapeHTML(username)}${account.active ? ' · 当前账号' : ''}</span>
          </div>
          ${account.active ? '' : `<button type="button" class="account-row-switch" data-account-switch="${Number(account.userId)}">切换</button>`}
          <button type="button" class="account-row-remove" data-account-remove="${Number(account.userId)}" aria-label="移除 ${escapeHTML(name)}" title="移除账号"><span class="ico sm">${svgIcon('trash')}</span></button>
        </div>`;
      }).join('');
    }
    const panel = document.getElementById('accountLoginPanel');
    if (panel) panel.hidden = !accountLogin.code;
    const startBtn = document.getElementById('accountStartLoginBtn');
    if (startBtn) startBtn.disabled = Boolean(accountLogin.requesting);
  }

  function stopAccountLoginTimer() {
    if (accountLogin.timer) {
      clearInterval(accountLogin.timer);
      accountLogin.timer = null;
    }
  }

  function resetAccountLogin() {
    stopAccountLoginTimer();
    accountLogin = { code: '', qr: '', expiresAt: 0, status: 'idle', timer: null, requesting: false, adding: false };
  }

  function showAccountLoginCode(data) {
    const codeEl = document.getElementById('accountLoginCode');
    const qrEl = document.getElementById('accountLoginQr');
    const statusEl = document.getElementById('accountLoginStatus');
    if (codeEl) codeEl.textContent = data.code || '------';
    if (qrEl) {
      qrEl.src = data.qr || '';
      qrEl.hidden = !data.qr;
    }
    if (statusEl) statusEl.textContent = '等待确认… 在 Roblox 网站输入此码，或用手机扫描二维码。';
    accountLogin.code = data.code || '';
    accountLogin.expiresAt = Date.now() + Math.max(0, Number(data.expiresInSecs) || 0) * 1000;
  }

  async function refreshAccount(silent = false) {
    if (!isTauri) {
      renderAccountChip();
      renderAccountDialog();
      return accountStatus;
    }
    try {
      const status = await invoke('account_status');
      accountStatus = { loggedIn: Boolean(status?.loggedIn), profile: status?.profile || null, accounts: Array.isArray(status?.accounts) ? status.accounts : [] };
    } catch (error) {
      if (!silent) showSnackbar(`读取账号状态失败：${error?.message || error}`, 'alert');
    }
    renderAccountChip();
    renderAccountDialog();
    return accountStatus;
  }

  async function openAccountDialog() {
    resetAccountLogin();
    renderAccountDialog();
    const dialog = document.getElementById('accountDialog');
    if (dialog && !dialog.open) dialog.showModal();
    await refreshAccount(true);
  }

  async function startAccountLogin() {
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中登录 Roblox 账号', 'alert');
      return;
    }
    if (accountLogin.requesting) return;
    accountLogin.requesting = true;
    renderAccountDialog();
    try {
      const data = await invoke('account_login_start');
      accountLogin.requesting = false;
      showAccountLoginCode(data || {});
      renderAccountDialog();
      stopAccountLoginTimer();
      accountLogin.timer = setInterval(() => { void pollAccountLogin(); }, 2000);
    } catch (error) {
      accountLogin.requesting = false;
      accountLogin.adding = false;
      renderAccountDialog();
      showSnackbar(`获取登录码失败：${error?.message || error}`, 'alert');
    }
  }

  async function pollAccountLogin() {
    if (!accountLogin.code) return;
    try {
      const result = await invoke('account_login_poll');
      const status = result?.status || 'pending';
      const statusEl = document.getElementById('accountLoginStatus');
      if (status === 'validated') {
        stopAccountLoginTimer();
        resetAccountLogin();
        await refreshAccount(true);
        showSnackbar(`已登录 ${accountStatus.profile?.displayName || accountStatus.profile?.name || 'Roblox 账号'}`);
        return;
      }
      if (status === 'expired' || status === 'cancelled') {
        stopAccountLoginTimer();
        resetAccountLogin();
        renderAccountDialog();
        showSnackbar(status === 'expired' ? '登录码已过期，请重新获取' : '已取消登录', 'alert');
        return;
      }
      if (statusEl) {
        statusEl.textContent = status === 'userLinked'
          ? '已扫码，请在 Roblox 中确认登录…'
          : '等待确认… 在 Roblox 网站输入此码，或用手机扫描二维码。';
      }
    } catch (error) {
      const statusEl = document.getElementById('accountLoginStatus');
      if (statusEl) statusEl.textContent = `等待确认…（${error?.message || error}）`;
    }
  }

  async function cancelAccountLogin() {
    stopAccountLoginTimer();
    if (accountLogin.code) {
      try { await invoke('account_login_cancel'); } catch (_) {}
    }
    resetAccountLogin();
    renderAccountDialog();
  }

  async function logoutAccount() {
    if (!(await confirmAction('退出当前 Roblox 账号？该账号会从本机移除，好友列表、头像与名称将不再显示，直到重新登录。'))) return;
    stopAccountLoginTimer();
    resetAccountLogin();
    try {
      await invoke('account_logout');
    } catch (error) {
      showSnackbar(`退出登录失败：${error?.message || error}`, 'alert');
      return;
    }
    await refreshAccount(true);
    showSnackbar('已退出当前 Roblox 账号');
  }

  async function switchAccount(userId) {
    try {
      const status = await invoke('account_switch', { userId: Number(userId) });
      accountStatus = { loggedIn: Boolean(status?.loggedIn), profile: status?.profile || null, accounts: Array.isArray(status?.accounts) ? status.accounts : [] };
      renderAccountChip();
      renderAccountDialog();
      showSnackbar(`已切换到 ${accountStatus.profile?.displayName || accountStatus.profile?.name || 'Roblox 账号'}`);
    } catch (error) {
      showSnackbar(`切换账号失败：${error?.message || error}`, 'alert');
    }
  }

  async function removeAccount(userId) {
    const account = (accountStatus.accounts || []).find(item => Number(item.userId) === Number(userId));
    const name = account?.displayName || account?.name || '该账号';
    if (!(await confirmAction(`从本机移除账号「${name}」？其登录凭据与好友缓存会一并删除，可随时重新登录。`))) return;
    try {
      const status = await invoke('account_remove', { userId: Number(userId) });
      accountStatus = { loggedIn: Boolean(status?.loggedIn), profile: status?.profile || null, accounts: Array.isArray(status?.accounts) ? status.accounts : [] };
      renderAccountChip();
      renderAccountDialog();
      showSnackbar('已移除账号');
    } catch (error) {
      showSnackbar(`移除账号失败：${error?.message || error}`, 'alert');
    }
  }

  function openAddAccount() {
    resetAccountLogin();
    accountLogin.adding = true;
    renderAccountDialog();
    void startAccountLogin();
  }

  async function openFriendsWindow() {
    if (!isTauri) {
      showSnackbar('请在 VStarstrap 桌面版中打开好友列表', 'alert');
      return;
    }
    let status = accountStatus;
    if (!status.loggedIn) status = await refreshAccount(true);
    if (!status.loggedIn) {
      showSnackbar('请先登录 Roblox 账号，再查看好友列表', 'alert');
      void openAccountDialog();
      return;
    }
    try {
      await invoke('open_friends_window');
    } catch (error) {
      showSnackbar(`打开好友列表失败：${error?.message || error}`, 'alert');
    }
  }

  function bindAccount() {
    document.getElementById('friendsBtn')?.addEventListener('click', () => { void openFriendsWindow(); });
    document.getElementById('accountChip')?.addEventListener('click', () => { void openAccountDialog(); });
    document.getElementById('accountStartLoginBtn')?.addEventListener('click', () => { void startAccountLogin(); });
    document.getElementById('accountCancelLoginBtn')?.addEventListener('click', () => { void cancelAccountLogin(); });
    document.getElementById('accountLogoutBtn')?.addEventListener('click', () => { void logoutAccount(); });
    document.getElementById('accountOpenFriendsBtn')?.addEventListener('click', () => { void openFriendsWindow(); });
    document.getElementById('accountAddBtn')?.addEventListener('click', () => openAddAccount());
    document.getElementById('accountAccountsList')?.addEventListener('click', event => {
      const switchBtn = event.target.closest?.('[data-account-switch]');
      if (switchBtn) { void switchAccount(switchBtn.dataset.accountSwitch); return; }
      const removeBtn = event.target.closest?.('[data-account-remove]');
      if (removeBtn) void removeAccount(removeBtn.dataset.accountRemove);
    });
    document.getElementById('accountDialog')?.addEventListener('close', () => {
      if (accountLogin.code || accountLogin.timer || accountLogin.adding) void cancelAccountLogin();
    });
  }

  // ---- Game history & statistics ----
  const STATS_PAGE = 8;
  const HISTORY_PAGE = 12;
  let statsExpanded = false;
  let historyLimit = HISTORY_PAGE;
  let gameDetailKey = '';
  let gameDetailScene = '*';
  let perfSessionKey = '';

  function perfSessionKeyOf(entry) {
    return `${entry?.id || ''}|${entry?.started || ''}`;
  }

  function perfChartSVG(perf) {
    const series = (Array.isArray(perf?.series) ? perf.series : []).filter(point => point && Number.isFinite(Number(point.t)));
    if (!series.length) return '';
    const W = 640;
    const H = 220;
    const padL = 44;
    const padR = 16;
    const padT = 14;
    const padB = 30;
    const maxT = Math.max(1, Number(series[series.length - 1].t) || 1);
    const fpsValues = series.map(point => (point.fps == null ? null : Number(point.fps)));
    const pingValues = series.map(point => (point.ping == null ? null : Number(point.ping)));
    const fpsNums = fpsValues.filter(value => value != null);
    const pingNums = pingValues.filter(value => value != null);
    const fpsMax = Math.max(...fpsNums, 1) * 1.15;
    const pingMax = Math.max(...pingNums, 1) * 1.15;
    const xOf = t => padL + (Math.max(0, Math.min(maxT, t)) / maxT) * (W - padL - padR);
    const yFps = value => H - padB - (Math.max(0, Math.min(fpsMax, value)) / fpsMax) * (H - padT - padB);
    const yPing = value => H - padB - (Math.max(0, Math.min(pingMax, value)) / pingMax) * (H - padT - padB);
    const fmtT = seconds => (seconds >= 60 ? `${Math.floor(seconds / 60)}:${String(Math.round(seconds % 60)).padStart(2, '0')}` : `${Math.round(seconds)}s`);
    const pathFor = (values, scale) => {
      let d = '';
      let pen = false;
      series.forEach((point, index) => {
        const value = values[index];
        if (value == null) { pen = false; return; }
        d += `${pen ? 'L' : 'M'}${xOf(Number(point.t)).toFixed(1)} ${scale(value).toFixed(1)} `;
        pen = true;
      });
      return d.trim();
    };
    const grid = [0, 1, 2, 3].map(step => {
      const value = (fpsMax * step) / 3;
      const y = yFps(value);
      return `<line class="perf-grid" x1="${padL}" y1="${y.toFixed(1)}" x2="${W - padR}" y2="${y.toFixed(1)}" />
        <text class="perf-axis" x="${padL - 8}" y="${(y + 3).toFixed(1)}" text-anchor="end">${Math.round(value)}</text>`;
    }).join('');
    const xTicks = [0, maxT / 2, maxT].map(t => {
      const x = xOf(t);
      return `<line class="perf-grid" x1="${x.toFixed(1)}" y1="${padT}" x2="${x.toFixed(1)}" y2="${H - padB}" />
        <text class="perf-axis" x="${x.toFixed(1)}" y="${H - 10}" text-anchor="middle">${fmtT(t)}</text>`;
    }).join('');
    const fpsPath = pathFor(fpsValues, yFps);
    const pingPath = pingNums.length ? pathFor(pingValues, yPing) : '';
    const hits = series.map((point, index) => {
      const t = Number(point.t) || 0;
      const x = xOf(t);
      const prev = index > 0 ? xOf(Number(series[index - 1].t) || 0) : x - 12;
      const next = index < series.length - 1 ? xOf(Number(series[index + 1].t) || 0) : x + 12;
      const width = Math.max(5, Math.min(28, next - prev));
      const rows = [fmtT(t)];
      if (fpsValues[index] != null) rows.push(`FPS  ${Math.round(fpsValues[index])}`);
      if (pingValues[index] != null) rows.push(`Ping  ${Math.round(pingValues[index])} ms`);
      const tip = rows.join('\n');
      return `<rect class="chart-hit" x="${(x - width / 2).toFixed(1)}" y="${padT}" width="${width.toFixed(1)}" height="${H - padT - padB}" data-tip="${escapeHTML(tip)}"><title>${escapeHTML(tip)}</title></rect>`;
    }).join('');
    return `
      <text class="perf-axis perf-axis-title" x="${padL}" y="10">FPS（左轴）${pingNums.length ? ' · Ping ms（右轴）' : ''}</text>
      ${grid}${xTicks}
      ${fpsPath ? `<path class="perf-line perf-line-fps" d="${fpsPath}" />` : ''}
      ${pingPath ? `<path class="perf-line perf-line-ping" d="${pingPath}" />` : ''}
      ${hits}`;
  }

  // Hover tooltip for every chart point: the invisible hit columns are rendered
  // by the chart helpers, this binds the floating label to the chart's parent.
  function bindChartTooltips(root) {
    if (!root) return;
    const svgs = root.matches?.('svg.perf-chart') ? [root] : [...root.querySelectorAll('svg.perf-chart')];
    for (const svg of svgs) {
      if (svg.dataset.tooltips === 'on') continue;
      const hits = svg.querySelectorAll('.chart-hit');
      if (!hits.length) continue;
      const host = svg.parentElement;
      if (!host) continue;
      svg.dataset.tooltips = 'on';
      if (getComputedStyle(host).position === 'static') host.style.position = 'relative';
      const tip = document.createElement('div');
      tip.className = 'chart-tip';
      tip.hidden = true;
      host.appendChild(tip);
      const move = event => {
        const hit = event.target.closest?.('.chart-hit');
        if (!hit || !svg.contains(hit)) { tip.hidden = true; return; }
        const rect = host.getBoundingClientRect();
        tip.textContent = hit.dataset.tip || '';
        tip.hidden = false;
        const x = event.clientX - rect.left;
        const y = event.clientY - rect.top;
        const tw = tip.offsetWidth;
        const th = tip.offsetHeight;
        let left = x + 14;
        if (left + tw > rect.width - 4) left = x - tw - 14;
        let top = y - th - 12;
        if (top < 4) top = y + 16;
        tip.style.left = `${Math.max(4, Math.min(Math.max(4, rect.width - tw - 4), left))}px`;
        tip.style.top = `${Math.max(4, top)}px`;
      };
      const hide = () => { tip.hidden = true; };
      svg.addEventListener('pointermove', move);
      svg.addEventListener('pointerdown', move);
      svg.addEventListener('pointerleave', hide);
    }
  }

  function buildPerfAdvice(entry) {
    const perf = entry?.performance || {};
    const avg = Number(perf.avgFps) || 0;
    const min = Number(perf.minFps) || 0;
    const low = Number(perf.lowFps) || 0;
    const ping = Number(perf.avgPing) || 0;
    const cap = Number(state.engine?.fps) === FPS_UNLIMITED ? 0 : Number(state.engine?.fps) || 0;
    const notes = [];
    if (avg > 0) {
      if (cap > 0 && avg < cap * 0.8) {
        notes.push(`平均帧 ${Math.round(avg)} FPS 明显低于帧率上限 ${cap} FPS。建议在「引擎」页应用「低配流畅」或「高帧竞技」预设，或在 FastFlags 中降低纹理质量（2–3）、关闭阴影与草地细节。`);
      } else if (avg < 40) {
        notes.push(`平均帧只有 ${Math.round(avg)} FPS，画面可能明显卡顿。建议应用「低配流畅」预设，并在 FastFlags 中降低纹理质量或关闭阴影与草地。`);
      } else if (low > 0 && low < avg * 0.6) {
        notes.push(`1% Low 帧 ${Math.round(low)} FPS 只有平均帧的 ${Math.round((low / avg) * 100)}%，存在明显掉帧。建议关闭「未来光照」、降低 MSAA，或使用「高帧竞技」预设保持稳定。`);
      } else {
        notes.push(`帧率表现稳定（平均 ${Math.round(avg)} FPS，1% Low ${Math.round(low)} FPS），与当前引擎设置匹配。`);
      }
      if (min > 0 && min < avg * 0.45) notes.push(`最低帧曾降到 ${Math.round(min)} FPS，加载新场景或特效爆发时可能有瞬时卡顿。`);
      if (ping >= 150) notes.push(`平均 Ping ${Math.round(ping)} ms 偏高，可尝试选择延迟更低的服务器或检查网络。`);
    } else {
      notes.push('本次会话没有采集到足够的帧率样本，无法给出优化建议。');
    }
    return notes;
  }

  function renderPerfReport() {
    const titleEl = document.getElementById('perfTitle');
    const subEl = document.getElementById('perfSubtitle');
    const statsEl = document.getElementById('perfStats');
    const chartWrap = document.getElementById('perfChartWrap');
    const chartEl = document.getElementById('perfChart');
    const adviceEl = document.getElementById('perfAdvice');
    const select = document.getElementById('selPerfSession');
    if (!titleEl || !subEl || !statsEl || !chartEl || !adviceEl) return;
    const history = Array.isArray(state.gameHistory) ? state.gameHistory : [];
    const sessions = history.filter(entry => entry && entry.performance && Array.isArray(entry.performance.series) && entry.performance.series.length);
    if (!sessions.length) {
      perfSessionKey = '';
      titleEl.textContent = '暂无性能数据';
      subEl.textContent = '开启「活动追踪」并游玩一局后，这里会显示该局的帧率曲线与优化建议。';
      statsEl.hidden = true;
      chartWrap.hidden = true;
      adviceEl.hidden = true;
      adviceEl.innerHTML = '';
      chartEl.innerHTML = '';
      if (select) {
        select.innerHTML = '<m3e-option value="">暂无会话</m3e-option>';
        select.disabled = true;
      }
      return;
    }
    let current = sessions.find(entry => perfSessionKeyOf(entry) === perfSessionKey);
    if (!current) { current = sessions[0]; perfSessionKey = perfSessionKeyOf(current); }
    if (select) {
      select.disabled = false;
      const options = sessions.slice(0, 30).map(entry => {
        const key = perfSessionKeyOf(entry);
        const title = entry.title || '未知游戏';
        const shortTitle = title.length > 12 ? `${title.slice(0, 11)}…` : title;
        const scene = entry.scene || '主场景';
        const label = `${shortTitle} · ${scene} · ${formatHistoryShortDate(entry.started)}`;
        return `<m3e-option value="${escapeHTML(key)}"${key === perfSessionKey ? ' selected' : ''}>${escapeHTML(label)}</m3e-option>`;
      }).join('');
      select.innerHTML = options;
      if (select.value !== perfSessionKey) select.value = perfSessionKey;
    }
    const perf = current.performance || {};
    titleEl.textContent = `${current.title || '未知游戏'} · 性能报告`;
    subEl.textContent = [formatHistoryDate(current.started), `场景：${current.scene || '主场景'}`, current.region || '', formatHistoryDuration(current.durationSecs)].filter(Boolean).join(' · ');
    const setText = (id, text) => { const el = document.getElementById(id); if (el) el.textContent = text; };
    setText('perfAvg', perf.avgFps != null ? `${Math.round(Number(perf.avgFps))}` : '—');
    setText('perfMin', perf.minFps != null ? `${Math.round(Number(perf.minFps))}` : '—');
    setText('perfLow', perf.lowFps != null ? `${Math.round(Number(perf.lowFps))}` : '—');
    setText('perfPing', perf.avgPing != null ? `${Math.round(Number(perf.avgPing))} ms` : '—');
    setText('perfRegion', current.region || '未知');
    setText('perfDuration', formatHistoryDuration(current.durationSecs, true));
    statsEl.hidden = false;
    chartEl.innerHTML = perfChartSVG(perf);
    chartWrap.hidden = !chartEl.innerHTML;
    bindChartTooltips(chartEl);
    const notes = buildPerfAdvice(current);
    adviceEl.hidden = false;
    adviceEl.innerHTML = `<div class="perf-advice-head"><span class="ico sm">${svgIcon('sparkles')}</span><strong>优化建议</strong></div>${notes.map(note => `<p>${escapeHTML(note)}</p>`).join('')}`;
  }

  function showPerfSession(key) {
    perfSessionKey = key;
    renderPerfReport();
    document.getElementById('perfTitle')?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }

  function openGameDetail(key) {
    gameDetailKey = String(key || '');
    gameDetailScene = '*';
    renderGameDetail();
    const dialog = document.getElementById('gameDetailDialog');
    if (dialog && typeof dialog.showModal === 'function' && !dialog.open) dialog.showModal();
  }

  // Renders the per-game dialog: totals, the combined daily trend, a scene
  // picker, the aggregate performance of the game/scene and its session list.
  function renderGameDetail() {
    const body = document.getElementById('gameDetailBody');
    const titleEl = document.getElementById('gameDetailTitle');
    if (!body) return;
    const stats = Array.isArray(state.gameStats) ? state.gameStats : [];
    const stat = stats.find(item => String(item.id || '') === gameDetailKey);
    if (!stat) return;
    const scenes = Array.isArray(stat.scenes)
      ? stat.scenes.filter(scene => scene && typeof scene === 'object' && (scene.place || scene.name))
      : [];
    if (gameDetailScene !== '*' && !scenes.some(scene => String(scene.place || '') === gameDetailScene)) gameDetailScene = '*';
    const scene = scenes.find(item => String(item.place || '') === gameDetailScene) || null;
    const history = Array.isArray(state.gameHistory) ? state.gameHistory : [];
    const places = new Set(scenes.map(item => String(item.place || '')));
    const universe = String(stat.id || '').startsWith('u') ? String(stat.id).slice(1) : '';
    const gameSessions = history.filter(entry => entry && (
      (universe && String(entry.universe ?? '') === universe) || places.has(String(entry.id || ''))
    ));
    const sessions = scene
      ? history.filter(entry => entry && String(entry.id || '') === String(scene.place || ''))
      : gameSessions;
    const total = Number(stat.totalSecs) || 0;
    const count = Number(stat.sessions) || 0;
    const mainSecs = Number(stat.mainSecs) || 0;
    const allSecs = stats.reduce((sum, item) => sum + (Number(item.totalSecs) || 0), 0);
    const tiles = scene
      ? [
          ['场景时长', formatHistoryDuration(Number(scene.totalSecs) || 0, true)],
          ['会话数', String(Number(scene.sessions) || 0)],
          ['最近游玩', formatHistoryDate(scene.lastPlayed)],
          ['占该游戏', `${total ? Math.round(((Number(scene.totalSecs) || 0) / total) * 100) : 0}%`]
        ]
      : [
          ['总时长', formatHistoryDuration(total, true)],
          ['会话数', String(count)],
          ['主场景时长', formatHistoryDuration(mainSecs, true)],
          ['占全部游玩', `${allSecs ? Math.round((total / allSecs) * 100) : 0}%`]
        ];
    const statsHtml = `<div class="detail-stats">${tiles.map(([label, value]) => `<div class="detail-stat"><span class="detail-stat-label">${escapeHTML(label)}</span><strong class="detail-stat-value">${escapeHTML(value)}</strong></div>`).join('')}</div>`;
    const dailySeries = scene ? (Array.isArray(scene.daily) ? scene.daily : []) : (Array.isArray(stat.daily) ? stat.daily : []);
    const days = trendDays(dailySeries);
    const secs30 = days.reduce((sum, day) => sum + day.secs, 0);
    const sessions30 = days.reduce((sum, day) => sum + day.sessions, 0);
    const trendHtml = dailySeries.length
      ? trendCard('每日趋势', [
          { name: '每日游玩时长', color: TREND_COLORS.secs, axis: 'left', values: days.map(day => day.secs / 60), summary: `近 ${TREND_DAYS} 天共 ${formatHistoryDuration(secs30, true)}` },
          { name: '每日会话数', color: TREND_COLORS.sessions, axis: 'right', values: days.map(day => day.sessions), summary: `近 ${TREND_DAYS} 天共 ${sessions30} 次` }
        ], days)
      : `<div class="detail-empty">${escapeHTML('暂无每日数据')}</div>`;
    const sceneButtons = `<button type="button" class="detail-scene${gameDetailScene === '*' ? ' is-active' : ''}" data-detail-scene="*"><span class="ico sm">${svgIcon('list')}</span><span>${escapeHTML('全部场景')}</span><span class="detail-scene-meta">${escapeHTML(`${count} 次 · ${formatHistoryDuration(total, true)}`)}</span></button>`
      + scenes.map(item => {
        const place = String(item.place || '');
        return `<button type="button" class="detail-scene${place === gameDetailScene ? ' is-active' : ''}" data-detail-scene="${escapeHTML(place)}"><span class="ico sm">${svgIcon(item.main ? 'star' : 'layers')}</span><span>${escapeHTML(item.name || place || '未知场景')}</span>${item.main ? `<span class="history-tag">${escapeHTML('主场景')}</span>` : ''}<span class="detail-scene-meta">${escapeHTML(`${Number(item.sessions) || 0} 次 · ${formatHistoryDuration(Number(item.totalSecs) || 0, true)}`)}</span></button>`;
      }).join('');
    const perfEntries = sessions.filter(entry => {
      const perf = entry?.performance;
      return perf && Number.isFinite(Number(perf.avgFps)) && Number(perf.avgFps) > 0;
    });
    let perfHtml = `<div class="detail-empty">${escapeHTML('暂无性能数据')}</div>`;
    if (perfEntries.length) {
      let fpsWeight = 0;
      let fpsSum = 0;
      let pingWeight = 0;
      let pingSum = 0;
      let minFps = null;
      let lowFps = null;
      for (const entry of perfEntries) {
        const perf = entry.performance;
        const weight = Math.max(1, Number(perf.samples) || 0);
        fpsWeight += weight;
        fpsSum += (Number(perf.avgFps) || 0) * weight;
        if (Number(perf.avgPing) > 0) {
          pingWeight += weight;
          pingSum += Number(perf.avgPing) * weight;
        }
        const min = Number(perf.minFps);
        if (Number.isFinite(min) && min > 0 && (minFps === null || min < minFps)) minFps = min;
        const low = Number(perf.lowFps);
        if (Number.isFinite(low) && low > 0 && (lowFps === null || low < lowFps)) lowFps = low;
      }
      const perfTiles = [
        ['平均 FPS', String(fpsWeight ? Math.round(fpsSum / fpsWeight) : 0)],
        ['最低 FPS', minFps === null ? '—' : String(Math.round(minFps))],
        ['1% Low', lowFps === null ? '—' : String(Math.round(lowFps))],
        ['平均 Ping', pingWeight ? `${Math.round(pingSum / pingWeight)} ms` : '—']
      ];
      perfHtml = `<div class="detail-stats">${perfTiles.map(([label, value]) => `<div class="detail-stat"><span class="detail-stat-label">${escapeHTML(label)}</span><strong class="detail-stat-value">${escapeHTML(value)}</strong></div>`).join('')}</div>`;
    }
    const sessionRows = sessions.length ? sessions.slice(0, 60).map(entry => {
      const perf = entry.performance || {};
      const bits = [
        entry.region,
        perf.avgFps != null ? `平均 ${Math.round(Number(perf.avgFps))} FPS` : '',
        perf.lowFps != null ? `1% Low ${Math.round(Number(perf.lowFps))}` : '',
        perf.avgPing != null ? `${Math.round(Number(perf.avgPing))} ms` : ''
      ].filter(Boolean);
      const hasPerf = perf && Array.isArray(perf.series) && perf.series.length > 0;
      return `<div class="detail-session">
        <span class="detail-session-icon"><span class="ico sm">${svgIcon('gamepad')}</span></span>
        <div class="detail-session-main">
          <span class="detail-session-time">${escapeHTML(formatHistoryShortDate(entry.started))}${entry.scene ? `<span class="history-tag subtle">${escapeHTML(entry.scene)}</span>` : ''}</span>
          <span class="detail-session-meta">${escapeHTML(bits.join(' · '))}</span>
        </div>
        <strong class="detail-session-duration">${escapeHTML(formatHistoryDuration(entry.durationSecs, true))}</strong>
        ${hasPerf ? `<button type="button" class="detail-perf-link" data-detail-perf="${escapeHTML(perfSessionKeyOf(entry))}">${escapeHTML('性能报告')}</button>` : ''}
      </div>`;
    }).join('') : `<div class="detail-empty">${escapeHTML('暂无会话记录')}</div>`;
    const heading = (icon, title, note) => `<div class="detail-heading"><span class="detail-heading-label"><span class="ico sm">${svgIcon(icon)}</span>${escapeHTML(title)}</span><span class="item-desc">${escapeHTML(note)}</span></div>`;
    if (titleEl) titleEl.textContent = stat.title || '未知游戏';
    body.innerHTML = `${statsHtml}
      <section class="detail-section">${heading('list', '每日趋势', `近 ${TREND_DAYS} 天`)}${trendHtml}</section>
      <section class="detail-section">${heading('layers', '场景', `${scenes.length} 个`)}<div class="detail-scenes">${sceneButtons}</div></section>
      <section class="detail-section">${heading('gauge', '性能分析', `${perfEntries.length} 次会话有性能数据`)}${perfHtml}</section>
      <section class="detail-section">${heading('clock', '最近会话', `${sessions.length} 次`)}<div class="detail-sessions">${sessionRows}</div></section>`;
    bindChartTooltips(body);
  }

  document.getElementById('gameDetailBody')?.addEventListener('click', event => {
    const sceneButton = event.target.closest?.('[data-detail-scene]');
    if (sceneButton) {
      gameDetailScene = sceneButton.dataset.detailScene || '*';
      renderGameDetail();
      return;
    }
    const perfButton = event.target.closest?.('[data-detail-perf]');
    if (perfButton) {
      const dialog = document.getElementById('gameDetailDialog');
      if (dialog?.open) dialog.close();
      showPerfSession(perfButton.dataset.detailPerf);
    }
  });

  function formatHistoryDuration(seconds, compact = false) {
    const total = Math.max(0, Math.round(Number(seconds) || 0));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const secs = total % 60;
    if (hours) return compact ? `${hours} 小时 ${minutes} 分` : `${hours} 小时 ${minutes} 分钟`;
    if (minutes) return compact ? `${minutes} 分钟` : `${minutes} 分钟 ${secs} 秒`;
    return `${secs} 秒`;
  }

  function formatHistoryDate(value) {
    const time = Date.parse(value);
    return Number.isNaN(time) ? (value || '') : new Date(time).toLocaleString();
  }

  // Compact date used by the session picker so the scene name stays visible.
  function formatHistoryShortDate(value) {
    const time = Date.parse(value);
    if (Number.isNaN(time)) return value || '';
    const date = new Date(time);
    return `${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')} ${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  }

  const TREND_DAYS = 30;
  const TREND_COLORS = { secs: 'var(--sys-primary)', sessions: 'var(--sys-secondary)', home: 'var(--sys-tertiary)' };

  // Expands a daily series to the last 30 calendar days, so gaps show as zero
  // instead of squeezing the timeline.
  function trendDays(series) {
    const byDate = new Map();
    for (const day of Array.isArray(series) ? series : []) {
      if (!day || typeof day.date !== 'string') continue;
      byDate.set(day.date, {
        date: day.date,
        secs: Number(day.secs) || 0,
        sessions: Number(day.sessions) || 0,
        homeSecs: Number(day.homeSecs) || 0
      });
    }
    const days = [];
    const now = new Date();
    for (let i = TREND_DAYS - 1; i >= 0; i--) {
      const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - i);
      const key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
      days.push(byDate.get(key) || { date: key, secs: 0, sessions: 0, homeSecs: 0 });
    }
    return days;
  }

  // One chart with several coloured lines. Durations use the left axis
  // (minutes) and session counts the right axis; each axis scales to its own
  // series so a few sessions stay readable next to hours of play time.
  function trendChartSVG(days, series) {
    const W = 640;
    const H = 200;
    const padL = 40;
    const padR = 36;
    const padT = 18;
    const padB = 24;
    const peak = axis => Math.max(1, ...series.filter(item => item.axis === axis).flatMap(item => item.values));
    const maxLeft = peak('left') * 1.15;
    const maxRight = peak('right') * 1.15;
    const stepX = days.length > 1 ? (W - padL - padR) / (days.length - 1) : 0;
    const xOf = index => padL + index * stepX;
    const yOf = (value, axis) => {
      const max = axis === 'right' ? maxRight : maxLeft;
      return H - padB - (Math.max(0, Math.min(max, value)) / max) * (H - padT - padB);
    };
    const grid = [0, 0.5, 1].map(part => {
      const y = yOf(maxLeft * part, 'left');
      return `<line class="perf-grid" x1="${padL}" y1="${y.toFixed(1)}" x2="${W - padR}" y2="${y.toFixed(1)}" />`
        + `<text class="perf-axis" x="${padL - 8}" y="${(y + 3).toFixed(1)}" text-anchor="end">${escapeHTML(String(Math.round(maxLeft * part)))}</text>`
        + `<text class="perf-axis" x="${W - padR + 8}" y="${(y + 3).toFixed(1)}" text-anchor="start">${escapeHTML(String(Math.round(maxRight * part)))}</text>`;
    }).join('');
    const captions = `<text class="perf-axis" x="${padL - 8}" y="10" text-anchor="end">${escapeHTML('分钟')}</text>`
      + `<text class="perf-axis" x="${W - padR + 8}" y="10" text-anchor="start">${escapeHTML('次')}</text>`;
    const ticks = [0, Math.floor((days.length - 1) / 2), days.length - 1].map(index =>
      `<text class="perf-axis" x="${xOf(index).toFixed(1)}" y="${H - 8}" text-anchor="middle">${escapeHTML(days[index].date.slice(5))}</text>`).join('');
    const lines = series.map(item => {
      const path = item.values.map((value, index) => `${index ? 'L' : 'M'}${xOf(index).toFixed(1)} ${yOf(value, item.axis).toFixed(1)}`).join(' ');
      const dots = item.values.map((value, index) => `<circle class="trend-dot" cx="${xOf(index).toFixed(1)}" cy="${yOf(value, item.axis).toFixed(1)}" r="1.7" style="fill:${item.color}" />`).join('');
      return `<path class="perf-line" style="stroke:${item.color}" d="${path}" />${dots}`;
    }).join('');
    const hits = days.map((day, index) => {
      const rows = series.map(item => {
        const value = Number(item.values[index]) || 0;
        const text = item.axis === 'right'
          ? `${Math.round(value)} 次`
          : (value >= 60 ? `${Math.floor(value / 60)} 小时 ${Math.round(value % 60)} 分钟` : (value < 1 && value > 0 ? `${Math.round(value * 60)} 秒` : `${Math.round(value)} 分钟`));
        return `${item.name}  ${text}`;
      });
      const tip = [String(day.date || ''), ...rows].join('\n');
      const width = Math.max(stepX, 6);
      return `<rect class="chart-hit" x="${(xOf(index) - width / 2).toFixed(1)}" y="${padT}" width="${width.toFixed(1)}" height="${H - padT - padB}" data-tip="${escapeHTML(tip)}"><title>${escapeHTML(tip)}</title></rect>`;
    }).join('');
    return `${grid}${captions}${ticks}${lines}${hits}`;
  }

  function trendLegend(series) {
    return `<div class="trend-legend">${series.map(item => `<span class="trend-legend-item"><i class="trend-swatch" style="background:${item.color}"></i><span>${escapeHTML(item.name)}</span><b>${escapeHTML(item.summary)}</b></span>`).join('')}</div>`;
  }

  function trendCard(title, series, days) {
    return `<div class="solid-card trend-card">
      <div class="trend-head"><span class="item-title">${escapeHTML(title)}</span><span class="trend-total">${escapeHTML(`近 ${TREND_DAYS} 天`)}</span></div>
      ${trendLegend(series)}
      <svg class="perf-chart" viewBox="0 0 640 200" role="img" aria-label="${escapeHTML(title)}">${trendChartSVG(days, series)}</svg>
    </div>`;
  }

  function renderTrendCharts() {
    const wrap = document.getElementById('playTrendCharts');
    if (!wrap) return;
    const days = trendDays(state.playDaily);
    const sessions = days.reduce((sum, day) => sum + day.sessions, 0);
    const secs = days.reduce((sum, day) => sum + day.secs, 0);
    const home = days.reduce((sum, day) => sum + day.homeSecs, 0);
    wrap.innerHTML = trendCard('每日趋势', [
      { name: '每日游玩时长', color: TREND_COLORS.secs, axis: 'left', values: days.map(day => day.secs / 60), summary: `近 ${TREND_DAYS} 天共 ${formatHistoryDuration(secs, true)}` },
      { name: '每日主页停留', color: TREND_COLORS.home, axis: 'left', values: days.map(day => day.homeSecs / 60), summary: `近 ${TREND_DAYS} 天共 ${formatHistoryDuration(home, true)}` },
      { name: '每日会话数', color: TREND_COLORS.sessions, axis: 'right', values: days.map(day => day.sessions), summary: `近 ${TREND_DAYS} 天共 ${sessions} 次` }
    ], days);
    bindChartTooltips(wrap);
  }

  function renderGameHistory() {
    const statsList = document.getElementById('gameStatsList');
    const historyList = document.getElementById('gameHistoryList');
    if (!statsList || !historyList) return;
    const stats = Array.isArray(state.gameStats) ? state.gameStats : [];
    const history = Array.isArray(state.gameHistory) ? state.gameHistory : [];
    const totalSecs = stats.reduce((sum, item) => sum + (Number(item.totalSecs) || 0), 0);
    const sessions = stats.reduce((sum, item) => sum + (Number(item.sessions) || 0), 0);
    document.getElementById('statTotalPlaytime').textContent = totalSecs ? formatHistoryDuration(totalSecs) : '0 分钟';
    document.getElementById('statTotalPlaytimeSub').textContent = sessions ? `共 ${sessions} 次会话` : '暂无会话记录';
    document.getElementById('statGameCount').textContent = String(stats.length);
    document.getElementById('statGameCountSub').textContent = stats.length ? '按累计游玩时长排序' : '开始游玩后自动记录';
    let latest = null;
    for (const item of stats) {
      const time = Date.parse(item.lastPlayed || '');
      if (!Number.isNaN(time) && (!latest || time > latest.time)) latest = { time, item };
    }
    document.getElementById('statLastPlayed').textContent = latest ? latest.item.title : '—';
    document.getElementById('statLastPlayedSub').textContent = latest ? formatHistoryDate(latest.item.lastPlayed) : '尚未记录';
    const daily = Array.isArray(state.playDaily) ? state.playDaily : [];
    const homeSecs = daily.reduce((sum, day) => sum + (Number(day?.homeSecs) || 0), 0);
    const homeDays = daily.filter(day => (Number(day?.homeSecs) || 0) > 0).length;
    const homeValue = document.getElementById('statHomePlaytime');
    const homeSub = document.getElementById('statHomePlaytimeSub');
    if (homeValue) homeValue.textContent = homeSecs ? formatHistoryDuration(homeSecs, true) : '0 分钟';
    if (homeSub) homeSub.textContent = homeSecs ? `共 ${homeDays} 天有记录` : 'Roblox 已打开但未进入体验的时间';
    renderTrendCharts();
    document.getElementById('gameStatsHint').textContent = stats.length ? `共 ${stats.length} 个游戏` : '按累计游玩时长排序';
    document.getElementById('gameHistoryHint').textContent = history.length ? `最近 ${history.length} 次会话` : '最近 200 次';
    const clearBtn = document.getElementById('clearGameHistoryBtn');
    if (clearBtn) clearBtn.disabled = !(stats.length || history.length);

    if (!stats.length) {
      statsList.innerHTML = '<div class="empty-block"><div class="item-title">还没有游玩记录</div><div class="item-desc">在「集成」开启活动追踪并加入 Roblox 体验后，离开服务器或切换游戏时会自动记录时长。</div></div>';
    } else {
      const sorted = [...stats].sort((a, b) => (Number(b.totalSecs) || 0) - (Number(a.totalSecs) || 0));
      const shownStats = statsExpanded ? sorted : sorted.slice(0, STATS_PAGE);
      statsList.innerHTML = shownStats.map(item => {
        const total = Number(item.totalSecs) || 0;
        const main = Number(item.mainSecs) || 0;
        const share = totalSecs ? Math.round((total / totalSecs) * 100) : 0;
        const count = Number(item.sessions) || 0;
        const scenes = Array.isArray(item.scenes)
          ? item.scenes.filter(scene => scene && typeof scene === 'object' && (scene.place || scene.name))
          : [];
        const extra = scenes.filter(scene => !scene.main);
        const key = String(item.id || '');
        // Statistics are keyed by universe ("u123"); the avatar needs the main
        // scene's place ID, the same way session rows use their place ID.
        const place = String((scenes.find(scene => scene.main) || scenes[0])?.place || '');
        return `
      <div class="m3e-list-item">
        <div class="game-history-main">
          <div class="game-avatar" aria-hidden="true" data-place="${escapeHTML(place)}"><span class="ico">${svgIcon('gamepad')}</span></div>
          <div class="item-copy">
            <div class="item-title">${escapeHTML(item.title || '未知游戏')}</div>
            <div class="item-desc">${count} 次会话 · 主场景 ${escapeHTML(formatHistoryDuration(main, true))} · 最近 ${escapeHTML(formatHistoryDate(item.lastPlayed))}</div>
          </div>
        </div>
        <div class="history-row-value">
          <strong class="history-duration">${escapeHTML(formatHistoryDuration(total, true))}</strong>
          <span class="item-desc">占 ${share}%${extra.length ? ` · ${extra.length} 个场景` : ''}</span>
        </div>
        <button type="button" class="history-toggle" data-game-detail="${escapeHTML(key)}" aria-label="查看详情"><span class="ico sm">${svgIcon('info')}</span></button>
      </div>`;
      }).join('') + (sorted.length > STATS_PAGE ? `<button type="button" class="history-more" data-history-more="stats">${statsExpanded ? '收起' : `显示全部 ${sorted.length} 个游戏`}</button>` : '');
      for (const button of statsList.querySelectorAll('[data-game-detail]')) {
        button.addEventListener('click', () => openGameDetail(button.dataset.gameDetail));
      }
      statsList.querySelector('[data-history-more="stats"]')?.addEventListener('click', () => {
        statsExpanded = !statsExpanded;
        renderGameHistory();
      });
    }

    if (!history.length) {
      historyList.innerHTML = '<div class="empty-block"><div class="item-title">暂无会话记录</div><div class="item-desc">每次离开服务器或切换游戏时会记录一条会话，包含开始时间与时长。</div></div>';
    } else {
      const shownHistory = history.slice(0, historyLimit);
      historyList.innerHTML = shownHistory.map(entry => {
        const perf = entry?.performance;
        const hasPerf = perf && Array.isArray(perf.series) && perf.series.length > 0;
        const fps = perf && perf.avgFps != null ? `平均 ${Math.round(Number(perf.avgFps))} FPS` : '';
        return `
      <div class="m3e-list-item${hasPerf ? ' history-clickable' : ''}"${hasPerf ? ` data-history-perf="${escapeHTML(perfSessionKeyOf(entry))}"` : ''}>
        <div class="game-history-main">
          <div class="game-avatar" aria-hidden="true" data-place="${escapeHTML(entry.id || '')}"><span class="ico">${svgIcon('gamepad')}</span></div>
          <div class="item-copy">
            <div class="item-title">${escapeHTML(entry.title || '未知游戏')}</div>
            <div class="item-desc">${escapeHTML([formatHistoryDate(entry.started), entry.scene ? `场景：${entry.scene}` : '', entry.region, fps].filter(Boolean).join(' · '))}</div>
          </div>
        </div>
        <span class="history-duration">${escapeHTML(formatHistoryDuration(entry.durationSecs))}</span>
      </div>`;
      }).join('') + (history.length > shownHistory.length ? `<button type="button" class="history-more" data-history-more="history">显示更多（剩余 ${history.length - shownHistory.length} 次）</button>` : (historyLimit > HISTORY_PAGE ? `<button type="button" class="history-more" data-history-more="history">收起</button>` : ''));
      for (const row of historyList.querySelectorAll('[data-history-perf]')) {
        row.addEventListener('click', () => showPerfSession(row.dataset.historyPerf));
      }
      historyList.querySelector('[data-history-more="history"]')?.addEventListener('click', () => {
        if (historyLimit >= history.length && historyLimit > HISTORY_PAGE) historyLimit = HISTORY_PAGE;
        else historyLimit += HISTORY_PAGE;
        renderGameHistory();
      });
    }

    renderPerfReport();
    if (isTauri) historyIconObserver.disconnect();
    observeGameIcons(historyIconObserver, statsList);
    observeGameIcons(historyIconObserver, historyList);
  }

  function renderCustomApps() {
    const el = document.getElementById('customAppsList');
    if (!state.customApps.length) {
      el.innerHTML = `<div class="empty-block"><div class="item-title">暂无自定义集成</div><div class="item-desc">在上方添加启动 Roblox 时需要联动运行的外部程序</div></div>`;
      return;
    }
    el.innerHTML = state.customApps.map(app => `
      <div class="m3e-list-item">
        <div class="item-copy">
          <div class="item-title">${escapeHTML(app.name)}</div>
          <div class="item-desc" style="font-family: var(--font-mono);">${escapeHTML(app.path)}</div>
        </div>
        <div style="display: flex; align-items: center; gap: 10px;">
          <m3e-switch icons="selected" aria-label="${escapeHTML(app.name)}" data-toggle-app="${escapeHTML(app.id)}" ${app.enabled ? 'checked' : ''}></m3e-switch>
          <m3e-icon-button data-del-app="${escapeHTML(app.id)}" aria-label="删除">
            <span class="ico sm">${svgIcon('trash')}</span>
          </m3e-icon-button>
        </div>
      </div>
    `).join('');
    el.querySelectorAll('[data-toggle-app]').forEach(sw => {
      sw.addEventListener('change', () => {
        const item = state.customApps.find(a => a.id === sw.dataset.toggleApp);
        if (item) { item.enabled = getSwitchState(sw); markDirty(true); }
      });
    });
    el.querySelectorAll('[data-del-app]').forEach(btn => {
      btn.addEventListener('click', () => {
        state.customApps = state.customApps.filter(a => a.id !== btn.dataset.delApp);
        renderCustomApps();
        markDirty(true);
        showSnackbar('已删除集成', 'trash');
      });
    });
  }

  function populateAllowlistDatalist() {
    const dl = document.getElementById('allowlistDatalist');
    if (!dl) return;
    dl.innerHTML = (state.playerAllowedFlags || FALLBACK_ALLOWED_FLAGS)
      .map(name => `<option value="${escapeHTML(name)}"></option>`)
      .join('');
  }

  function renderFastFlags() {
    const el = document.getElementById('ffListBody');
    const allowed = new Set(state.playerAllowedFlags || FALLBACK_ALLOWED_FLAGS);
    const clearBtn = document.getElementById('clearAllFlagsBtn');
    if (clearBtn) clearBtn.disabled = state.fastFlags.length === 0;

    document.getElementById('flagSummary').textContent = state.desktopReady
      ? `Player 与 Studio 都会尝试写入 ${state.fastFlags.length} 项格式有效的设置。名单外或已失效的项目可能被 Roblox 忽略。`
      : `当前已配置 ${state.fastFlags.length} 项 FastFlags；「官方允许列表内」标签表示该项受 Roblox Player 允许列表支持。`;
    renderFlagDiagnostics();

    const q = state.ffSearch.trim().toLowerCase();
    const cat = state.ffCategory;
    const filtered = state.fastFlags.filter(f =>
      (cat === 'all' || f.category === cat) &&
      (!q || f.name.toLowerCase().includes(q) || String(f.value).toLowerCase().includes(q))
    );
    if (!filtered.length) {
      el.innerHTML = `<div class="empty-block"><div class="item-title">暂无匹配的 FastFlags</div><div class="item-desc">可点击上方常用开关一键启用、导入 JSON 文件，或在「引擎」页选择一键性能方案。</div></div>`;
      return;
    }
    el.innerHTML = filtered.map(f => {
      const inList = allowed.has(f.name);
      return `
      <div class="m3e-list-item">
        <div class="item-copy">
          <div class="item-title" style="font-family: var(--font-mono); font-size: 14px; word-break: break-all;">${escapeHTML(f.name)}</div>
          <span class="flag-badge ${inList ? 'allowed' : 'warn'}">${inList ? '官方允许列表内' : '允许列表外 · 客户端可能忽略'}</span>
        </div>
        <div style="display: flex; align-items: center; gap: 10px;">
          <input class="ff-val-input" aria-label="${escapeHTML(f.name)}" data-edit-flag="${escapeHTML(f.id)}" value="${escapeHTML(f.value)}" />
          <m3e-icon-button data-del-flag="${escapeHTML(f.id)}" aria-label="删除 Flag">
            <span class="ico sm">${svgIcon('trash')}</span>
          </m3e-icon-button>
        </div>
      </div>`;
    }).join('');
    el.querySelectorAll('[data-edit-flag]').forEach(inp => {
      inp.addEventListener('change', () => {
        const flag = state.fastFlags.find(f => f.id === inp.dataset.editFlag);
        if (!flag) return;
        if (new TextEncoder().encode(inp.value).length > 1024) {
          inp.value = flag.value;
          showSnackbar('Flag 值不能超过 1024 字节', 'alert');
          return;
        }
        flag.value = inp.value;
        delete flag.original;
        syncFlagsToEngine();
        updateKPIs();
        markDirty(true);
      });
    });
    el.querySelectorAll('[data-del-flag]').forEach(btn => {
      btn.addEventListener('click', () => {
        state.fastFlags = state.fastFlags.filter(f => f.id !== btn.dataset.delFlag);
        flagsEdited();
        showSnackbar('已删除 Flag', 'trash');
      });
    });
  }

  function renderMods() {
    const grid = document.getElementById('modsGrid');
    const searchBar = document.getElementById('modsSearchBar');
    if (searchBar) searchBar.hidden = state.mods.length < 2;

    const q = state.modsSearch.trim().toLowerCase();
    const visibleMods = state.mods.filter(m =>
      !q || m.name.toLowerCase().includes(q) || (m.desc || '').toLowerCase().includes(q)
    );

    if (!state.mods.length) {
      grid.classList.remove('two-col');
      grid.innerHTML = `<div class="empty-block"><div class="item-title">暂无资源包</div><div class="item-desc">点击「导入文件夹」选择包含 content 或 shaders 子目录的资源包，或放入 Mods 目录后重新扫描。</div></div>`;
    } else if (!visibleMods.length) {
      grid.classList.remove('two-col');
      grid.innerHTML = `<div class="empty-block"><div class="item-title">没有找到匹配的资源包</div><div class="item-desc">试试清空搜索关键词</div></div>`;
    } else {
      grid.classList.add('two-col');
      grid.innerHTML = visibleMods.map(mod => `
        <div class="mod-card ${mod.enabled ? 'enabled' : ''}">
          <div style="display: flex; align-items: flex-start; justify-content: space-between; gap: 14px;">
            <div class="item-copy">
              <div class="item-title">${escapeHTML(mod.name)}</div>
              <div class="item-desc">${escapeHTML(mod.desc || '')}</div>
            </div>
            <m3e-switch icons="selected" aria-label="${escapeHTML(mod.name)}" data-toggle-mod="${escapeHTML(mod.id)}" ${mod.enabled ? 'checked' : ''}></m3e-switch>
          </div>
          <div class="mod-meta">
            <span>${escapeHTML(mod.files || 0)} 个文件</span>
            <span>${escapeHTML(mod.size || '')}</span>
            <span>${mod.enabled ? '已启用' : '未启用'}</span>
          </div>
        </div>
      `).join('');
      grid.querySelectorAll('[data-toggle-mod]').forEach(sw => {
        sw.addEventListener('change', () => {
          const mod = state.mods.find(m => m.id === sw.dataset.toggleMod);
          if (mod) { mod.enabled = getSwitchState(sw); renderMods(); updateKPIs(); markDirty(true); }
        });
      });
    }
  }

  function renderCacheItems() {
    const el = document.getElementById('cacheItemsList');
    if (!state.cacheItems.length) {
      el.innerHTML = `<div class="empty-block"><div class="item-title">没有可清理的缓存</div><div class="item-desc">可在客户端运行或更新后点击「扫描缓存」检查空间占用。</div></div>`;
      return;
    }
    el.innerHTML = state.cacheItems.map(item => `
      <div class="m3e-list-item">
        <div class="item-copy">
          <div class="item-title">${escapeHTML(item.name)} · ${escapeHTML(item.sizeMB ?? item.sizeMb ?? 0)} MB</div>
          <div class="item-desc" style="font-family: var(--font-mono);">${escapeHTML(item.path)}</div>
        </div>
        <m3e-switch icons="selected" aria-label="${escapeHTML(item.name)}" data-toggle-cache="${escapeHTML(item.id)}" ${item.selected ? 'checked' : ''}></m3e-switch>
      </div>
    `).join('');
    el.querySelectorAll('[data-toggle-cache]').forEach(sw => {
      sw.addEventListener('change', () => {
        const item = state.cacheItems.find(c => c.id === sw.dataset.toggleCache);
        if (item) { item.selected = getSwitchState(sw); updateKPIs(); }
      });
    });
  }

  const FPS_UNLIMITED = 9999;
  function syncFpsSlider(fps) {
    const unlimited = Number(fps) === FPS_UNLIMITED;
    const thumb = document.getElementById('fpsSliderThumb');
    if (thumb) {
      const shown = unlimited ? 360 : fps;
      thumb.value = shown;
      thumb.setAttribute('value', String(shown));
    }
    document.getElementById('fpsValueReadout').textContent = unlimited ? '无限制' : fps === 0 ? '默认' : `${fps} FPS`;
    selectSegment('fpsPresetChips', segment => Number(segment.dataset.fps) === Number(fps));
  }

  function syncFriendNotifyControls() {
    const enabled = state.friendsNotify !== false;
    for (const id of ['swFriendNotifyGameOnly', 'swFriendNotifyInGameOnly', 'swFriendNotifyPinnedOnly', 'previewFriendNotifyBtn']) {
      const el = document.getElementById(id);
      if (el) el.disabled = !enabled;
    }
  }

  function syncControls() {
    document.getElementById('discordAppId').value = state.integrations.discordAppId;
    applyIntegrationCapabilities();
    setSwitchState(document.getElementById('swActivityTracking'), state.integrations.activityTracking);
    document.getElementById('hudTrackingGuide').hidden = state.integrations.activityTracking;
    setSwitchState(document.getElementById('swServerLocation'), state.integrations.serverLocation);
    setSwitchState(document.getElementById('swBoosterCheck'), state.integrations.boosterCheck === true);
    setSwitchState(document.getElementById('swDiscordRpc'), state.integrations.discordRpc);
    setSwitchState(document.getElementById('swDiscordJoin'), state.integrations.discordJoin);
    setSwitchState(document.getElementById('swMultiInstance'), state.integrations.multiInstance);
    validateDiscordAppIdUI();
    renderJoinStatus();

    syncFpsSlider(state.engine.fps);
    document.getElementById('selRenderer').value = state.engine.renderer;
    document.getElementById('selLighting').value = state.engine.lighting;
    document.getElementById('selTexture').value = state.engine.texture;
    document.getElementById('selMsaa').value = state.engine.msaa;
    setSwitchState(document.getElementById('swDisableShadows'), state.engine.disableShadows);
    setSwitchState(document.getElementById('swDisableAltEnter'), state.engine.disableAltEnter);

    document.getElementById('selChannel').value = state.deployment.channel;
    setSwitchState(document.getElementById('swAutoUpdate'), state.deployment.autoUpdate);
    setSwitchState(document.getElementById('swAppAutoUpdate'), state.launcherAutoUpdate !== false);
    setSwitchState(document.getElementById('swTrayIcon'), state.trayIcon !== false);
    setSwitchState(document.getElementById('swFriendNotify'), state.friendsNotify !== false);
    setSwitchState(document.getElementById('swFriendNotifyGameOnly'), state.friendsNotifyGameOnly === true);
    setSwitchState(document.getElementById('swFriendNotifyInGameOnly'), state.friendsNotifyInGameOnly === true);
    setSwitchState(document.getElementById('swFriendNotifyPinnedOnly'), state.friendsNotifyPinnedOnly === true);
    syncFriendNotifyControls();
    if (state.launcherAutoUpdate === false && !appUpdateBusy && appRestart.hidden) {
      appStatus.textContent = '自动更新已关闭，可随时手动检查启动器更新。';
    }
    renderDeploymentStatus();
    renderCustomVersionUI();
  }

  let versionTarget = 'player';
  let versionHistoryCache = { player: [], studio: [] };
  let downloadingCustomVersion = false;

  function pinnedKeyFor(target = versionTarget) {
    return target === 'studio' ? 'pinnedStudioVersion' : 'pinnedPlayerVersion';
  }

  function renderCustomVersionUI() {
    const selTarget = document.getElementById('selVersionTarget');
    const selVer = document.getElementById('selCustomVersion');
    const inp = document.getElementById('inpCustomVersion');
    const status = document.getElementById('customVersionStatus');
    const clearBtn = document.getElementById('clearCustomVersionBtn');
    const dlBtn = document.getElementById('downloadVersionBtn');
    if (!selTarget || !selVer || !inp || !status) return;

    const key = pinnedKeyFor(versionTarget);
    const pinned = (state.deployment[key] || '').trim();
    selTarget.value = versionTarget;
    if (document.activeElement !== inp) inp.value = pinned;

    const list = versionHistoryCache[versionTarget] || [];
    const currentOpts = [
      { value: '', label: '跟随分支最新（自动）' },
      ...list.map(item => ({
        value: item.clientVersionUpload,
        label: `${item.version} · ${item.deployedAt.split(' ')[0]}${item.installed ? '（已安装）' : ''}`
      }))
    ];
    if (pinned && !currentOpts.some(o => o.value === pinned)) {
      currentOpts.splice(1, 0, { value: pinned, label: `${pinned}（手动指定）` });
    }
    const sig = currentOpts.map(o => `${o.value}|${o.label}`).join('\n');
    if (selVer.dataset.sig !== sig) {
      selVer.dataset.sig = sig;
      selVer.querySelectorAll('m3e-option').forEach(el => el.remove());
      for (const opt of currentOpts) {
        const el = document.createElement('m3e-option');
        el.value = opt.value;
        el.textContent = opt.label;
        if (opt.value === pinned) el.selected = true;
        selVer.appendChild(el);
      }
    }
    selVer.value = pinned;

    if (!downloadingCustomVersion) {
      const targetName = versionTarget === 'studio' ? 'Roblox Studio' : 'Roblox Player';
      if (pinned) {
        const matched = list.find(i => i.clientVersionUpload === pinned);
        const label = matched ? `${matched.version}（${pinned}）` : pinned;
        status.textContent = `已为 ${targetName} 锁定版本：${label}，启动时将优先使用此版本`;
      } else {
        status.textContent = `当前 ${targetName} 跟随 ${state.deployment.channel} 分支最新；也可拉取列表或输入 version-xxxxxxxxxxxxxxxx`;
      }
    }
    if (clearBtn) clearBtn.disabled = !pinned || downloadingCustomVersion;
    if (dlBtn) dlBtn.disabled = !pinned || downloadingCustomVersion;
  }

  async function fetchRobloxVersions() {
    if (!isTauri) {
      showSnackbar('请在 Windows 桌面版中拉取历史版本', 'alert');
      return;
    }
    const btn = document.getElementById('fetchVersionsBtn');
    const status = document.getElementById('customVersionStatus');
    if (btn) btn.disabled = true;
    if (status) status.textContent = '正在从社区归档 / Roblox CDN 拉取近期历史版本…';
    try {
      const items = await tauri.call('list_roblox_versions', {
        target: versionTarget,
        channel: state.deployment.channel
      });
      versionHistoryCache[versionTarget] = Array.isArray(items) ? items : [];
      renderCustomVersionUI();
      showSnackbar(`已拉取 ${versionHistoryCache[versionTarget].length} 个历史版本`);
    } catch (error) {
      showSnackbar(`拉取版本列表失败：${error}`, 'alert');
      renderCustomVersionUI();
    } finally {
      if (btn) btn.disabled = false;
    }
  }

  async function downloadCustomRobloxVersion() {
    if (!isTauri) {
      showSnackbar('请在 Windows 桌面版中下载 Roblox 版本', 'alert');
      return;
    }
    const inp = document.getElementById('inpCustomVersion');
    const hash = (inp?.value || '').trim().toLowerCase();
    if (!/^version-[0-9a-f]{16}$/.test(hash)) {
      showSnackbar('请输入有效的版本哈希（格式：version-xxxxxxxxxxxxxxxx）', 'alert');
      return;
    }
    const key = pinnedKeyFor(versionTarget);
    state.deployment[key] = hash;
    const matched = (versionHistoryCache[versionTarget] || []).find(i => i.clientVersionUpload === hash);
    const status = document.getElementById('customVersionStatus');
    downloadingCustomVersion = true;
    renderCustomVersionUI();
    if (status) status.textContent = `正在下载并校验 ${matched?.version || hash}…`;
    try {
      const res = await tauri.call('install_roblox_version', {
        target: versionTarget,
        channel: state.deployment.channel,
        versionHash: hash,
        versionLabel: matched?.version || null
      });
      if (res?.installations && state.capabilities) {
        state.capabilities.installations = res.installations;
      }
      if (matched) matched.installed = true;
      await runOperation('saveConfig', getConfig());
      showSnackbar(`已安装并锁定 ${res?.version || hash}`);
    } catch (error) {
      showSnackbar(`下载指定版本失败：${error}`, 'alert');
    } finally {
      downloadingCustomVersion = false;
      renderCustomVersionUI();
      renderDeploymentStatus();
      updateKPIs();
    }
  }

  function setLaunchProgress(data) {
    if (downloadingCustomVersion) {
      const status = document.getElementById('customVersionStatus');
      if (status && data.title) {
        const pct = typeof data.percent === 'number' ? `${data.percent}% · ` : '';
        status.textContent = `${pct}${data.title}${data.detail ? ' · ' + data.detail : ''}`;
      }
      return;
    }
    if (data.visible === false) return finishLaunch({ started: true });
    splash.progress(data);
  }

  function setLaunching(value) {
    launching = value;
    setUpdateButtonsDisabled(value);
    launchReady = false;
    cancelRequested = false;
    for (const id of ['heroLaunchBtn', 'heroSplitToggle', 'saveAndLaunchBtn', 'resetConfigBtn']) {
      document.getElementById(id).disabled = value;
    }
    updateKPIs();
  }

  async function updatePlayer(channel, { force = false, target = 'player' } = {}) {
    if (launching || splash.active) return;
    if (clientStatus.playerRunning) return showSnackbar('请先关闭 Roblox Player，再重试', 'alert');
    if (target === 'studio' && clientStatus.studioRunning) return showSnackbar('请先关闭 Roblox Studio，再重试', 'alert');
    const name = target === 'studio' ? 'Studio' : 'Player';
    updatingPlayer = true;
    updateTarget = target;
    updateLabel = force ? `正在重装 ${name}` : '正在更新 Player';
    setLaunching(true);
    const opening = splash.begin('update');
    splash.progress({
      pct: 1,
      title: force ? `正在重装 ${name}` : '正在检查 Player 版本',
      sub: `更新渠道 · ${channel}`,
      logLine: force ? `强制重装 ${name} · ${channel}` : `检查 Player 更新 · ${channel}`
    });
    await opening;
    if (cancelRequested) return finishPlayerUpdate({ channel, message: '更新已取消' }, false);
    if (force) await tauri.call('reinstall_roblox', { target, channel });
    else await tauri.call('check_update', { channel });
    if (!updatingPlayer) return;
    launchReady = true;
    if (cancelRequested) void runOperation('stopLaunch');
  }

  function finishPlayerUpdate(payload, success) {
    if (!updatingPlayer) return;
    updatingPlayer = false;
    const name = updateTarget === 'studio' ? 'Studio' : 'Player';
    const { channel, message } = payload;
    const cancelled = !success && message === '更新已取消';
    if (channel === state.deployment.channel) {
      // The one-second disk watcher may still be reporting the old installation.
      const installation = selectedInstallation();
      if (success && installation) installation[updateTarget === 'studio' ? 'studio' : 'player'] = 'installed';
      state.lastUpdateInfo = payload;
    }
    setLaunching(false);
    splash.finish({ success, cancelled, title: success ? `${name} 已就绪` : cancelled ? '更新已取消' : `${name} 更新失败`, sub: message });
    if (success) {
      showSnackbar(message, 'checkCircle');
      void tauri.call('scan_cache').then(items => {
        if (items) window.VStarstrapAPI.setCacheItems(items);
      }).catch(() => {});
    }
  }

  function finishLaunch({ started, error, warnings = [], mode, demo = false }) {
    if (!launching || updatingPlayer) return;
    clearInterval(demoTimer);
    demoTimer = null;
    if (!demo && mode !== 'studio') clearUpdateInfo();
    setLaunching(false);
    const client = mode === 'studio' ? 'Roblox Studio' : 'Roblox Player';
    const cancelled = error === '启动流程已取消';
    const title = demo ? '预览完成' : started ? `${client} 已启动` : cancelled ? '启动已取消' : '启动失败';
    const sub = demo ? '未启动客户端' : started ? warnings.join('；') || '已检测到客户端进程' : error || '未能启动客户端';
    splash.finish({ success: started, cancelled, title, sub });
    if (started && !demo && isTauri) void tauri.call('scan_cache').then(items => {
      if (items) window.VStarstrapAPI.setCacheItems(items);
    }).catch(() => {});
  }

  async function runDemoLaunchPreview() {
    if (launching || splash.active) return;
    setLaunching(true);
    const opening = splash.begin('player', true);
    const steps = [
      [10, '正在检查 Roblox 版本', `更新渠道 · ${state.deployment.channel}`],
      [42, '正在校验客户端组件', '核对清单与数字签名'],
      [74, '正在应用 FastFlags 与字体', `${state.fastFlags.length} 项 FastFlags · ${fontLabel(state)}`],
      [96, '正在启动客户端', '预览不会启动游戏']
    ];
    let index = 0;
    const next = () => {
      if (index === steps.length) return finishLaunch({ started: true, demo: true });
      const [pct, title, sub] = steps[index++];
      splash.progress({ pct, title, sub, logLine: `[预览] ${pct}% · ${title} · ${sub}` });
    };
    next();
    await opening;
    if (launching) demoTimer = setInterval(next, 1600);
  }

  // A launch started outside this window (for example joining a friend from
  // the friends window) still has to open the launch window here. The backend
  // brings this window to the front and emits `launch-requested` right before
  // it starts launching; `launch-result` then finishes the window as usual.
  async function handleExternalLaunch(payload = {}) {
    if (launching || splash.active || state.desktopReady === false) return;
    const mode = payload.mode === 'studio' ? 'studio' : 'player';
    const friend = payload.friend === true;
    setLaunching(true);
    const opening = splash.begin(mode);
    splash.progress({
      pct: 2,
      title: '正在准备启动',
      sub: friend ? '正在加入好友所在的服务器' : '正在检查本地客户端与启动设置',
      logLine: `[VStarstrap] launch ${mode} · ${state.deployment.channel}${friend ? ' · 好友加入' : ''}`
    });
    await opening;
    if (cancelRequested) {
      void runOperation('stopLaunch');
      return finishLaunch({ mode, error: '启动流程已取消' });
    }
    launchReady = true;
  }

  async function triggerLaunch(mode = 'player', extra = {}) {
    if (launching || splash.active || state.desktopReady === false) return;
    if (!isTauri && !handlers.onLaunch) {
      showSnackbar('网页仅供预览，可在启动菜单点击「预览启动窗口」体验效果', 'alert');
      return;
    }
    if (!extra.rejoinJob && !extra.jobId && (mode === 'multi' || (mode === 'player' && state.integrations.multiInstance)) &&
        !await confirmAction('客户端可能拒绝新实例或关闭已有窗口。仍尝试启动吗？')) return;
    if (launching || splash.active) return;
    const config = getConfig();
    const safe = extra.safe === true;
    setLaunching(true);
    const opening = splash.begin(mode);
    splash.progress({
      pct: 2,
      title: safe ? '正在准备安全启动' : '正在准备启动',
      sub: safe ? '本次不加载 FastFlags、叠加层、状态胶囊与自定义字体' : '正在检查本地客户端与启动设置',
      logLine: `[VStarstrap] launch ${mode} · ${state.deployment.channel}${safe ? ' · 安全启动' : ''}`
    });
    await opening;
    if (cancelRequested) return finishLaunch({ mode, error: '启动流程已取消' });
    // The accelerator/proxy check is a visible step of the launch window, so the
    // window appears immediately and the network probe never delays it.
    if (isTauri && mode !== 'studio' && state.integrations.boosterCheck === true) {
      splash.progress({
        pct: 6,
        title: '正在检查加速器与代理',
        sub: '检查常见游戏加速器、系统代理与直连可达性',
        logLine: '[VStarstrap] 检查加速器与代理'
      });
      const status = await invoke('accelerator_status').catch(() => null);
      if (cancelRequested || !launching) return finishLaunch({ mode, error: '启动流程已取消' });
      if (launching && status?.enabled && status.ok === false) {
        splash.progress({
          pct: 6,
          title: '未检测到游戏加速器或代理',
          sub: '无法直接连接 Roblox，可能无法进入游戏',
          logLine: '[VStarstrap] 未检测到加速器或代理，等待确认'
        });
        const proceed = await splash.ask({
          title: '未检测到游戏加速器或代理',
          sub: '无法直接连接 Roblox。可能无法进入游戏，仍要启动吗？',
          confirmLabel: '仍要启动',
          cancelLabel: '取消启动',
          logLine: '[VStarstrap] 已确认继续启动'
        });
        if (!proceed) return finishLaunch({ mode, error: '启动流程已取消' });
      }
    }
    if (!launching || cancelRequested) return;
    if (handlers.onLaunch) launchReady = true;
    await runOperation('launch', { mode, config, ...extra });
    if (handlers.onLaunch && launching) finishLaunch({ mode, started: true });
  }

  async function exportDiagnostics() {
    if (!isTauri) { showSnackbar('请在 VStarstrap 桌面版中导出诊断包', 'alert'); return; }
    const item = document.getElementById('menuExportDiagnostics');
    if (item) item.disabled = true;
    try {
      const path = await invoke('export_diagnostics');
      showSnackbar(`诊断包已导出：${path}`, 'folder');
    } catch (error) {
      showSnackbar(`导出诊断包失败：${error?.message || error}`, 'alert');
    } finally {
      if (item) item.disabled = false;
    }
  }

  function updateLastServerMenu() {
    const item = document.getElementById('menuQuickRejoin');
    if (!item) return;
    const last = normalizeLastServer(state.lastServer);
    item.disabled = !last;
    item.title = last ? `立即重进 ${last.title || '上一次服务器'}` : '还没有可重进的服务器';
  }

  function buildFlagsJson() {
    const obj = Object.create(null);
    state.fastFlags.forEach(f => {
      if ('original' in f) obj[f.name] = f.original;
      else if (f.value === 'True') obj[f.name] = true;
      else if (f.value === 'False') obj[f.name] = false;
      else if (/^-?\d+$/.test(f.value) && Number.isSafeInteger(Number(f.value))) obj[f.name] = Number(f.value);
      else obj[f.name] = f.value;
    });
    return obj;
  }

  function getConfig() {
    return {
      theme: clone(state.theme),
      contrast: state.contrast || 'standard',
      language: state.language || 'zh-CN',
      integrations: clone(state.integrations),
      overlay: clone(state.overlay),
      customApps: clone(state.customApps),
      engine: clone(state.engine),
      fastFlags: buildFlagsJson(),
      mods: clone(state.mods),
      recentGames: clone(state.recentGames),
      font: state.font,
      customFont: clone(state.customFont),
      fontScope: state.fontScope,
      deployment: clone(state.deployment),
      profiles: clone(state.profiles),
      activeProfile: state.activeProfile || '',
      launcherAutoUpdate: state.launcherAutoUpdate !== false,
      trayIcon: state.trayIcon !== false,
      friendsNotify: state.friendsNotify !== false,
      friendsNotifyGameOnly: state.friendsNotifyGameOnly === true,
      friendsNotifyInGameOnly: state.friendsNotifyInGameOnly === true,
      friendsNotifyPinnedOnly: state.friendsNotifyPinnedOnly === true,
      backgrounds: {
        ui: normalizeBackground(state.backgrounds?.ui),
        launch: normalizeBackground(state.backgrounds?.launch)
      },
      audioTools: clone(state.audioTools),
      imageTools: clone(state.imageTools)
    };
  }

  function downloadJsonFile(filename, data) {
    const blob = new Blob([JSON.stringify(data, null, 2) + '\n'], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  function openJsonModal() {
    document.getElementById('jsonModalTextarea').value = JSON.stringify(buildFlagsJson(), null, 2);
    document.getElementById('jsonHint').textContent = '复制可导出配置。应用导入会替换编辑器中的全部项目，保存配置后生效。';
    document.getElementById('jsonModal').showModal();
  }

  async function importFlagsObject(parsed) {
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('请输入由 Flag 名称和值组成的 JSON 对象');
    }
    const entries = Object.entries(parsed);
    if (entries.length > 4096) throw new Error('最多导入 4096 项');
    const invalid = entries.find(([name, value]) =>
      !/^[A-Za-z][A-Za-z0-9_]{0,159}$/.test(name) ||
      !['boolean', 'number', 'string'].includes(typeof value) ||
      (typeof value === 'number' && (!Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value)))) ||
      (typeof value === 'string' && new TextEncoder().encode(value).length > 1024)
    );
    if (invalid) throw new Error(`「${invalid[0].slice(0, 80)}」名称或值无效，请检查格式和长度`);
    const validation = isTauri ? await tauri.call('validate_fast_flags', { mode: 'player', flags: parsed }) : null;
    const currentFlags = buildFlagsJson();
    const unchanged = Object.keys(parsed).length === Object.keys(currentFlags).length &&
      Object.entries(parsed).every(([name, value]) =>
        Object.prototype.hasOwnProperty.call(currentFlags, name) && currentFlags[name] === value
      );
    if (!unchanged) {
      state.fastFlags = flagsToRows(parsed);
      flagsEdited();
    }
    const rejected = validation?.rejected?.length;
    showSnackbar(`已导入 ${entries.length} 项${rejected ? `，其中 ${rejected} 项格式无效` : ''}`);
  }

  function bindWindowChrome() {
    if (!isTauri) return;
    const appWindow = getCurrentWindow();
    const maximize = document.getElementById('windowMaximizeBtn');
    const icon = maximize.querySelector('[data-ico]');
    const reportError = error => showSnackbar(`窗口操作失败：${error?.message || error}`, 'alert');

    async function syncMaximizeButton() {
      const maximized = await appWindow.isMaximized();
      document.documentElement.classList.toggle('maximized', maximized);
      const name = maximized ? 'windowRestore' : 'windowMaximize';
      if (icon.dataset.ico === name) return;
      icon.dataset.ico = name;
      icon.innerHTML = svgIcon(name);
      maximize.setAttribute('aria-label', maximized ? '还原' : '最大化');
    }

    document.getElementById('windowMinimizeBtn').addEventListener('click', () => appWindow.minimize().catch(reportError));
    maximize.addEventListener('click', () => appWindow.toggleMaximize().catch(reportError));
    document.getElementById('windowCloseBtn').addEventListener('click', () => appWindow.close().catch(reportError));
    document.getElementById('windowControls').hidden = false;

    // Also cover double-clicks on the drag region and OS window shortcuts.
    window.addEventListener('resize', () => syncMaximizeButton().catch(reportError));
    void syncMaximizeButton().catch(reportError);
  }

  let appUpdateBusy = false;
  let retryTimer;
  let retryDelay = 60_000;
  const appCheck = document.getElementById('checkAppUpdateBtn');
  const appRestart = document.getElementById('installAppUpdateBtn');
  const appStatus = document.getElementById('appUpdateStatusLine');
  const appPill = document.getElementById('appVersionPill');
  appPill.textContent = `v${appVersion}`;

  function retryAppUpdate() {
    if (state.launcherAutoUpdate === false) return;
    retryTimer = setTimeout(() => void checkAppUpdate(true), retryDelay);
    retryDelay = Math.min(15 * 60_000, retryDelay * 2);
  }

  async function checkAppUpdate(silent = false) {
    if (appUpdateBusy || !appRestart.hidden) return;
    if (!isTauri || !state.desktopReady) {
      if (!silent) showSnackbar('请在 VStarstrap 桌面版中检查更新', 'alert');
      return;
    }
    clearTimeout(retryTimer);
    appUpdateBusy = appCheck.disabled = true;
    appStatus.textContent = '正在检查启动器更新…';
    try {
      // Rust selects the release and keeps the verified installer until exit.
      const { release, staged, managed } = await tauri.call('check_app_update');
      appPill.textContent = `v${release.currentVersion}`;
      if (staged) {
        appStatus.textContent = `v${release.latestVersion} 已就绪，退出 VStarstrap 时自动安装。`;
        appCheck.hidden = true;
        appRestart.hidden = false;
        if (!launching) showSnackbar(appStatus.textContent, 'checkCircle');
      } else if (!release.updateAvailable) {
        appStatus.textContent = state.launcherAutoUpdate === false ? '已是最新版本。自动更新已关闭，可随时手动检查。' : '已是最新版本。下次打开时自动检查。';
        if (!silent) showSnackbar('VStarstrap 已是最新版本', 'checkCircle');
        retryDelay = 60_000;
      } else if (!managed) {
        appStatus.textContent = `发现 v${release.latestVersion}。当前副本未登记安装，不会自动替换。`;
      } else {
        appStatus.textContent = state.launcherAutoUpdate === false ? `v${release.latestVersion} 安装包尚未就绪，请稍后手动重试。` : `v${release.latestVersion} 安装包尚未就绪，稍后自动重试。`;
        retryAppUpdate();
      }
    } catch (error) {
      appStatus.textContent = state.launcherAutoUpdate === false
        ? `启动器更新失败：${error?.message || error}`
        : `启动器更新失败，稍后自动重试：${error?.message || error}`;
      if (!silent) showSnackbar(appStatus.textContent, 'alert');
      retryAppUpdate();
    } finally {
      document.getElementById('appUpdateProgress').hidden = true;
      appUpdateBusy = appCheck.disabled = false;
    }
  }

  async function installAppUpdate() {
    if (appUpdateBusy || appRestart.hidden || launching || splash.active) return;
    if (state.dirty) return showSnackbar('请先保存设置，再重启更新', 'alert');
    appUpdateBusy = appRestart.disabled = true;
    try {
      await tauri.call('restart_for_update');
    } catch (error) {
      appUpdateBusy = appRestart.disabled = false;
      showSnackbar(error?.message || String(error), 'alert');
    }
  }

  const appVersionsBtn = document.getElementById('appVersionsBtn');
  const appVersionsDialog = document.getElementById('appVersionsDialog');
  const appVersionsList = document.getElementById('appVersionsList');
  const appVersionsStatus = document.getElementById('appVersionsStatus');

  function formatReleaseDate(iso) {
    if (!iso) return '';
    const date = new Date(iso);
    return Number.isNaN(date.getTime()) ? '' : date.toLocaleDateString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' });
  }

  function formatReleaseSize(bytes) {
    return Number.isFinite(bytes) && bytes > 0 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : '';
  }

  function setVersionButtonsDisabled(disabled) {
    appVersionsDialog.querySelectorAll('[data-version-action]').forEach(el => {
      if (disabled) el.setAttribute('disabled', '');
      else if (el.dataset.versionInstallable === '1') el.removeAttribute('disabled');
    });
  }

  function renderAppVersions(versions) {
    if (!versions.length) {
      appVersionsList.innerHTML = '<div class="empty-block"><div class="item-desc">GitHub 上还没有可用的发布版本。</div></div>';
      return;
    }
    appVersionsList.innerHTML = versions.map(item => {
      const tags = [
        item.current ? '<span class="version-tag current">当前</span>' : '',
        item.newer ? '<span class="version-tag newer">新版本</span>' : '',
        item.older ? '<span class="version-tag older">旧版本</span>' : '',
        item.prerelease ? '<span class="version-tag pre">预发布</span>' : ''
      ].join('');
      const meta = [formatReleaseDate(item.publishedAt), formatReleaseSize(item.size)].filter(Boolean).join(' · ');
      const label = item.older ? '降级' : item.current ? '重新安装' : '升级';
      const variant = item.older ? 'outlined' : item.current ? 'tonal' : 'filled';
      return `<div class="version-row" role="listitem">
        <div class="version-copy">
          <div class="version-head"><span class="version-name">v${escapeHTML(item.version)}</span>${tags}</div>
          <div class="item-desc">${escapeHTML(meta || '发布时间未知')}</div>
        </div>
        <m3e-button variant="${variant}" data-version-action="${escapeHTML(item.version)}" data-version-relation="${item.older ? 'older' : item.current ? 'current' : 'newer'}" data-version-installable="${item.installer ? '1' : '0'}"${item.installer ? '' : ' disabled'}>
          ${item.installer ? label : '无安装包'}
        </m3e-button>
      </div>`;
    }).join('');
  }

  async function openAppVersions() {
    if (!isTauri || !state.desktopReady) { showSnackbar('请在 VStarstrap 桌面版中选择版本', 'alert'); return; }
    if (!appVersionsDialog.open) appVersionsDialog.showModal();
    appVersionsList.innerHTML = '<div class="empty-block"><div class="item-desc">正在读取版本列表…</div></div>';
    appVersionsStatus.textContent = '';
    try {
      const { versions } = await tauri.call('list_app_versions');
      renderAppVersions(Array.isArray(versions) ? versions : []);
    } catch (error) {
      appVersionsList.innerHTML = '';
      appVersionsStatus.textContent = `读取版本列表失败：${error?.message || error}`;
    }
  }

  async function installSelectedVersion(button) {
    if (appUpdateBusy || button.hasAttribute('disabled')) return;
    const version = button.dataset.versionAction;
    const relation = button.dataset.versionRelation;
    if (!version) return;
    if (relation === 'older') {
      const ok = await confirmAction(`降级到 v${version} 可能导致配置不兼容、功能异常或运行不稳定，确定继续吗？`);
      if (!ok) return;
    }
    appUpdateBusy = true;
    setVersionButtonsDisabled(true);
    appVersionsStatus.textContent = `正在获取 v${version} 安装包…`;
    appStatus.textContent = `正在下载 v${version} 安装包…`;
    try {
      const { release, staged, managed } = await tauri.call('stage_app_update', { version });
      appPill.textContent = `v${release.currentVersion}`;
      if (staged) {
        appStatus.textContent = `v${release.latestVersion} 已就绪，退出 VStarstrap 时自动安装。`;
        appCheck.hidden = true;
        appRestart.hidden = false;
        appVersionsDialog.close();
        showSnackbar(appStatus.textContent, 'checkCircle');
      } else if (!managed) {
        appStatus.textContent = '当前副本未通过 VStarstrap 安装程序安装，无法自动切换版本。';
        appVersionsStatus.textContent = appStatus.textContent;
        showSnackbar(appStatus.textContent, 'alert');
      } else {
        appStatus.textContent = `v${release.latestVersion} 安装包尚未就绪，请稍后重试。`;
        appVersionsStatus.textContent = appStatus.textContent;
      }
    } catch (error) {
      const message = error?.message || String(error);
      appStatus.textContent = `切换启动器版本失败：${message}`;
      appVersionsStatus.textContent = appStatus.textContent;
    } finally {
      appUpdateBusy = false;
      setVersionButtonsDisabled(false);
    }
  }

  function bindEvents() {
    bindWindowChrome();
    overlay.bind();
    void bindLinker(isTauri);
    document.querySelectorAll('#desktopNav .rail-item, #mobileNav .mobile-btn').forEach(btn => {
      btn.addEventListener('click', () => switchPage(btn.dataset.page));
    });
    document.querySelectorAll('.shape-tile[data-jump]').forEach(b => {
      b.addEventListener('click', () => switchPage(b.dataset.jump));
    });

    function toggleRail() {
      state.sidebarCollapsed = !state.sidebarCollapsed;
      document.getElementById('navRail').classList.toggle('collapsed', state.sidebarCollapsed);
      document.getElementById('collapseIcon').innerHTML = svgIcon(state.sidebarCollapsed ? 'panelLeftOpen' : 'panelLeftClose');
    }
    document.getElementById('brandToggleBtn').addEventListener('click', toggleRail);
    document.getElementById('collapseRailBtn').addEventListener('click', toggleRail);

    document.getElementById('quickThemeBtn').addEventListener('click', () => {
      const next = effectiveScheme() === 'light' ? 'dark' : 'light';
      state.theme.scheme = next;
      state.theme.followSystem = false;
      applyTheme();
      markDirty(true);
    });

    // Keyboard shortcut: Ctrl+S / Cmd+S to save
    document.addEventListener('keydown', e => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') {
        e.preventDefault();
        if (!splash.active) void runOperation('saveConfig', getConfig());
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        openCommandPalette();
      }
    });

    // Hero Launch + Split Button Menu
    document.getElementById('heroLaunchBtn').addEventListener('click', () => triggerLaunch('player'));
    document.getElementById('menuLaunchStudio').addEventListener('click', () => triggerLaunch('studio'));
    document.getElementById('menuLaunchMulti').addEventListener('click', () => triggerLaunch('multi'));
    document.getElementById('menuCheckUpdate').addEventListener('click', () => void runOperation('checkUpdate', state.deployment.channel));
    for (const [id, target, name] of [['menuReinstallPlayer', 'player', 'Roblox Player'], ['menuReinstallStudio', 'studio', 'Roblox Studio']]) {
      document.getElementById(id).addEventListener('click', async () => {
        if (launching || splash.active) return;
        const running = target === 'studio' ? clientStatus.studioRunning : clientStatus.playerRunning;
        if (running) return showSnackbar(`请先关闭 ${name}，再重试`, 'alert');
        if (await confirmAction(`将重新下载并覆盖安装 ${state.deployment.channel} 渠道的 ${name}，可能需要数分钟并消耗较多流量。确定继续吗？`)) {
          void updatePlayer(state.deployment.channel, { force: true, target });
        }
      });
    }
    document.getElementById('menuDemoLaunch').addEventListener('click', runDemoLaunchPreview);
    document.getElementById('menuQuickRejoin').addEventListener('click', () => {
      const last = normalizeLastServer(state.lastServer);
      if (!last) { showSnackbar('还没有可重进的服务器，先玩一局吧', 'alert'); return; }
      const extra = { gameId: last.placeId };
      if (last.jobId) extra.jobId = last.jobId;
      void triggerLaunch('player', extra);
    });
    document.getElementById('menuSafeLaunch').addEventListener('click', () => { void triggerLaunch('player', { safe: true }); });
    document.getElementById('menuExportDiagnostics').addEventListener('click', () => { void exportDiagnostics(); });
    document.getElementById('previewSplashBtn').addEventListener('click', runDemoLaunchPreview);
    document.getElementById('checkUpdatePageBtn').addEventListener('click', () => void runOperation('checkUpdate', state.deployment.channel));
    appCheck.addEventListener('click', () => void checkAppUpdate(false));
    appRestart.addEventListener('click', () => void installAppUpdate());
    appVersionsBtn.addEventListener('click', () => void openAppVersions());
    appVersionsList.addEventListener('click', event => {
      const btn = event.target.closest('[data-version-action]');
      if (btn) void installSelectedVersion(btn);
    });

    // Quick Place ID Join & Pin
    const placeInput = document.getElementById('quickPlaceInput');
    function handleQuickJoin() {
      const parsed = parsePlaceInput(placeInput.value);
      if (!parsed) { showSnackbar('请输入有效的 Place ID 或 Roblox 体验链接', 'alert'); return; }
      void triggerLaunch('player', { gameId: parsed.id });
    }
    document.getElementById('quickJoinBtn').addEventListener('click', handleQuickJoin);
    placeInput.addEventListener('keydown', e => { if (e.key === 'Enter') handleQuickJoin(); });
    document.getElementById('pinPlaceBtn').addEventListener('click', () => {
      const parsed = parsePlaceInput(placeInput.value);
      if (!parsed) { showSnackbar('请先输入有效的 Place ID 或体验链接再收藏', 'alert'); return; }
      if (state.pinnedPlaces.some(p => p.id === parsed.id)) {
        showSnackbar('该体验已在收藏列表中');
        return;
      }
      state.pinnedPlaces.unshift(parsed);
      state.pinnedPlaces = state.pinnedPlaces.slice(0, 12);
      savePinnedPlaces();
      renderPinnedPlaces();
      placeInput.value = '';
      showSnackbar(`已收藏 ${parsed.label}`);
    });

    document.getElementById('clearHistoryBtn').addEventListener('click', async () => {
      if (state.recentGames.length && await confirmAction('清空所有本地游玩记录？')) await runOperation('clearHistory');
    });

    document.getElementById('clearGameHistoryBtn').addEventListener('click', async () => {
      if (!(state.gameHistory.length || state.gameStats.length)) return;
      if (!isTauri) return showSnackbar('请在 VStarstrap 桌面版中使用此功能', 'alert');
      if (!await confirmAction('清空全部游戏历史与统计？此操作无法撤销。')) return;
      try {
        await tauri.call('clear_game_history');
        state.gameHistory = [];
        state.gameStats = [];
        renderGameHistory();
        showSnackbar('已清空游戏历史与统计');
      } catch (error) {
        showSnackbar(`清空历史失败：${error?.message || error}`, 'alert');
      }
    });
    document.getElementById('selPerfSession')?.addEventListener('change', e => {
      perfSessionKey = e.target.value || '';
      renderPerfReport();
    });

    // Integrations switches
    document.getElementById('hudTrackingGuide').addEventListener('click', () => {
      const control = document.getElementById('swActivityTracking');
      control.scrollIntoView({ block: 'center' });
      control.focus({ preventScroll: true });
    });
    [['swActivityTracking', 'activityTracking'], ['swServerLocation', 'serverLocation'],
     ['swDiscordRpc', 'discordRpc'], ['swDiscordJoin', 'discordJoin'], ['swMultiInstance', 'multiInstance'],
     ['swBoosterCheck', 'boosterCheck']]
      .forEach(([id, key]) => {
        document.getElementById(id).addEventListener('change', e => {
          state.integrations[key] = getSwitchState(e.target);
          if (key === 'discordJoin' && state.integrations.discordJoin) state.integrations.discordRpc = true;
          if (state.integrations.serverLocation || state.integrations.discordRpc) state.integrations.activityTracking = true;
          if (key === 'activityTracking' && !getSwitchState(e.target)) {
            state.integrations.activityTracking = false;
            state.integrations.serverLocation = false;
            state.integrations.discordRpc = false;
            state.integrations.discordJoin = false;
          }
          if (key === 'discordRpc' && !state.integrations.discordRpc) state.integrations.discordJoin = false;
          syncControls();
          updateKPIs();
          markDirty(true);
          void configureActivityRuntime();
        });
      });

    document.getElementById('copyJoinLinkBtn').addEventListener('click', async () => {
      if (!joinStatus?.url || !state.integrations.discordJoin) return;
      try {
        await navigator.clipboard.writeText(joinStatus.url);
        showSnackbar('已复制当前服务器的加入链接');
      } catch {
        showSnackbar('无法写入剪贴板，请重试', 'alert');
      }
    });
    document.getElementById('discordAppId').addEventListener('input', e => {
      state.integrations.discordAppId = e.target.value.trim();
      validateDiscordAppIdUI();
      joinStatus = null;
      renderJoinStatus();
      markDirty(true);
    });
    document.getElementById('discordAppId').addEventListener('change', () => void configureActivityRuntime());

    document.getElementById('chooseAppBtn').addEventListener('click', async () => {
      if (!isTauri) return showSnackbar('请在桌面版选择本地程序', 'alert');
      try {
        const path = await open({ multiple: false, filters: [{ name: translateText('Windows 程序'), extensions: ['exe'] }] });
        if (!path) return;
        document.getElementById('customAppPath').value = path;
        document.getElementById('customAppName').value ||= path.split(/[\\/]/).pop().replace(/\.exe$/i, '');
      } catch (error) { showSnackbar(String(error), 'alert'); }
    });
    document.getElementById('addCustomAppBtn').addEventListener('click', async () => {
      const n = document.getElementById('customAppName');
      const p = document.getElementById('customAppPath');
      if (!n.value.trim() || !p.value.trim()) { showSnackbar('请填写名称与路径', 'alert'); return; }
      const path = p.value.trim().replace(/^"(.*)"$/, '$1');
      if (!/^[a-z]:[\\/][^"<>|:*?]+\.exe$/i.test(path)) return showSnackbar('请选择本机 .exe 文件，不能附加命令或参数', 'alert');
      if (state.customApps.some(item => item.path.toLowerCase() === path.toLowerCase())) return showSnackbar('该程序已经添加', 'alert');
      if (!await confirmAction(`每次启动客户端时也将运行以下程序，请仅添加可信文件：\n${path}`)) return;
      state.customApps.unshift({ id: 'app-' + Date.now(), name: n.value.trim(), path, enabled: true });
      n.value = ''; p.value = '';
      renderCustomApps();
      markDirty(true);
      showSnackbar('已添加集成');
    });

    // Engine One-Click Presets
    document.querySelectorAll('#enginePresetGrid .preset-tile').forEach(tile => {
      tile.addEventListener('click', () => applyEnginePreset(tile.dataset.enginePreset));
    });

    // Official M3E Slider for FPS
    const fpsSlider = document.getElementById('fpsSlider');
    const fpsThumb = document.getElementById('fpsSliderThumb');
    function onFpsSliderEvent() {
      const val = Number(fpsThumb?.value ?? 0);
      if (Number.isNaN(val) || val === state.engine.fps) return;
      state.engine.fps = Math.max(0, Math.min(360, Math.round(val)));
      syncFpsSlider(state.engine.fps);
      updateKPIs();
      markDirty(true);
    }
    fpsSlider.addEventListener('input', onFpsSliderEvent);
    fpsSlider.addEventListener('change', onFpsSliderEvent);
    fpsThumb.addEventListener('input', onFpsSliderEvent);
    fpsThumb.addEventListener('change', onFpsSliderEvent);

    document.querySelectorAll('#fpsPresetChips m3e-button-segment').forEach(btn => {
      btn.addEventListener('change', () => {
        if (!btn.checked) return;
        state.engine.fps = Number(btn.dataset.fps);
        syncControls();
        updateKPIs();
        markDirty(true);
      });
    });

    ['selRenderer', 'selLighting', 'selTexture', 'selMsaa'].forEach(id => {
      document.getElementById(id).addEventListener('change', e => {
        const k = id === 'selRenderer' ? 'renderer' : id === 'selLighting' ? 'lighting' : id === 'selTexture' ? 'texture' : 'msaa';
        state.engine[k] = e.target.value;
        syncEngineToFlags(k);
        renderFastFlags();
        updateKPIs();
        markDirty(true);
      });
    });
    document.getElementById('swDisableShadows').addEventListener('change', e => {
      state.engine.disableShadows = getSwitchState(e.target);
      syncEngineToFlags('disableShadows');
      renderFastFlags();
      updateKPIs();
      markDirty(true);
    });
    document.getElementById('swDisableAltEnter').addEventListener('change', e => {
      state.engine.disableAltEnter = getSwitchState(e.target);
      syncEngineToFlags('disableAltEnter');
      renderFastFlags();
      updateKPIs();
      markDirty(true);
    });
    document.getElementById('swDisableDpi').addEventListener('change', e => {
      if (getSwitchState(e.target)) upsertFastFlag(dpiScaleKey, 'True', 'ui');
      else removeFastFlags([dpiScaleKey]);
      flagsEdited();
    });
    document.getElementById('swReduceGrass').addEventListener('change', e => {
      if (getSwitchState(e.target)) {
        upsertFastFlag('FIntFRMMaxGrassDistance', '0', 'render');
        upsertFastFlag('FIntFRMMinGrassDistance', '0', 'render');
        upsertFastFlag('FIntGrassMovementReducedMotionFactor', '0', 'render');
      } else {
        removeFastFlags(grassKeys);
      }
      flagsEdited();
    });
    document.getElementById('swGraySky').addEventListener('change', e => {
      if (getSwitchState(e.target)) upsertFastFlag(graySkyKey, 'True', 'render');
      else removeFastFlags([graySkyKey]);
      flagsEdited();
    });

    // FastFlags Quick Allowlist Chips
    document.querySelectorAll('#quickFlagChips m3e-filter-chip').forEach(chip => {
      chip.addEventListener('change', () => {
        const name = chip.dataset.quickFlag;
        const val = chip.dataset.quickVal;
        if (chip.selected) upsertFastFlag(name, val, inferFlagCategory(name));
        else removeFastFlags([name]);
        flagsEdited();
      });
    });

    // FastFlags Search, Filter, Add, Clear, File Import/Export
    const ffSearchInput = document.getElementById('ffSearchInput');
    ffSearchInput.addEventListener('input', e => { state.ffSearch = e.target.value; renderFastFlags(); });
    document.getElementById('ffSearchBar').addEventListener('clear', () => { state.ffSearch = ''; renderFastFlags(); });

    document.querySelectorAll('#ffFilterChips m3e-button-segment').forEach(btn => {
      btn.addEventListener('change', () => {
        if (!btn.checked) return;
        state.ffCategory = btn.dataset.cat;
        selectSegment('ffFilterChips', segment => segment === btn);
        renderFastFlags();
      });
    });
    document.getElementById('addFlagBtn').addEventListener('click', () => {
      const n = document.getElementById('newFlagName');
      const v = document.getElementById('newFlagValue');
      if (!n.value.trim() || !v.value.trim()) { showSnackbar('请填写 Flag 名称和值', 'alert'); return; }
      if (!/^[A-Za-z][A-Za-z0-9_]{0,159}$/.test(n.value.trim()) || new TextEncoder().encode(v.value.trim()).length > 1024) {
        return showSnackbar('名称须以字母开头，仅含字母、数字、下划线，值不超过 1024 字节', 'alert');
      }
      if (state.fastFlags.length >= 4096 && !state.fastFlags.some(f => f.name === n.value.trim())) return showSnackbar('最多添加 4096 项', 'alert');
      upsertFastFlag(n.value.trim(), v.value.trim(), inferFlagCategory(n.value.trim()));
      n.value = ''; v.value = '';
      flagsEdited();
      showSnackbar('已添加 FastFlag');
    });

    document.getElementById('clearAllFlagsBtn').addEventListener('click', async () => {
      if (!state.fastFlags.length) return;
      if (!await confirmAction(`确定清空全部 ${state.fastFlags.length} 项 FastFlags？`)) return;
      state.fastFlags = [];
      flagsEdited();
      showSnackbar('已清空全部 FastFlags', 'trash');
    });

    const flagsFileInput = document.getElementById('flagsFileInput');
    // WebView2 does not open the file chooser of <input type="file"> in this
    // window, so imports use the native dialog plugin plus a Rust file read.
    async function readPickedText(filters) {
      const path = await open({ multiple: false, filters });
      if (!path) return null;
      const bytes = await invoke('read_chosen_file', { path, maxBytes: 8 * 1024 * 1024 });
      return new TextDecoder().decode(bytes).replace(/^\uFEFF/, '');
    }
    document.getElementById('importFlagsFileBtn').addEventListener('click', async () => {
      if (!isTauri) { flagsFileInput.click(); return; }
      try {
        const text = await readPickedText([{ name: 'FastFlags JSON', extensions: ['json'] }]);
        if (text === null) return;
        await importFlagsObject(JSON.parse(text));
      } catch (error) {
        showSnackbar(error instanceof SyntaxError ? 'JSON 文件语法无效' : String(error.message || error), 'alert');
      }
    });
    flagsFileInput.addEventListener('change', async () => {
      const file = flagsFileInput.files?.[0];
      flagsFileInput.value = '';
      if (!file) return;
      try {
        const parsed = JSON.parse(await file.text());
        await importFlagsObject(parsed);
      } catch (error) {
        showSnackbar(error instanceof SyntaxError ? 'JSON 文件语法无效' : String(error.message || error), 'alert');
      }
    });
    document.getElementById('exportFlagsFileBtn').addEventListener('click', () => {
      downloadJsonFile('ClientAppSettings.json', buildFlagsJson());
      showSnackbar('已导出 ClientAppSettings.json');
    });

    // Mods
    document.getElementById('modsSearchInput').addEventListener('input', e => {
      state.modsSearch = e.target.value;
      renderMods();
    });
    document.getElementById('modsSearchBar').addEventListener('clear', () => {
      state.modsSearch = '';
      renderMods();
    });

    // Appearance
    document.querySelectorAll('#seedSwatches .swatch-tile').forEach(btn => {
      btn.addEventListener('click', () => { state.theme.color = btn.dataset.color; applyTheme(); markDirty(true); });
    });
    document.getElementById('customSeedPicker').addEventListener('input', e => {
      state.theme.color = e.target.value;
      applyTheme();
      markDirty(true);
    });
    document.querySelectorAll('#schemeChips m3e-button-segment').forEach(btn => {
      btn.addEventListener('change', () => {
        if (!btn.checked) return;
        state.theme.scheme = btn.dataset.scheme;
        state.theme.followSystem = false;
        applyTheme();
        markDirty(true);
      });
    });
    document.getElementById('swFollowSystem')?.addEventListener('change', e => {
      state.theme.followSystem = getSwitchState(e.target);
      applyTheme();
      markDirty(true);
      showSnackbar(state.theme.followSystem
        ? `已跟随系统：当前为${systemScheme() === 'light' ? '浅色' : '深色'}`
        : '已关闭跟随系统，使用手动选择的明暗模式');
    });
    document.querySelectorAll('#contrastChips m3e-button-segment').forEach(btn => {
      btn.addEventListener('change', () => {
        if (!btn.checked) return;
        state.contrast = btn.dataset.contrast;
        try { localStorage.setItem('vstarstrap_contrast_v1', state.contrast); } catch (_) {}
        applyTheme();
      });
    });
    document.getElementById('selThemeVariant').addEventListener('change', e => {
      state.theme.variant = e.target.value;
      applyTheme();
      markDirty(true);
    });
    document.getElementById('selLanguage')?.addEventListener('change', e => {
      const value = ['zh-CN', 'zh-TW', 'en'].includes(e.target.value) ? e.target.value : 'zh-CN';
      state.language = value;
      setLanguage(value);
      applyTheme();
      void runOperation('saveConfig', getConfig());
    });
    document.getElementById('swExpressiveMotion').addEventListener('change', e => {
      state.theme.expressiveMotion = getSwitchState(e.target);
      applyTheme();
      markDirty(true);
    });
    document.querySelectorAll('#splashStyleChips m3e-button-segment').forEach(btn => {
      btn.addEventListener('change', () => { if (!btn.checked) return; state.theme.splashStyle = btn.dataset.style; applyTheme(); markDirty(true); });
    });

    // Deployment & Cache
    document.getElementById('selChannel').addEventListener('change', e => {
      state.deployment.channel = e.target.value;
      clearUpdateInfo();
      updateKPIs();
      markDirty(true);
      showSnackbar(`已切换渠道至 ${state.deployment.channel}`);
    });
    document.getElementById('swAutoUpdate').addEventListener('change', e => {
      state.deployment.autoUpdate = getSwitchState(e.target);
      markDirty(true);
    });
    document.getElementById('swAppAutoUpdate').addEventListener('change', e => {
      state.launcherAutoUpdate = getSwitchState(e.target);
      if (!state.launcherAutoUpdate) {
        clearTimeout(retryTimer);
        if (!appUpdateBusy && appRestart.hidden) appStatus.textContent = '自动更新已关闭，可随时手动检查启动器更新。';
      } else if (!appUpdateBusy && appRestart.hidden) {
        void checkAppUpdate(true);
      }
      markDirty(true);
    });
    document.getElementById('fetchVersionsBtn')?.addEventListener('click', () => void fetchRobloxVersions());
    document.getElementById('swTrayIcon')?.addEventListener('change', e => {
      state.trayIcon = getSwitchState(e.target);
      if (isTauri) {
        void tauri.call('apply_tray', { enabled: state.trayIcon }).catch(error => showSnackbar(`无法切换托盘图标：${error}`, 'alert'));
      }
      showSnackbar(state.trayIcon ? '已启用系统托盘图标，关闭主窗口时将最小化到托盘' : '已关闭系统托盘图标，关闭主窗口时将直接退出');
      markDirty(true);
    });
    const pushFriendNotify = () => {
      if (!isTauri) return;
      void tauri.call('apply_friend_notify', {
        notify: state.friendsNotify !== false,
        gameOnly: state.friendsNotifyGameOnly === true,
        inGameOnly: state.friendsNotifyInGameOnly === true,
        pinnedOnly: state.friendsNotifyPinnedOnly === true
      }).catch(error => showSnackbar(`无法应用好友通知设置：${error}`, 'alert'));
    };
    document.getElementById('swFriendNotify')?.addEventListener('change', e => {
      state.friendsNotify = getSwitchState(e.target);
      syncFriendNotifyControls();
      pushFriendNotify();
      markDirty(true);
    });
    document.getElementById('swFriendNotifyGameOnly')?.addEventListener('change', e => {
      state.friendsNotifyGameOnly = getSwitchState(e.target);
      pushFriendNotify();
      markDirty(true);
    });
    document.getElementById('swFriendNotifyInGameOnly')?.addEventListener('change', e => {
      state.friendsNotifyInGameOnly = getSwitchState(e.target);
      pushFriendNotify();
      markDirty(true);
    });
    document.getElementById('swFriendNotifyPinnedOnly')?.addEventListener('change', e => {
      state.friendsNotifyPinnedOnly = getSwitchState(e.target);
      pushFriendNotify();
      markDirty(true);
    });
    document.getElementById('previewFriendNotifyBtn')?.addEventListener('click', () => {
      if (!isTauri) {
        showSnackbar('请在 VStarstrap 桌面版中预览通知', 'alert');
        return;
      }
      void tauri.call('preview_friend_notification').catch(error => showSnackbar(`无法预览通知：${error}`, 'alert'));
    });
    document.getElementById('selVersionTarget')?.addEventListener('change', e => {
      versionTarget = e.target.value === 'studio' ? 'studio' : 'player';
      renderCustomVersionUI();
    });
    document.getElementById('selCustomVersion')?.addEventListener('change', e => {
      state.deployment[pinnedKeyFor()] = (e.target.value || '').trim().toLowerCase();
      markDirty(true);
      renderCustomVersionUI();
    });
    document.getElementById('inpCustomVersion')?.addEventListener('input', e => {
      state.deployment[pinnedKeyFor()] = e.target.value.trim().toLowerCase();
      markDirty(true);
      const dlBtn = document.getElementById('downloadVersionBtn');
      const clearBtn = document.getElementById('clearCustomVersionBtn');
      const hasVal = Boolean(state.deployment[pinnedKeyFor()]);
      if (dlBtn) dlBtn.disabled = !hasVal || downloadingCustomVersion;
      if (clearBtn) clearBtn.disabled = !hasVal || downloadingCustomVersion;
    });
    document.getElementById('clearCustomVersionBtn')?.addEventListener('click', () => {
      state.deployment[pinnedKeyFor()] = '';
      markDirty(true);
      renderCustomVersionUI();
      showSnackbar('已恢复为跟随分支最新版本');
    });
    document.getElementById('downloadVersionBtn')?.addEventListener('click', () => void downloadCustomRobloxVersion());
    document.getElementById('cleanCacheBtn').addEventListener('click', () => {
      void runOperation('cleanCache', state.cacheItems.filter(c => c.selected));
    });
    document.getElementById('rescanCacheBtn').addEventListener('click', () => {
      void runOperation('scanCache');
    });

    // Full Config Backup & Restore
    const fullConfigFileInput = document.getElementById('fullConfigFileInput');
    document.getElementById('exportFullConfigBtn').addEventListener('click', () => {
      const backup = getConfig();
      backup.customApps = []; // Never export machine-specific local exe paths
      downloadJsonFile('vstarstrap-backup.json', backup);
      showSnackbar('已导出完整配置备份');
    });
    document.getElementById('importFullConfigBtn').addEventListener('click', async () => {
      if (!isTauri) { fullConfigFileInput.click(); return; }
      try {
        const text = await readPickedText([{ name: translateText('VStarstrap 配置备份'), extensions: ['json'] }]);
        if (text === null) return;
        applyFullConfigBackup(JSON.parse(text));
      } catch (error) {
        showSnackbar(error instanceof SyntaxError ? '备份文件 JSON 语法无效' : String(error.message || error), 'alert');
      }
    });
    fullConfigFileInput.addEventListener('change', async () => {
      const file = fullConfigFileInput.files?.[0];
      fullConfigFileInput.value = '';
      if (!file) return;
      try {
        applyFullConfigBackup(JSON.parse(await file.text()));
      } catch (error) {
        showSnackbar(error instanceof SyntaxError ? '备份文件 JSON 语法无效' : String(error.message || error), 'alert');
      }
    });

    function applyFullConfigBackup(parsed) {
      if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error('备份文件格式无效');
      const next = hydrateState({
        theme: parsed.theme,
        contrast: parsed.contrast,
        integrations: parsed.integrations,
        overlay: parsed.overlay,
        engine: parsed.engine,
        fastFlags: parsed.fastFlags,
        font: parsed.font,
        fontScope: parsed.fontScope,
        customFont: parsed.customFont,
        deployment: parsed.deployment,
        profiles: parsed.profiles,
        activeProfile: parsed.activeProfile
      });
      state.theme = next.theme;
      state.contrast = next.contrast;
      state.integrations = next.integrations;
      state.overlay = next.overlay;
      state.engine = next.engine;
      state.fastFlags = next.fastFlags;
      state.font = next.font;
      state.fontScope = next.fontScope;
      state.customFont = next.customFont;
      state.deployment = next.deployment;
      state.profiles = next.profiles;
      state.activeProfile = next.activeProfile;
      clearUpdateInfo();
      initRender();
      markDirty(true);
      showSnackbar('已导入配置备份，点击「保存配置」生效');
    }

    document.getElementById('rescanModsBtn').addEventListener('click', () => { void runOperation('scanMods'); });
    document.getElementById('openModsFolderBtn').addEventListener('click', () => { void runOperation('openModsFolder'); });
    document.getElementById('importModBtn').addEventListener('click', () => { void runOperation('importMod'); });

    document.getElementById('saveConfigBtn').addEventListener('click', () => void runOperation('saveConfig', getConfig()));
    document.getElementById('saveAndLaunchBtn').addEventListener('click', () => void triggerLaunch('player'));
    document.getElementById('resetConfigBtn').addEventListener('click', async () => {
      if (!await confirmAction('重置并保存所有设置？保留本地游玩记录和已导入文件，下次启动时恢复默认资源。')) return;
      const previous = state;
      state = {
        ...clone(DEFAULT_STATE),
        activePage: previous.activePage,
        sidebarCollapsed: previous.sidebarCollapsed,
        desktopReady: previous.desktopReady,
        capabilities: previous.capabilities,
        playerAllowedFlags: previous.playerAllowedFlags,
        playerAllowlistUpdatedAt: previous.playerAllowlistUpdatedAt,
        cacheItems: previous.cacheItems,
        recentGames: previous.recentGames,
        pinnedPlaces: previous.pinnedPlaces,
        mods: previous.mods.map(m => ({ ...m, enabled: false }))
      };
      if (isTauri && !await runOperation('saveConfig', getConfig())) { state = previous; return; }
      document.getElementById('ffSearchInput').value = '';
      selectSegment('ffFilterChips', segment => segment.dataset.cat === 'all');
      initRender();
      if (!isTauri) showSnackbar('已重置界面配置');
    });

    // JSON Modal
    document.getElementById('openJsonBtn').addEventListener('click', openJsonModal);
    document.getElementById('importFlagsBtn').addEventListener('click', openJsonModal);
    const dialog = document.getElementById('jsonModal');
    const editor = document.getElementById('jsonModalTextarea');
    const hint = document.getElementById('jsonHint');
    if (!('closedBy' in HTMLDialogElement.prototype)) {
      const outside = e => {
        const r = dialog.getBoundingClientRect();
        return e.target === dialog && (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom);
      };
      let pressedOutside = false;
      dialog.addEventListener('pointerdown', e => { pressedOutside = outside(e); });
      dialog.addEventListener('pointerup', e => { if (pressedOutside && outside(e)) dialog.close(); });
    }
    document.getElementById('formatJsonBtn').addEventListener('click', () => {
      try {
        editor.value = JSON.stringify(JSON.parse(editor.value), null, 2);
        hint.textContent = '已格式化 JSON';
      } catch (error) {
        hint.textContent = `JSON 语法无效：${error.message}`;
      }
    });
    document.getElementById('copyJsonBtn').addEventListener('click', async () => {
      try {
        await navigator.clipboard.writeText(editor.value);
        hint.textContent = '已复制到剪贴板';
      } catch (_) {
        editor.focus();
        editor.select();
        hint.textContent = '无法自动复制，已选中内容，请按 Ctrl+C 复制。';
      }
    });
    document.getElementById('applyJsonImportBtn').addEventListener('click', async () => {
      try {
        const source = editor.value;
        const parsed = JSON.parse(source);
        await importFlagsObject(parsed);
        if (dialog.open) dialog.close();
      } catch (error) {
        hint.textContent = error instanceof SyntaxError ? `JSON 语法无效，请检查括号、引号和逗号。${error.message}` : String(error.message || error);
      }
    });

    // Scene profiles
    document.getElementById('saveProfileBtn').addEventListener('click', saveProfileFromInput);
    document.getElementById('profileNameInput').addEventListener('keydown', event => {
      if (event.key === 'Enter') {
        event.preventDefault();
        saveProfileFromInput();
      }
    });
    document.getElementById('profileList').addEventListener('click', event => {
      const action = event.target.closest('[data-profile-action]');
      const item = event.target.closest('.profile-item');
      if (!action || !item) return;
      const id = item.dataset.profileId;
      if (action.dataset.profileAction === 'apply') void applyProfileById(id);
      else if (action.dataset.profileAction === 'update') void updateProfileById(id);
      else if (action.dataset.profileAction === 'delete') void deleteProfileById(id);
    });
    document.getElementById('builtinProfileGrid').addEventListener('click', event => {
      const tile = event.target.closest('[data-builtin-profile]');
      if (tile) void applyBuiltinProfile(tile.dataset.builtinProfile);
    });

    // Command palette
    bindCommandPalette();

    // About page
    bindAboutPage();

    // Tools: tool cards home
    bindToolHome();

    // Tools: Roblox cached audio extraction
    bindAudioTools();

    // Tools: Roblox cached image / decal extraction
    bindImageTools();

    // Background images (launcher + launch window)
    bindBackgrounds();

    // Roblox account & friends entry
    bindAccount();
  }

  function openExternalUrl(url) {
    if (isTauri) {
      return invoke('open_url', { url }).catch(error => showSnackbar(String(error), 'alert'));
    }
    window.open(url, '_blank', 'noopener,noreferrer');
    return undefined;
  }

  function bindAboutPage() {
    const versionEl = document.getElementById('aboutVersion');
    if (versionEl) versionEl.textContent = `版本 ${appVersion}`;
    const links = {
      aboutOriginalRepoBtn: 'https://github.com/Flowstrap/Flowstrap',
      aboutLicenseBtn: 'https://www.gnu.org/licenses/gpl-3.0.html',
      aboutRepoBtn: 'https://github.com/IFIAnder/VStarstrap'
    };
    for (const [id, url] of Object.entries(links)) {
      document.getElementById(id)?.addEventListener('click', () => { void openExternalUrl(url); });
    }
  }

  function initRender() {
    renderedPages.clear();
    hydrateIcons();
    populateAllowlistDatalist();
    applyTheme();
    updateLastServerMenu();
    syncFlagsToEngine();
    renderProfiles();
    updateKPIs();
    switchPage(state.activePage);
    if (!renderedPages.size) switchPage('home');
  }

  /* Expose clean API for Tauri / Electron / Custom Backend */
  window.VStarstrapAPI = {
    getConfig,
    on(event, fn) {
      const map = {
        launch: 'onLaunch',
        stopLaunch: 'onStopLaunch',
        checkUpdate: 'onCheckUpdate',
        saveConfig: 'onSaveConfig',
        scanCache: 'onScanCache',
        cleanCache: 'onCleanCache',
        importMod: 'onImportMod'
      };
      if (map[event]) handlers[map[event]] = fn;
    },
    setRecentGames(list) { state.recentGames = Array.isArray(list) ? list : []; renderRecentGames(); },
    setMods(list) { state.mods = Array.isArray(list) ? list : []; renderMods(); updateKPIs(); },
    setCacheItems(list) { state.cacheItems = Array.isArray(list) ? list : []; renderCacheItems(); updateKPIs(); },
    setFastFlags(obj) {
      state.fastFlags = flagsToRows(obj);
      syncFlagsToEngine();
      renderFastFlags();
      updateKPIs();
    },
    setLaunchProgress,
    toast: showSnackbar
  };

  bindEvents();
  try {
    const media = window.matchMedia(SYSTEM_LIGHT_QUERY);
    const onSystemScheme = () => { if (state.theme.followSystem) applyTheme(); };
    if (typeof media.addEventListener === 'function') media.addEventListener('change', onSystemScheme);
    else if (typeof media.addListener === 'function') media.addListener(onSystemScheme);
  } catch (_) {}
  document.querySelectorAll('m3e-switch[id], m3e-select[id]').forEach(control => {
    const title = control.closest('.m3e-list-item')?.querySelector('.item-title');
    if (title) control.setAttribute('aria-label', title.textContent);
  });
  initRender();
  if (isTauri) {
    setAppLoading(true);
    void tauri.bindEvents().then(() => tauri.hydrate()).then(() => {
      if (state.launcherAutoUpdate !== false) void checkAppUpdate(true);
      void refreshAccount(true);
    }).catch(showStartupError);
  } else {
    document.getElementById('engineAllowlistStatus').textContent = '网页预览模式。所有界面与配置逻辑均可交互体验，完整安装与启动请在 Windows 桌面版使用。';
  }
})();
