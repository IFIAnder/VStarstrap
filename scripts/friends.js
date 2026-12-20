import './release-guard.js';
import '@m3e/web/theme';
import '@m3e/web/button';
import '@m3e/web/icon-button';
import './icons.js';
import './monet.js';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

const $ = id => document.getElementById(id);
const { svg, hydrate } = window.VStarstrapIcons;
hydrate();

const desktop = Boolean(window.__TAURI_INTERNALS__);
const win = desktop ? getCurrentWindow() : null;

let snapshot = { profile: null, friends: [], pinned: [] };
let joined = null;
let menuTarget = null;
let lastRefresh = 0;
const groupsCollapsed = new Set();

const escapeHTML = value => String(value ?? '').replace(/[&<>"']/g, character => ({
  '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'
}[character]));

function note(text, kind = '') {
  const el = $('friendsNote');
  if (!el) return;
  if (!text) {
    el.hidden = true;
    el.textContent = '';
    el.className = 'friends-note';
    return;
  }
  el.hidden = false;
  el.textContent = text;
  el.className = `friends-note${kind ? ` is-${kind}` : ''}`;
}

function applyTheme(theme) {
  const el = $('appTheme');
  if (!el) return;
  if (theme && theme.color) {
    for (const key of ['scheme', 'color', 'variant', 'contrast']) {
      if (theme[key]) el.setAttribute(key, theme[key]);
    }
    el.setAttribute('motion', theme.expressiveMotion === false ? 'standard' : 'expressive');
  }
  document.body.dataset.scheme = el.getAttribute('scheme') || 'dark';
  window.VStarstrapMonet.apply(el.getAttribute('color'), el.getAttribute('scheme'), el.getAttribute('variant'), false);
}

async function loadTheme() {
  if (!desktop) return;
  try {
    const backend = await invoke('load_backend_state');
    const theme = backend?.config?.theme;
    if (theme) applyTheme(theme);
  } catch (_) {
    // Keep the default lavender theme when the backend is unavailable.
  }
}

function isPinned(friend) {
  return (snapshot.pinned || []).includes(Number(friend.userId));
}

function avatarMarkup(friend) {
  const initial = (friend.displayName || friend.name || '?').trim().charAt(0).toUpperCase() || '?';
  if (!friend.avatarUrl) {
    return `<span class="friends-avatar-fallback" aria-hidden="true">${escapeHTML(initial)}</span>`;
  }
  return `<img class="friends-avatar" src="${escapeHTML(friend.avatarUrl)}" alt="" loading="lazy" data-friend-avatar /><span class="friends-avatar-fallback" hidden aria-hidden="true">${escapeHTML(initial)}</span>`;
}

function formatLastOnline(value) {
  const time = Date.parse(value || '');
  if (Number.isNaN(time)) return '';
  const days = Math.floor((Date.now() - time) / 86400000);
  if (days <= 0) return '今天';
  if (days === 1) return '昨天';
  if (days < 7) return `${days} 天前`;
  return new Date(time).toLocaleDateString();
}

function presenceText(friend) {
  const type = Number(friend.presenceType) || 0;
  if (type === 2) return friend.gameName || '正在游玩游戏';
  if (type === 3) return '在 Studio 中创作';
  if (type === 1) return '在线';
  const last = formatLastOnline(friend.lastOnline);
  return last ? `最后在线 ${last}` : '离线';
}

function gameIconMarkup(friend) {
  if (Number(friend.presenceType) !== 2) return '';
  if (!friend.gameIcon) {
    return '<span class="friend-game-icon friend-game-icon-fallback" aria-hidden="true"><span class="ico sm" data-ico="gamepad"></span></span>';
  }
  return `<img class="friend-game-icon" src="${escapeHTML(friend.gameIcon)}" alt="" loading="lazy" data-friend-game-icon />`;
}

