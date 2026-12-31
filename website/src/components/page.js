import { seeds } from '../seeds.js';
import { icon } from './icons.js';
import { logo, preview, recentGame, tide } from './preview.js';
import { zh } from '../locales/zh.js';
import { en } from '../locales/en.js';

const repo = 'https://github.com/IFIAnder/VStarstrap';
const releases = `${repo}/releases`;
const guide = `${repo}/blob/main/docs/GUIDE.md`;
const issues = `${repo}/issues`;
const discussions = `${repo}/discussions`;
const pulls = `${repo}/pulls`;
const hrefs = { zh: '/', en: '/en/' };
const link = (url, label, cls = '') => `<a href="${url}" class="${cls}">${label}${icon('external')}</a>`;
const downloadLink = (home, t) => `<a class="button primary" href="${home}download/">${icon('windows')}${t.get}</a>`;
const brand = home => `<a class="wordmark" href="${home}">${logo()}VStarstrap.</a>`;
const shot = (id, label = '') => `<span class="shot shot-${id}" ${label ? `role="img" aria-label="${label}"` : 'aria-hidden="true"'}></span>`;
const keys = (...names) => `<span class="keys">${names.map(k=>`<kbd>${k}</kbd>`).join(' + ')}</span>`;

function inline(text, t, home) {
  const values = {
    overlay: keys('Alt','F'), save: keys('Alt','Shift','S'), fallback: keys('Alt','Shift','F'), reply: keys('Alt','J'),
    guide: `<a href="${guide}">${t.guide}</a>`, issues: `<a href="${issues}">GitHub Issues</a>`,
    discussions: `<a href="${discussions}">GitHub Discussions</a>`, pulls: `<a href="${pulls}">Pull Request</a>`,
    download: `<a href="${home}download/">${t.downloadLink}</a>`,
  };
  return text.replace(/\{(\w+)\}/g, (_, key) => values[key]);
}

function header(t, home, alternate, isDownload) {
  return `<a class="skip" href="#content">${t.skip}</a>
    <header class="top"><div class="nav-wrap">
      <div class="identity">${brand(home)}<a class="version" hidden href="${releases}"></a></div>
      <nav aria-label="${t.navigation}">
        <button class="tool menu-trigger" type="button" popovertarget="navigation" aria-controls="navigation" aria-label="${t.menu}">${icon('menu')}</button>
        <ul id="navigation" popover="auto">
          <li><a href="${home}#features">${t.features}</a></li><li><a href="${home}#faq">${t.faq}</a></li>
          <li>${link(guide,t.guide)}</li><li>${link(repo,'GitHub')}</li>
          <li class="mobile-download"><a href="${home}download/">${t.download}${icon('download')}</a></li>
        </ul>
      </nav>
      <div class="nav-tools"><a id="language" class="tool" aria-label="${t.other}" href="${alternate}" hreflang="${t===zh?'en':'zh-CN'}">${icon('globe')}<span>${t.short}</span></a>
        <button class="tool theme-toggle" type="button" hidden><span class="light-only">${icon('moon')}<span class="sr">${t.toDark}</span></span><span class="dark-only">${icon('sun')}<span class="sr">${t.toLight}</span></span></button>
        <a class="button primary nav-download" href="${home}download/" ${isDownload?'aria-current="page"':''}>${icon('download')}${t.download}</a>
      </div>
    </div></header>`;
}

