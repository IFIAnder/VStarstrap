import './release-guard.js';
import { translateText } from './i18n.js';
import { confirm } from '@tauri-apps/plugin-dialog';
import '@m3e/web/theme';
import '@m3e/web/button';
import '@m3e/web/icon-button';
import '@m3e/web/search';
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

let snapshot = { profile: null, friends: [], pinned: [], updatedAt: '' };
let requests = [];
let requestsBusy = false;
let joined = null;
let menuTarget = null;
let lastRefresh = 0;
let refreshBusy = false;
let searchQuery = '';
const groupsCollapsed = new Set();
// Incoming friend requests stay folded behind the small button beside refresh
// until the user opens them for this window session.
let requestsOpen = false;
// Game folders are collapsed by default; only the games the user opened are
// listed here. Searching temporarily expands every matching folder.
const expandedGames = new Set();
// Number of colours defined for `.friend-server-group[data-server-color]` in
// styles/friends.css; friends on the same server share one coloured bar.
const SERVER_COLORS = 6;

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

function renderGroup(prefix, friends, searching = false) {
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
  const collapsed = groupsCollapsed.has(prefix) && !searching;
  list.innerHTML = collapsed ? '' : friends.map(cardHTML).join('');
  list.hidden = collapsed;
  const toggle = group.querySelector('.friends-group-toggle');
  if (toggle) {
    toggle.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
    toggle.innerHTML = `<span class="ico sm">${svg(collapsed ? 'plus' : 'minus')}</span>`;
  }
  if (!collapsed) hydrate(list);
}

function gameKey(friend) {
  return friend.universeId ? `u${Number(friend.universeId)}` : `name:${friend.gameName || '正在游玩游戏'}`;
}

function gameTitle(friend) {
  return friend.gameName || '正在游玩游戏';
}

function gameFolderIcon(friends) {
  const icon = friends.map(friend => friend.gameIcon).find(Boolean);
  if (icon) return `<img class="friend-game-folder-icon" src="${escapeHTML(icon)}" alt="" loading="lazy" data-friend-game-icon />`;
  return '<span class="friend-game-folder-icon friend-game-icon-fallback" aria-hidden="true"><span class="ico sm" data-ico="gamepad"></span></span>';
}

/// Cards of one game: friends known to be on the same server instance are
/// gathered together behind one shared vertical colour bar.
function serverGroupsHTML(friends) {
  const sorted = [...friends].sort((a, b) => {
    const ja = String(a.gameId || '');
    const jb = String(b.gameId || '');
    if (ja !== jb) {
      if (!ja) return 1;
      if (!jb) return -1;
      return ja.localeCompare(jb);
    }
    return String(a.displayName || a.name || '').localeCompare(String(b.displayName || b.name || ''), 'zh-CN');
  });
  let html = '';
  let color = 0;
  let index = 0;
  while (index < sorted.length) {
    const job = String(sorted[index].gameId || '');
    let end = index + 1;
    while (job && end < sorted.length && String(sorted[end].gameId || '') === job) end += 1;
    const run = sorted.slice(index, end);
    if (job && run.length >= 2) {
      html += `<div class="friend-server-group" data-server-color="${color % SERVER_COLORS}" title="这些好友正在同一个服务器中游玩">${run.map(cardHTML).join('')}</div>`;
      color += 1;
    } else {
      html += run.map(cardHTML).join('');
    }
    index = end;
  }
  return html;
}