function cardHTML(friend) {
  const type = Number(friend.presenceType) || 0;
  const playing = type === 2;
  const pinned = isPinned(friend);
  const name = friend.displayName || friend.name || 'Roblox 用户';
  const username = friend.name && friend.name !== name ? `@${friend.name}` : '';
  return `
    <article class="friend-card${playing ? ' in-game' : ''}" data-friend-id="${Number(friend.userId)}" data-presence="${type}" tabindex="0" title="${escapeHTML(`${name} ${username}`.trim())}">
      ${gameIconMarkup(friend)}
      <div class="friends-avatar-wrap">${avatarMarkup(friend)}</div>
      <div class="friend-copy">
        <div class="friend-name">${pinned ? `<span class="friend-pin" aria-label="已置顶"><span class="ico sm">${svg('pin')}</span></span>` : ''}<span class="friend-display">${escapeHTML(name)}</span>${username ? `<span class="friend-username">${escapeHTML(username)}</span>` : ''}</div>
        <div class="friend-sub">${escapeHTML(presenceText(friend))}</div>
      </div>
      ${playing ? `<button type="button" class="friend-join" data-friend-join="${Number(friend.userId)}"${joined === Number(friend.userId) ? ' disabled' : ''}>加入</button>` : ''}
    </article>`;
}

function sortFriends(list) {
  return [...list].sort((a, b) => {
    const ta = Number(a.presenceType) || 0;
    const tb = Number(b.presenceType) || 0;
    if (ta !== tb) return tb - ta;
    return String(a.displayName || a.name || '').localeCompare(String(b.displayName || b.name || ''), 'zh-CN');
  });
}

function renderMe() {
  const profile = snapshot.profile;
  const avatar = $('friendsAvatar');
  const fallback = $('friendsAvatarFallback');
  const display = $('friendsDisplayName');
  const user = $('friendsUserName');
  const dot = $('friendsMeDot');
  if (!profile) {
    avatar.hidden = true;
    fallback.hidden = false;
    display.textContent = '未登录';
    user.textContent = '请在 VStarstrap 主窗口中登录 Roblox 账号';
    if (dot) dot.hidden = true;
    return;
  }
  if (profile.avatarUrl) {
    avatar.src = profile.avatarUrl;
    avatar.hidden = false;
    fallback.hidden = true;
  } else {
    avatar.hidden = true;
    fallback.hidden = false;
  }
  display.textContent = profile.displayName || profile.name || 'Roblox 用户';
  user.textContent = profile.name ? `@${profile.name}` : '';
  if (dot) {
    dot.hidden = false;
    dot.className = 'friends-dot online';
  }
}

function renderGroup(prefix, friends) {
  const group = $(`friends${prefix}Group`);
  const list = $(`friends${prefix}List`);
  const count = $(`friends${prefix}Count`);
  const visible = friends.length > 0;
  group.hidden = !visible;
  if (!visible) {
    list.innerHTML = '';
    return;
  }
  count.textContent = `（${friends.length}）`;
  const collapsed = groupsCollapsed.has(prefix);
  list.innerHTML = collapsed ? '' : friends.map(cardHTML).join('');
  list.hidden = collapsed;
  const toggle = group.querySelector('.friends-group-toggle');
  if (toggle) {
    toggle.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
    toggle.innerHTML = `<span class="ico sm">${svg(collapsed ? 'plus' : 'minus')}</span>`;
  }
  if (!collapsed) hydrate(list);
}

function renderEmpty(friends) {
  const empty = $('friendsEmpty');
  if (friends.length) {
    empty.hidden = true;
    empty.innerHTML = '';
    return;
  }
  empty.hidden = false;
  const loggedIn = Boolean(snapshot.profile);
  empty.innerHTML = loggedIn
    ? '<strong>还没有好友</strong>在 Roblox 中添加好友后，这里会显示他们的在线状态与正在玩的游戏。'
    : '<strong>尚未登录 Roblox 账号</strong>请先在 VStarstrap 主窗口右上角登录 Roblox 账号，好友列表会读取该账号的好友。';
}