function footer(t, home) {
  return `<footer><div class="wrap">
    <div class="foot-row">${brand(home)}<nav aria-label="${t.footer}">${link(repo,'GitHub')}${link(guide,t.guide)}${link(discussions,t.discussionsLabel)}${link(issues,t.report)}${link(releases,t.versions)}${link(`${repo}#许可`,t.license)}</nav></div>
    <div class="smallprint"><span>© ${new Date().getUTCFullYear()} VStarstrap.</span><span>${t.disclaimer}</span></div>
  </div></footer>`;
}

function featureArt(id, t, alt) {
  const styles = [['m3e','M3E'],['fluent','Fluent'],['vista','Vista'],['minimal',t.minimal]];
  const chart = `<svg viewBox="0 0 420 160" aria-hidden="true">
      <g stroke="var(--line)" stroke-width="1" opacity=".45"><path d="M0 40H420M0 80H420M0 120H420"/></g>
      <path fill="none" stroke="var(--app-primary)" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" d="M0 118 52 100 104 108 156 76 208 88 260 56 312 68 364 40 420 52"/>
      <path fill="none" stroke="var(--app-tertiary)" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" d="M0 136 52 130 104 132 156 118 208 124 260 110 312 118 364 104 420 112"/>
      <path fill="none" stroke="var(--app-secondary)" stroke-width="3" stroke-dasharray="6 6" stroke-linecap="round" d="M0 92 52 78 104 84 156 60 208 68 260 46 312 54 364 34 420 42"/>
    </svg>`;
  const names = ['NightOwl', 'Mira', 'Kai'];
  const art = {
    style: `<div class="launch-shots">${styles.map(([key,label],i)=>`<div data-window="${key}" ${i?'hidden':''}>${shot(key,`${label} · ${alt}`)}</div>`).join('')}</div>
      <div class="segments" role="group" aria-label="${alt}" hidden>${styles.map(([key,label],i)=>`<button type="button" data-style="${key}" aria-pressed="${!i}">${icon('check')}${label}</button>`).join('')}</div>`,
    launch: `<div class="join-frame" role="img" aria-label="${alt}">${shot('join')}<div class="recents">${t.recent}${recentGame(t)}${recentGame(t,true)}</div></div>`,
    mods: `<div class="mods-frame" role="img" aria-label="${alt}">${shot('fonts')}${shot('flags')}</div>`,
    overlay: `<div class="overlay-frame">${shot('overlay',alt)}</div>`,
    replay: `<div class="replay-scene" role="img" aria-label="${alt}"><img src="/art/valley.svg" alt="" loading="lazy" width="840" height="510"><div class="island">${logo()}<div><b>${t.saved}</b><small>${t.simulated}</small></div>${icon('checkCircle')}</div></div>
        <button type="button" class="button demo" hidden>${icon('replay')}${t.demo}</button>`,
    live: `<div class="dm-scene" role="img" aria-label="${alt}"><img src="/art/valley.svg" alt="" loading="lazy" width="840" height="510">
        <div class="dm-layer">${names.map((name,i)=>`<span class="dm-bubble"><b>@${name}</b>${t.demos.live.messages[i]}</span>`).join('')}</div>
        <div class="dm-reply"><span>${t.demos.live.placeholder}</span>${keys('Enter')}</div></div>`,
    history: `<div class="history-frame" role="img" aria-label="${alt}">
        <div class="history-stats"><div><b>12h 40m</b><small>${t.demos.history.total}</small></div><div><b>34</b><small>${t.demos.history.sessions}</small></div><div><b>2h 15m</b><small>${t.demos.history.home}</small></div></div>
        <div class="history-chart">${chart}<div class="history-legend"><span><i style="background:var(--app-primary)"></i>${t.demos.history.total}</span><span><i style="background:var(--app-tertiary)"></i>${t.demos.history.home}</span><span><i style="background:var(--app-secondary)"></i>${t.demos.history.sessions}</span></div></div>
      </div>`,
    friends: `<div class="friends-frame" role="img" aria-label="${alt}">
        <div class="friends-head"><b>${t.demos.friends.title}</b><span>${t.demos.friends.inGame}</span></div>
        ${names.map((name,i)=>`<div class="friend-row"><i>${name[0]}</i><span><b>${name}</b><small>${t.demos.friends.playing}</small></span><em>${t.demos.friends.join}</em></div>`).join('')}
      </div>`,
    integrations: `<div class="integration-frame" role="img" aria-label="${alt}"><div>${icon('hub')}Discord${shot('discord')}</div><div>${icon('film')}Bilibili${shot('linker')}</div></div>`,
  };
  return `<div class="art">${art[id]}</div>`;
}

function features(t,home) {
  const badges = {style:['palette','7-sided-cookie'], launch:['play','slanted'], mods:['puzzle','sunny'], overlay:['gamepad','4-leaf-clover'],replay:['replay','arch'],live:['film','arch'],history:['dashboard','7-sided-cookie'],friends:['hub','sunny'],integrations:['hub','12-sided-cookie']};
  const rows = Object.entries(t.sections).map(([id,[label,title,body,alt]])=>{
    const [glyph,shape]=badges[id];
    return `<article class="feature ${id}" id="${id}">
      <div class="feature-copy"><div class="eyeline"><m3e-shape name="${shape}">${icon(glyph)}</m3e-shape>${label}</div>
        <h3>${title}</h3><p>${inline(body,t,home)}</p>
        ${id==='replay'?`<p class="requirement">${t.clipHint} ${link(`${guide}#即时回放与持续录制ffmpeg`,t.capture)}</p>`:''}
      </div>
      ${featureArt(id,t,alt)}
    </article>`;
  }).join('');
  return `<section class="features wrap" id="features"><h2 class="section-title">${t.featuresTitle}<svg viewBox="0 0 50 50" aria-hidden="true"><path d="M8 22 12 5M19 29 35 13M26 40 46 37"/></svg></h2>${rows}</section>`;
}

function landing(t, home) {
  return `<section class="hero wrap"><div class="intro">
    <h1 id="content" tabindex="-1">VStarstrap.<svg aria-hidden="true" viewBox="0 0 232 26" fill="none"><path d="M4 20C28 10 70 11 99 15C144 22 177 18 228 5" stroke="currentColor" stroke-width="8" stroke-linecap="round"/></svg></h1>
    <p>${t.intro.map(line=>`<span>${line}</span>`).join('')}</p>
    <div class="actions">${downloadLink(home,t)}<a class="button tonal" href="${repo}">${icon('github')}GitHub</a></div>
    <div class="platform">${t.platform}</div>
    </div>${preview(t)}</section>
    ${features(t,home)}
    <section class="faq wrap" id="faq" aria-labelledby="questions"><div><h2 id="questions">${t.faq}</h2>${link(issues,t.report,'text-link')}</div>
      <div class="questions">${t.questions.map(([q,a],i)=>`<details ${!i?'open':''}><summary>${icon('chevronDown')}${q}</summary><p>${inline(a,t,home)}</p></details>`).join('')}</div>
    </section>
    <section class="project-note wrap" aria-labelledby="project-note-title">
      <div class="project-note-copy">
        <h2 id="project-note-title">${t.projectNoteTitle}</h2>
        <p>${inline(t.projectNoteBody,t,home)}</p>
      </div>
      <div class="actions">
        ${link(discussions,t.discussionsLabel,'button tonal')}
        ${link(issues,t.report,'button tonal')}
        ${link(pulls,t.prLabel,'button tonal')}
      </div>
    </section>
    <div class="endcap wrap">${logo()}<b>VStarstrap.</b>${downloadLink(home,t)}</div>`;
}

function releaseBlock(d, preview = false) {
  const channel = preview ? 'preview' : 'stable';
  const title = preview ? 'preview-title' : 'release-title';
  return `<section id="${channel}-release" class="release-block" aria-labelledby="${title}" ${preview?'hidden':''}>
    <h2 aria-live="polite" id="${title}">${preview?'':d.loading}</h2>
    <p class="release-description"></p>
    ${preview ? `<p id="preview-warning">${d.previewWarning}</p>` : ''}
    <div class="actions">
      ${preview ? `<a id="preview-asset" class="button primary" aria-describedby="preview-warning" hidden>${icon('download')}${d.previewDirect}</a>` : `
        <a id="asset" class="button primary" hidden>${icon('download')}${d.direct}</a>
        <button id="retry" type="button" class="button primary" hidden>${icon('refresh')}${d.retry}</button>
        <a id="build-guide" class="button primary" href="${repo}#快速构建" hidden>${icon('book')}${d.build}</a>`}
      <a class="button tonal proxy-asset" hidden rel="noreferrer noopener" referrerpolicy="no-referrer" aria-describedby="${title} ${channel}-proxy-note">${icon('gauge')}${d.proxy}</a>
    </div>
    <p class="proxy-note" id="${channel}-proxy-note" hidden>${d.proxyNote}</p>
    <div class="hash" hidden><b>SHA-256</b><code></code><button type="button" class="tool" aria-label="${d.copy}" aria-describedby="${title}">${icon('copy')}</button><span role="status"></span></div>
    <div class="release-links">
      <a hidden class="text-link release-notes" aria-describedby="${title}">${d.release}${icon('external')}</a>
      ${link(releases,'GitHub Releases','text-link all-releases')}
    </div>
  </section>`;
}

function downloadPage(t) {
  const d = t.downloads;
  return `<section class="download-hero wrap"><div class="release">
      <h1 id="content" tabindex="-1">${d.title}</h1>
      <div class="system">${icon('windows')}${d.subtitle}</div>
      <div id="release-panel" data-status="loading">
        ${releaseBlock(d)}
        ${releaseBlock(d,true)}
      </div>
      <noscript><style>#release-panel{display:none}</style><a class="text-link" href="${releases}">${d.offline}</a></noscript>
    </div>
    <div class="setup-illustration">${tide()}${shot('installer',d.installerAlt)}</div></section>
    <section class="install wrap"><h2>${d.instructions}</h2>
      <ol>${d.steps.map(([title,description])=>`<li><div><h3>${title}</h3><p>${description}</p></div></li>`).join('')}</ol>
      ${link(`${repo}/blob/main/installer/README.md`,d.more,'text-link')}
    </section>`;
}

export function renderPage(language, page, origin) {
  const t = language==='zh' ? zh : en;
  const download = page==='download', home=hrefs[language], slug=download?'download/':'';
  const title=download?t.downloadTitle:t.homeTitle, description=download?t.downloadDescription:t.description;
  const other=language==='zh'?'en':'zh', alternate=hrefs[other]+slug;
  const url=origin+home+slug;
  return `<!doctype html>
<html lang="${t.lang}">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <meta name="color-scheme" content="light dark">
  <link id="site-icon" rel="icon" href="/brand/vstarstrap-light.svg" type="image/svg+xml">
  <script>
    (() => {
      const root=document.documentElement, seeds=${JSON.stringify(seeds)};
      let seed, scheme;
      try { seed=localStorage.getItem('vstarstrap:seed'); scheme=localStorage.getItem('vstarstrap:scheme'); } catch {}
      if (scheme==='dark'||scheme==='light') root.dataset.scheme=document.querySelector('meta[name=color-scheme]').content=scheme;
      root.dataset.seed=seeds.includes(seed)?seed:seeds[0];
      root.style.setProperty('--seed',root.dataset.seed);
      root.dataset.mode=root.dataset.scheme||(matchMedia('(prefers-color-scheme: dark)').matches?'dark':'light');
      document.getElementById('site-icon').href='/screenshots/'+root.dataset.seed.slice(1).toLowerCase()+'-'+root.dataset.mode+'/icon.svg';
    })();
  </script>
  <title>${title}</title>
  <meta name="description" content="${description}">
  ${origin?`<link rel="canonical" href="${url}"><meta property="og:url" content="${url}">`:''}
  <link vite-ignore rel="alternate" hreflang="zh-CN" href="${origin}/${slug}">
  <link vite-ignore rel="alternate" hreflang="en" href="${origin}/en/${slug}">
  <link vite-ignore rel="alternate" hreflang="x-default" href="${origin}/${slug}">
  <meta property="og:type" content="website"><meta property="og:site_name" content="VStarstrap.">
  <meta property="og:title" content="${title}"><meta property="og:description" content="${description}">
  <meta property="og:locale" content="${t.locale}"><meta property="og:image" content="${origin}/brand/share.png">
  <meta property="og:image:width" content="1200"><meta property="og:image:height" content="630">
  <meta name="twitter:card" content="summary_large_image">
  <link rel="preload" href="/fonts/inter.woff2" as="font" type="font/woff2" crossorigin>
  ${language==='zh'?'<link rel="preload" href="/fonts/notosanssc.woff2" as="font" type="font/woff2" crossorigin>':''}
  <link rel="stylesheet" href="/src/styles/main.css">
  <script type="module" src="/src/scripts/site.js"></script>
</head>
<body>
  ${header(t,home,alternate,download)}
  <main>${download?downloadPage(t):landing(t,home)}</main>
  ${footer(t,home)}
  ${download?`<script type="application/json" id="messages">${JSON.stringify(t.downloads)}</script>`:''}
</body></html>`;
}