/// Friends playing one game: two or more of them are folded under the game as
/// a collapsible folder, a single friend is shown as a normal card.
function playingHTML(friends, searching) {
  const byGame = new Map();
  for (const friend of friends) {
    const key = gameKey(friend);
    if (!byGame.has(key)) byGame.set(key, []);
    byGame.get(key).push(friend);
  }
  const folders = [...byGame.entries()].sort((a, b) => {
    if (b[1].length !== a[1].length) return b[1].length - a[1].length;
    return gameTitle(a[1][0]).localeCompare(gameTitle(b[1][0]), 'zh-CN');
  });
  return folders.map(([key, list]) => {
    if (list.length < 2) return cardHTML(list[0]);
    const expanded = searching || expandedGames.has(key);
    const title = escapeHTML(gameTitle(list[0]));
    return `
      <div class="friend-game-group${expanded ? ' is-expanded' : ''}" data-game-key="${escapeHTML(key)}">
        <button type="button" class="friend-game-head" data-game-toggle="${escapeHTML(key)}" aria-expanded="${expanded ? 'true' : 'false'}" title="${title} · ${list.length} 位好友正在游玩">
          <span class="ico sm friend-game-chevron" aria-hidden="true">${svg('chevronDown')}</span>
          ${gameFolderIcon(list)}
          <span class="friend-game-name">${title}</span>
          <span class="friend-game-count">${list.length} 位好友</span>
        </button>
        ${expanded ? `<div class="friend-game-body">${serverGroupsHTML(list)}</div>` : ''}
      </div>`;
  }).join('');
}

function renderPlayingGroup(friends, searching = false) {
  const group = $('friendsPlayingGroup');
  const list = $('friendsPlayingList');
  const count = $('friendsPlayingCount');
  const toggle = group.querySelector('.friends-group-toggle');
  const visible = friends.length > 0;
  group.hidden = !visible;
  if (!visible) {
    list.innerHTML = '';
    return;
  }
  count.textContent = `（${friends.length}）`;
  const collapsed = groupsCollapsed.has('Playing') && !searching;
  list.innerHTML = collapsed ? '' : playingHTML(friends, searching);
  list.hidden = collapsed;
  if (toggle) {
    toggle.setAttribute('aria-expanded', collapsed ? 'false' : 'true');
    toggle.innerHTML = `<span class="ico sm">${svg(collapsed ? 'plus' : 'minus')}</span>`;
  }
  if (!collapsed) hydrate(list);
}

function matchesSearch(friend, query) {
  if (!query) return true;
  return [friend.displayName, friend.name, friend.gameName]
    .some(value => String(value || '').toLowerCase().includes(query));
}

function renderEmpty(friends, matches = friends, searching = false) {
  const empty = $('friendsEmpty');
  if (matches.length) {
    empty.hidden = true;
    empty.innerHTML = '';
    return;
  }
  empty.hidden = false;
  const loggedIn = Boolean(snapshot.profile);
  if (!loggedIn) {
    empty.innerHTML = '<strong>尚未登录 Roblox 账号</strong>请先在 VStarstrap 主窗口右上角登录 Roblox 账号，好友列表会读取该账号的好友。';
  } else if (searching) {
    empty.innerHTML = '<strong>没有匹配的好友</strong>试试其他昵称、用户名或游戏名，或清空搜索查看全部好友。';
  } else {
    empty.innerHTML = '<strong>还没有好友</strong>在 Roblox 中添加好友后，这里会显示他们的在线状态与正在玩的游戏。';
  }
}