function render() {
  renderMe();
  const friends = Array.isArray(snapshot.friends) ? snapshot.friends : [];
  const pinnedIds = new Set((snapshot.pinned || []).map(Number));
  const pinned = sortFriends(friends.filter(friend => pinnedIds.has(Number(friend.userId))));
  const rest = friends.filter(friend => !pinnedIds.has(Number(friend.userId)));
  const playing = sortFriends(rest.filter(friend => Number(friend.presenceType) === 2));
  const online = sortFriends(rest.filter(friend => [1, 3].includes(Number(friend.presenceType))));
  const offline = sortFriends(rest.filter(friend => !Number(friend.presenceType)));
  renderGroup('Pinned', pinned);
  renderGroup('Playing', playing);
  renderGroup('Online', online);
  renderGroup('Offline', offline);
  renderEmpty(friends);
  const pinnedCount = pinned.length;
  $('friendsCountHint').textContent = friends.length
    ? `共 ${friends.length} 位${pinnedCount ? ` · 置顶 ${pinnedCount} 位` : ''}`
    : '';
}

async function refresh(silent = false) {
  const now = Date.now();
  if (silent && now - lastRefresh < 1200) return;
  lastRefresh = now;
  if (!desktop) {
    render();
    note('网页预览模式无法读取 Roblox 好友列表，请在 VStarstrap 桌面版中使用。');
    return;
  }
  if (!silent) $('friendsLoading').hidden = false;
  try {
    const data = await invoke('friends_snapshot');
    snapshot = {
      profile: data?.profile || null,
      friends: Array.isArray(data?.friends) ? data.friends : [],
      pinned: Array.isArray(data?.pinned) ? data.pinned.map(Number) : []
    };
    if (!silent) note('');
    render();
  } catch (error) {
    const message = String(error?.message || error || '');
    snapshot = { ...snapshot, friends: [], pinned: [] };
    render();
    if (message.includes('登录')) {
      snapshot.profile = null;
      renderMe();
      note('请先在 VStarstrap 主窗口中登录 Roblox 账号，再查看好友列表。');
    } else {
      note(`读取好友列表失败：${message}`, 'error');
    }
  } finally {
    $('friendsLoading').hidden = true;
  }
}

function hideMenu() {
  $('friendMenu').hidden = true;
  menuTarget = null;
}

function openMenu(friend, clientX, clientY) {
  menuTarget = friend;
  const menu = $('friendMenu');
  const playing = Number(friend.presenceType) === 2;
  menu.querySelector('[data-friend-action="join"]').hidden = !playing;
  $('friendPinLabel').textContent = isPinned(friend) ? '取消置顶' : '置顶好友';
  menu.hidden = false;
  const rect = menu.getBoundingClientRect();
  const x = Math.min(Math.max(8, clientX), Math.max(8, window.innerWidth - rect.width - 8));
  const y = Math.min(Math.max(8, clientY), Math.max(8, window.innerHeight - rect.height - 8));
  menu.style.left = `${x}px`;
  menu.style.top = `${y}px`;
}

async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    note(`已复制用户名 ${text}`, 'ok');
  } catch (_) {
    note('复制失败：无法访问剪贴板', 'error');
  }
}

async function togglePin(friend) {
  try {
    const pinned = await invoke('set_friend_pinned', { userId: Number(friend.userId), pinned: !isPinned(friend) });
    snapshot.pinned = Array.isArray(pinned) ? pinned.map(Number) : [];
    render();
    note(isPinned(friend) ? `已置顶 ${friend.displayName || friend.name}` : `已取消置顶 ${friend.displayName || friend.name}`, 'ok');
  } catch (error) {
    note(`置顶失败：${error?.message || error}`, 'error');
  }
}

async function joinFriend(friend) {
  hideMenu();
  if (!friend) return;
  const name = friend.displayName || friend.name || '好友';
  if (Number(friend.presenceType) !== 2) {
    note(`${name} 当前不在游戏中。`, 'error');
    return;
  }
  if (joined === Number(friend.userId)) return;
  joined = Number(friend.userId);
  render();
  note(`正在加入 ${name} 的游戏…`);
  try {
    await invoke('friend_join', { userId: Number(friend.userId) });
    note(`已发起加入 ${name} 的游戏，VStarstrap 正在启动 Roblox。`, 'ok');
  } catch (error) {
    note(`加入失败：${error?.message || error}`, 'error');
  } finally {
    joined = null;
    render();
  }
}

