import { icon } from './icons.js';
import { seeds } from '../seeds.js';

// The favicon and every embedded mark use the launcher's own six-layer SVG.
export function logo() {
  return '<span class="logo" aria-hidden="true"></span>';
}

// The curves echo the negative space between the two bands of the VStarstrap mark.
export function tide() {
  return `<svg class="tide" viewBox="0 0 760 546" aria-hidden="true" fill="none">
    <defs><clipPath id="ripple-edge"><path d="M45 256C15 169 96 92 184 101C213 35 316 16 380 58C456-2 554 24 580 82C677 67 725 136 705 213C777 270 738 367 674 390C655 477 551 511 482 474C418 536 314 523 260 480C185 518 90 479 87 405C10 382 0 308 45 256Z"/></clipPath></defs>
    <g clip-path="url(#ripple-edge)">
      <rect width="760" height="546" fill="var(--tide-1)"/>
      <path fill="var(--tide-2)" d="M-32 41Q75 12 171 125C230 195 321 177 407 128C492 80 520 74 603 133C695 197 766 110 798 93V549H-32Z"/>
      <path fill="var(--tide-3)" d="M-32 190C40 191 38 264 158 298C337 352 301 171 516 220C636 246 697 258 781 182V559H-32Z"/>
      <path fill="var(--tide-4)" d="M0 283C136 238 117 421 317 391S512 310 588 340S728 418 787 314V568H0Z"/>
      <path fill="var(--tide-5)" d="M-34 366C123 309 142 503 333 437S554 402 623 432S708 448 773 420V562H-34Z"/>
      <path d="M42 376C188 328 205 557 368 454S602 457 674 413M290 94Q350 54 426 79T588 45" stroke="white" opacity=".62" stroke-width="3" stroke-linecap="round"/>
    </g>
    <g class="spark-a" transform="translate(-28 -19) scale(.9)" fill="var(--spark)"><path d="M115 68Q148 67 153 32Q158 66 191 68Q156 73 153 105Q148 73 115 68Z"/><path d="M96 100Q111 98 114 83Q117 98 132 100Q117 103 114 118Q111 103 96 100Z"/></g>
    <path d="M667 45Q700 42 704 8Q708 42 741 45Q708 49 704 83Q700 49 667 45Z" fill="var(--tide-4)"/>
    <circle cx="32" cy="210" r="8" fill="var(--tide-4)"/>
    <g class="spark-b" transform="translate(45 480) rotate(18)" stroke="var(--asterisk)" stroke-linecap="round" stroke-width="13"><path d="M-30 0H30M0-30V30M-21-21 21 21M-21 21 21-21"/></g>
    <path d="M714 310q17-1 20-22 4 21 21 22-17 3-21 22-3-19-20-22" fill="var(--spark)"/>
    <circle cx="462" cy="531" r="8" fill="var(--asterisk)"/>
  </svg>`;
}

export function recentGame(t, second = false) {
  return `<div class="recent-game"><img src="/art/${second ? 'city':'valley'}.svg" alt="" width="44" height="44"><span><b>${second ? 'Neon City' : 'Sky Valley'}</b><small>${second ? t.recentYesterday : t.recentTime}</small></span><span class="join-chip">${t.join}</span></div>`;
}

function dashboard(t) {
  const tiles = [
    [t.cap, 'gauge', '144', t.renderer, '7-sided-cookie'], ['FastFlags','flag','12', `12 ${t.allowed}`, '4-leaf-clover'],
    ['Mods', 'puzzle', '3', 'Inter', 'sunny'], [t.cache, 'sparkles', '86', t.clean,'arch'],
  ];
  return `<div class="dashboard window">
    <div class="rail">${logo()}${['dashboard','hub','tune','flag','puzzle','palette','cloud'].map(i=>`<span>${icon(i)}</span>`).join('')}${icon('layout')}</div>
    <div class="pane">
      <div class="bar"><b>${t.overview}</b><span class="status">LIVE · ${t.ready}</span>${icon('moon','light-only')}${icon('sun','dark-only')}${icon('code')}<span class="controls">${icon('windowMinimize')}${icon('windowMaximize')}${icon('close')}</span></div>
      <div class="launch-banner"><div><span class="tag">${t.installed}</span> <span class="tag">${t.live}</span><strong>VStarstrap.</strong><small>LIVE · 144 FPS · ${t.renderer}</small></div>
        <div class="launch-action"><b>${icon('play')}${t.launch}</b><span>${icon('chevronDown')}</span></div>
      </div>
      <div class="stats">${tiles.map(([title,i,note,sub,shape])=>`<div><span>${title}<m3e-shape name="${shape}">${icon(i)}</m3e-shape></span><strong>${note}</strong><small>${sub}</small></div>`).join('')}</div>
      <b class="subhead">${t.quick}</b><div class="quick"><span>${t.placeholder}</span>${icon('star')}<b>${icon('gamepad')}${t.join}</b></div>
      <b class="subhead">${t.recent}</b>${recentGame(t)}
    </div></div>`;
}

function compact(t) {
  return `<div class="compact window">
    <div class="compact-bar">Roblox Player ${icon('windowMinimize')}</div>
    ${logo()}<strong>VStarstrap.</strong><b>${t.checking}</b><small>${t.channel}</small>
    <div class="wave-line"><svg viewBox="0 0 102 10" fill="none"><path d="M2 5q5-6 10 0t10 0t10 0t10 0t10 0t10 0t10 0t10 0t10 0t10 0" stroke="currentColor" stroke-width="3.5" stroke-linecap="round"/></svg><i></i><b>68%</b></div>
    <div class="mini-foot"><span>${icon('chevronDown')}${t.log}</span><span>${t.cancel}</span></div></div>`;
}

export function preview(t) {
  return `<div class="playground">
    <m3e-theme id="preview-theme" color="${seeds[0]}" scheme="auto" variant="expressive" motion="expressive" contrast="standard">
      <div class="scene" role="img" aria-label="${t.preview}">${tide()}<div aria-hidden="true">${dashboard(t)}${compact(t)}</div></div>
    </m3e-theme>
    <fieldset class="colors" hidden><legend class="sr">${t.colors}</legend>
      <span aria-hidden="true">${icon('palette')}${t.colors}</span>
      <div>${seeds.map((v,i)=>`<label style="--sample:${v}"><input type="radio" name="seed" value="${v}" aria-label="${t.colorNames[i]}" ${i===0?'checked':''}><span>${icon('check')}</span></label>`).join('')}</div>
    </fieldset>
  </div>`;
}
