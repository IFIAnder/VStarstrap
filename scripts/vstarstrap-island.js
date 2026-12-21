import './icons.js';
import { duration } from './overlay-controls.js';

const media = '视频 / VStarstrap';

// Only icon keys and labels from this table become markup. Player metadata is text.
function describe(notice) {
  const { type, username, title, region, saved, seconds, enabled, shortcut } = notice;
  switch (type) {
    case 'ready':
      return { title: '打开控制面板', shortcut, dwell: 3000 };
    case 'joined':
      return { icon: 'gamepad', title, sub: region, badge: '已加入', dwell: 3000 };
    case 'recording_started':
      return { icon: 'record', title: '正在录制', sub: notice.monitor ? '显示器与游戏声音' : '游戏窗口与声音', badge: 'MP4', alert: true };
    case 'recording_stopped':
      return { icon: saved ? 'stop' : 'alert', title: saved ? '录屏已保存' : '录制已停止', sub: saved ? media : '未生成视频', badge: duration(seconds), alert: !saved };
    case 'replay_saved':
      return { icon: 'replay', title: '回放已保存', sub: media, badge: `${seconds} 秒` };
    case 'screenshot_saved':
      return { icon: 'camera', title: '截图已保存', sub: media, badge: 'PNG' };
    case 'discord':
      return { icon: 'hub', title: 'Discord 动态', sub: '共享游戏状态', badge: enabled ? '已开启' : '已关闭' };
    case 'friend_request_sent':
    case 'friend_request_received':
    case 'friend_request_accepted': {
      const accepted = type === 'friend_request_accepted';
      const badge = accepted ? '已自动通过' : type === 'friend_request_sent' ? '已发送' : '待处理';
      return { icon: accepted ? 'check' : 'personAdd', title: '好友申请', sub: username, badge, dwell: 3200 };
    }
    case 'friend_online': {
      const name = notice.name || '好友';
      return {
        icon: 'users',
        title: notice.game ? `${name} 开始游戏` : `${name} 上线了`,
        sub: notice.detail || '',
        badge: '好友',
        dwell: 3200
      };
    }
    case 'perf_fps':
      return { icon: 'gauge', title: '游戏帧率偏低', sub: `当前 ${notice.value} FPS（阈值 ${notice.threshold} FPS）`, badge: '性能', alert: true, dwell: 4000 };
    case 'perf_ping':
      return { icon: 'gauge', title: '网络延迟偏高', sub: `当前 ${notice.value} ms（阈值 ${notice.threshold} ms）`, badge: '性能', alert: true, dwell: 4000 };
  }
}

export function createVStarstrapIsland(el) {
  const icon = el.querySelector('.vs-island-icon-slot');
  const title = el.querySelector('.vs-island-title');
  const sub = el.querySelector('.vs-island-sub');
  const right = el.querySelector('.vs-island-right');
  const announcement = document.querySelector('.announcement');

  // The packaged M3E theme owns the actual curves and durations. When motion is
  // reduced there are no animations to await; the readable dwell stays intact.
  async function animate(phase) {
    el.dataset.phase = phase;
    await Promise.allSettled(el.getAnimations({ subtree: true }).map(a => a.finished));
  }

  async function show(notice, fromBottom = false) {
    const info = describe(notice);
    if (!info) return;
    el.dataset.type = notice.type;
    el.toggleAttribute('data-bottom', fromBottom);
    el.toggleAttribute('data-alert', !!info.alert);
    icon.innerHTML = info.icon ? window.VStarstrapIcons.svg(info.icon) : '';
    title.textContent = info.title;
    sub.textContent = info.sub || '';
    right.replaceChildren();
    if (info.shortcut) {
      for (const key of info.shortcut.split('+')) {
        const cap = document.createElement('kbd');
        cap.textContent = key;
        right.append(cap);
      }
    } else {
      right.textContent = info.badge;
    }
    el.hidden = false;
    try {
      el.showPopover?.();
      announcement.textContent = [info.title, info.sub, info.shortcut || info.badge].filter(Boolean).join('，');
      await animate('enter');
      await new Promise(resolve => setTimeout(resolve, info.dwell ?? 2100));
      await animate('exit');
    } finally {
      el.hidePopover?.();
      el.hidden = true;
      delete el.dataset.phase;
      announcement.textContent = '';
    }
  }
  return { show };
}