function friendFor(element) {
  const card = element?.closest?.('[data-friend-id]');
  if (!card) return null;
  return snapshot.friends.find(friend => Number(friend.userId) === Number(card.dataset.friendId)) || null;
}

function bind() {
  $('friendsRefreshBtn').addEventListener('click', () => { void refresh(); });
  const meAvatar = $('friendsAvatar');
  meAvatar?.addEventListener('error', () => {
    meAvatar.hidden = true;
    const fallback = $('friendsAvatarFallback');
    if (fallback) fallback.hidden = false;
  });
  $('friendsMinimizeBtn').addEventListener('click', () => { void win?.minimize().catch(() => {}); });
  $('friendsMaximizeBtn').addEventListener('click', () => { void win?.toggleMaximize().catch(() => {}); });
  $('friendsCloseBtn').addEventListener('click', () => { void win?.close().catch(() => {}); });

  const scroll = $('friendsScroll');
  scroll.addEventListener('click', event => {
    const toggle = event.target.closest?.('[data-friends-collapse]');
    if (toggle) {
      const key = toggle.dataset.friendsCollapse;
      if (groupsCollapsed.has(key)) groupsCollapsed.delete(key);
      else groupsCollapsed.add(key);
      render();
      return;
    }
    const join = event.target.closest?.('[data-friend-join]');
    if (join) {
      event.stopPropagation();
      void joinFriend(friendFor(join));
      return;
    }
    const card = event.target.closest?.('[data-friend-id]');
    if (card) {
      hideMenu();
      const friend = friendFor(card);
      if (friend && Number(friend.presenceType) === 2) void joinFriend(friend);
    }
  });
  scroll.addEventListener('contextmenu', event => {
    const card = event.target.closest?.('[data-friend-id]');
    if (!card) return;
    const friend = friendFor(card);
    if (!friend) return;
    event.preventDefault();
    openMenu(friend, event.clientX, event.clientY);
  });
  scroll.addEventListener('keydown', event => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    const card = event.target.closest?.('[data-friend-id]');
    if (!card) return;
    event.preventDefault();
    const friend = friendFor(card);
    if (!friend) return;
    if (Number(friend.presenceType) === 2) {
      void joinFriend(friend);
    } else {
      const rect = card.getBoundingClientRect();
      openMenu(friend, rect.left + 24, rect.bottom - 4);
    }
  });
  scroll.addEventListener('error', event => {
    const img = event.target;
    if (img instanceof HTMLImageElement && img.hasAttribute('data-friend-avatar')) {
      img.hidden = true;
      const fallback = img.nextElementSibling;
      if (fallback) fallback.hidden = false;
    } else if (img instanceof HTMLImageElement && img.hasAttribute('data-friend-game-icon')) {
      img.hidden = true;
    }
  }, true);
  scroll.addEventListener('scroll', hideMenu, { passive: true });

  $('friendMenu').addEventListener('click', event => {
    const item = event.target.closest?.('[data-friend-action]');
    if (!item || !menuTarget) return;
    const friend = menuTarget;
    const action = item.dataset.friendAction;
    hideMenu();
    if (action === 'join') void joinFriend(friend);
    else if (action === 'profile') void invoke('open_roblox_profile', { userId: Number(friend.userId) }).catch(error => note(`无法打开个人资料：${error?.message || error}`, 'error'));
    else if (action === 'copy') void copyText(String(friend.name || ''));
    else if (action === 'pin') void togglePin(friend);
  });

  document.addEventListener('pointerdown', event => {
    const menu = $('friendMenu');
    if (!menu.hidden && !menu.contains(event.target)) hideMenu();
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape') hideMenu();
  });
  window.addEventListener('blur', hideMenu);
  window.addEventListener('focus', () => {
    hideMenu();
    void refresh(true);
  });
}

bind();
void loadTheme();
void refresh();

if (desktop) {
  void listen('vstarstrap:launch-result', event => {
    const payload = event.payload || {};
    if (payload.started === false) note(`Roblox 启动失败：${payload.error || '未知错误'}`, 'error');
    else if (payload.started) note('Roblox 已启动，正在加入好友所在的服务器。', 'ok');
  });
}