function updatedAtText() {
  const time = Date.parse(snapshot.updatedAt || '');
  if (Number.isNaN(time)) return '';
  const date = new Date(time);
  const now = new Date();
  const sameDay = date.getFullYear() === now.getFullYear() && date.getMonth() === now.getMonth() && date.getDate() === now.getDate();
  const clock = `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
  return sameDay ? clock : `${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')} ${clock}`;
}

function requestCardHTML(request) {
  const name = request.displayName || request.name || 'Roblox 用户';
  const username = request.name && request.name !== name ? `@${request.name}` : '';
  const time = Date.parse(request.sentAt || '');
  const sent = Number.isNaN(time) ? '' : `${new Date(time).toLocaleDateString()} 发送`;
  return `
    <article class="friend-card friend-request-card" data-request-id="${Number(request.userId)}" tabindex="0" title="${escapeHTML(`${name} ${username}`.trim())}">
      <div class="friends-avatar-wrap">${avatarMarkup(request)}</div>
      <div class="friend-copy">
        <div class="friend-name"><span class="friend-display">${escapeHTML(name)}</span>${username ? `<span class="friend-username">${escapeHTML(username)}</span>` : ''}</div>
        <div class="friend-sub">${escapeHTML(sent || '请求添加好友')}</div>
      </div>
      <div class="friend-request-actions">
        <button type="button" class="friend-accept" data-request-accept="${Number(request.userId)}">接受</button>
        <button type="button" class="friend-decline" data-request-decline="${Number(request.userId)}">忽略</button>
      </div>
    </article>`;
}

function renderRequests() {
  const group = $('friendsRequestsGroup');
  const list = $('friendsRequestsList');
  const count = $('friendsRequestsCount');
  const button = $('friendsRequestsBtn');
  const badge = $('friendsRequestsBadge');
  if (!group || !list || !button || !badge) return;
  const visible = requests.length > 0;
  button.hidden = !visible;
  badge.hidden = !visible;
  badge.textContent = visible ? String(requests.length) : '';
  button.setAttribute('aria-expanded', visible && requestsOpen ? 'true' : 'false');
  group.hidden = !visible || !requestsOpen;
  if (!visible) {
    list.innerHTML = '';
    return;
  }
  count.textContent = `（${requests.length}）`;
  list.innerHTML = requestsOpen ? requests.map(requestCardHTML).join('') : '';
  list.hidden = !requestsOpen;
  if (requestsOpen) hydrate(list);
}

async function loadRequests({ silent = true } = {}) {
  if (!desktop || requestsBusy) return;
  requestsBusy = true;
  try {
    const list = await invoke('friend_requests');
    requests = Array.isArray(list) ? list : [];
    renderRequests();
  } catch (error) {
    requests = [];
    renderRequests();
    if (!silent) note(`读取好友请求失败：${error?.message || error}`, 'error');
  } finally {
    requestsBusy = false;
  }
}

async function respondRequest(request, accept) {
  const name = request.displayName || request.name || '好友';
  try {
    await invoke('respond_friend_request', { userId: Number(request.userId), accept });
    requests = requests.filter(item => Number(item.userId) !== Number(request.userId));
    render();
    note(accept ? `已接受 ${name} 的好友请求` : `已忽略 ${name} 的好友请求`, 'ok');
    if (accept) void refresh(true, true);
  } catch (error) {
    note(`${accept ? '接受' : '忽略'}好友请求失败：${error?.message || error}`, 'error');
  }
}

function render() {
  renderMe();
  renderRequests();
  const friends = Array.isArray(snapshot.friends) ? snapshot.friends : [];
  const query = searchQuery.trim().toLowerCase();
  const searching = Boolean(query);
  const matches = friends.filter(friend => matchesSearch(friend, query));
  const pinnedIds = new Set((snapshot.pinned || []).map(Number));
  const pinned = sortFriends(matches.filter(friend => pinnedIds.has(Number(friend.userId))));
  const rest = matches.filter(friend => !pinnedIds.has(Number(friend.userId)));
  const playing = sortFriends(rest.filter(friend => Number(friend.presenceType) === 2));
  const online = sortFriends(rest.filter(friend => [1, 3].includes(Number(friend.presenceType))));
  const offline = sortFriends(rest.filter(friend => !Number(friend.presenceType)));
  renderGroup('Pinned', pinned, searching);
  renderPlayingGroup(playing, searching);
  renderGroup('Online', online, searching);
  renderGroup('Offline', offline, searching);
  renderEmpty(friends, matches, searching);
  const pinnedCount = pinned.length;
  const updated = updatedAtText();
  $('friendsCountHint').textContent = friends.length
    ? (searching
        ? `找到 ${matches.length} 位 · 共 ${friends.length} 位`
        : `共 ${friends.length} 位${pinnedCount ? ` · 置顶 ${pinnedCount} 位` : ''}${updated ? ` · 更新于 ${updated}` : ''}`)
    : '';
}

async function refresh(silent = false, force = false) {
  const now = Date.now();
  if (silent && now - lastRefresh < 1200) return;
  lastRefresh = now;
  if (!desktop) {
    render();
    note('网页预览模式无法读取 Roblox 好友列表，请在 VStarstrap 桌面版中使用。');
    return;
  }
  if (refreshBusy) return;
  refreshBusy = true;
  if (!silent) {
    $('friendsLoading').hidden = false;
    if (force) note('正在刷新好友列表…');
  }
  try {
    // Without `refresh` the backend answers from its on-disk cache instantly;
    // only the refresh button asks for a new round of Roblox requests.
    const data = await invoke('friends_snapshot', { refresh: force === true });
    snapshot = {
      profile: data?.profile || null,
      friends: Array.isArray(data?.friends) ? data.friends : [],
      pinned: Array.isArray(data?.pinned) ? data.pinned.map(Number) : [],
      updatedAt: data?.updatedAt || ''
    };
    if (!silent) note(force ? `好友列表已更新 · ${updatedAtText() || '刚刚'}` : '');
    render();
    void loadRequests({ silent: !force });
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
    refreshBusy = false;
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
  if (desktop) {
    const status = await invoke('accelerator_status').catch(() => null);
    if (status?.enabled && status.ok === false) {
      const proceed = await confirm(
        translateText('未检测到游戏加速器或代理，且无法直接连接 Roblox。可能无法进入游戏，仍要加入吗？'),
        { title: 'VStarstrap.', kind: 'warning' }
      );
      if (!proceed) return;
    }
  }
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
  $('friendsRefreshBtn').addEventListener('click', () => { void refresh(false, true); });
  $('friendsRequestsBtn').addEventListener('click', () => {
    requestsOpen = !requestsOpen;
    renderRequests();
  });
  const searchInput = $('friendsSearchInput');
  searchInput?.addEventListener('input', event => {
    searchQuery = event.target.value || '';
    render();
  });
  $('friendsSearchBar')?.addEventListener('clear', () => {
    searchQuery = '';
    if (searchInput) searchInput.value = '';
    render();
  });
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
    const gameToggle = event.target.closest?.('[data-game-toggle]');
    if (gameToggle) {
      const key = gameToggle.dataset.gameToggle;
      if (expandedGames.has(key)) expandedGames.delete(key);
      else expandedGames.add(key);
      render();
      return;
    }
    const accept = event.target.closest?.('[data-request-accept]');
    if (accept) {
      event.stopPropagation();
      const id = Number(accept.dataset.requestAccept);
      const request = requests.find(item => Number(item.userId) === id);
      if (request) void respondRequest(request, true);
      return;
    }
    const decline = event.target.closest?.('[data-request-decline]');
    if (decline) {
      event.stopPropagation();
      const id = Number(decline.dataset.requestDecline);
      const request = requests.find(item => Number(item.userId) === id);
      if (request) void respondRequest(request, false);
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
  // Live presence pushed by the backend while this window is visible.
  void listen('vstarstrap:friends-presence', event => {
    const data = event.payload;
    if (!data || !Array.isArray(data.friends)) return;
    if (snapshot.profile && data.profile && Number(data.profile.userId) !== Number(snapshot.profile.userId)) return;
    snapshot = {
      profile: data.profile || snapshot.profile,
      friends: data.friends,
      pinned: Array.isArray(data.pinned) ? data.pinned.map(Number) : snapshot.pinned,
      updatedAt: data.updatedAt || snapshot.updatedAt
    };
    const scroller = $('friendsScroll');
    const scrollTop = scroller?.scrollTop ?? 0;
    render();
    if (scroller) scroller.scrollTop = scrollTop;
  });
}
