// Optional maintenance task: run after building the launcher in the parent directory.
// Capture the real web components in fresh browser profiles. No Tauri or user data.
import { preview } from 'vite';
import { chromium } from 'playwright-core';
import { writeFile, mkdir } from 'node:fs/promises';
import sharp from 'sharp';
import assert from 'node:assert/strict';
import { seeds } from '../src/seeds.js';

const output = 'public/screenshots';
const server = await preview({configFile:false,root:'..',preview:{host:'127.0.0.1',port:0,open:false}});
const base = `http://127.0.0.1:${server.httpServer.address().port}/`;
const browser = await chromium.launch(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:{channel:'chrome'});
const palettes = [];
let positions;

// One sheet per group, not one network request per control. Leave a few pixels
// between shots so fractional scaling cannot sample an adjacent screenshot.
async function sheet(dir, id, shots) {
  const width = Math.max(...shots.map(s=>s.width));
  const height = shots.reduce((h,s)=>h+s.height+6,0)-6;
  let y=0;
  const rules=[];
  const composite=shots.map(({name,input,width:w,height:h})=>{
    rules.push(`.shot-${name} { aspect-ratio:${w}/${h}; background-image:var(--shot-${id}); background-size:${+(width*100/w).toFixed(6)}% auto; background-position:0 ${+(y*100/(height-h||1)).toFixed(6)}% }`);
    const top=y;
    y+=h+6;
    return {input,left:0,top};
  });
  await sharp({create:{width,height,channels:3,background:'#888'}}).composite(composite).webp({quality:92,effort:5}).toFile(`${dir}/${id}.webp`);
  return rules.join('\n');
}

async function capture(seed,mode) {
  const dir=`${output}/${seed.slice(1).toLowerCase()}-${mode}`;
  await mkdir(dir,{recursive:true});
  const page=await browser.newPage({viewport:{width:1390,height:1080},deviceScaleFactor:2,colorScheme:mode,reducedMotion:'reduce'});
  page.setDefaultTimeout(7500);
  await page.route('**/*',r=>r.request().url().startsWith(base)?r.continue():r.abort());
  const settle=()=>page.evaluate(async()=>{
    await document.fonts.ready;
    await document.querySelector('m3e-theme').updateComplete;
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  });
  const take=async (name,loc,width=1190)=>{
    await page.mouse.move(0,0);
    await settle();
    const png=await loc.screenshot({animations:'disabled'});
    const {data:input,info}=await sharp(png).resize({width,withoutEnlargement:true}).png().toBuffer({resolveWithObject:true});
    return {name,input,width:info.width,height:info.height};
  };
  const menu=async id=>{
    await page.locator(`#desktopNav [data-page=${id}]`).click();
    await page.waitForSelector(`#page-${id}.active`);
  };
  await page.goto(base);
  await page.waitForSelector('#splashPreviewBox .launch-block',{state:'attached'});
  if(mode==='light')await page.locator('#quickThemeBtn').click();
  await menu('appearance');
  await page.locator(`#seedSwatches [data-color="${seed}"]`).click();
  await settle();
  await page.addStyleTag({content:`#page-home .group-wrap,#page-mods .group-wrap,#page-fastflags .solid-card,#page-integrations .m3e-list-item{width:660px!important;max-width:none}
  .preview-stage{height:530px;width:560px} .preview-stage .launch-block{transform:none!important;scale:1!important;box-shadow:none!important} .action-dock,.bottom-bar{display:none!important}`});
  const palette=await page.evaluate(()=>{
    const app=document.querySelector('#appTheme');
    const computed=getComputedStyle(app);
    const colors={};
    for (const key of ['primary','on-primary','secondary','tertiary','surface','surface-container-low','surface-container-high','on-surface','on-surface-variant','tertiary-container']) {
      colors[key]=computed.getPropertyValue('--sys-'+key).trim();
    }
    const brand=decodeURIComponent(document.querySelector('link[rel=icon]').href.split(',')[1]);
    return {colors,brand,actual:app.color,scheme:app.scheme};
  });
  assert.equal(palette.actual.toLowerCase(),seed.toLowerCase());
  assert.equal(palette.scheme,mode);
  assert.ok(palette.brand.includes('<svg'));
  assert.ok(Object.values(palette.colors).every(Boolean));
  const mark=palette.brand.replace(/<!--[\s\S]*?-->/g,'').replace(/\s+/g,' ');
  await writeFile(`${dir}/icon.svg`,mark+'\n');
  const windows=[];
  for(const style of ['m3e','fluent','vista','minimal']) {
    await page.locator(`#splashStyleChips [data-style=${style}]`).click();
    windows.push(await take(style,page.locator(`#splashPreviewBox .launch-block[data-style=${style}]`)));
  }
  const controls=[];
  await menu('home'); controls.push(await take('join',page.locator('#page-home .group-wrap').first()));
  await menu('mods'); controls.push(await take('fonts',page.locator('#page-mods .group-wrap').first()));
  await menu('fastflags'); controls.push(await take('flags',page.locator('#page-fastflags .solid-card').first()));
  await menu('integrations');
  controls.push(await take('linker',page.locator('#rbLinker .m3e-list-item').first()));
  controls.push(await take('discord',page.locator('.m3e-list-item').filter({has:page.locator('#discordRpcLabel')})));
  await page.setViewportSize({width:940,height:606});
  await page.goto(base+'installer/');
  await page.waitForSelector('.page-scroll:not([inert])');
  await page.evaluate(({seed,mode})=>window.VStarstrapInstallerAPI.setTheme({seed,scheme:mode,variant:'vibrant'}),{seed,mode});
  const installer=await take('installer',page.locator('.installer-shell'),1600);
  await page.setViewportSize({width:412,height:790});
  await page.goto(base+'overlay.html');
  await page.waitForSelector('#drawer[data-shown]');
  await page.evaluate(({mode,seed})=>{
    const $=id=>document.getElementById(id);
    $('appTheme').setAttribute('scheme',mode); $('appTheme').setAttribute('color',seed);
    window.VStarstrapMonet.apply(seed,mode,'vibrant',false);
    // Anonymous demonstration state; no running game, microphone or account.
    $('experience').textContent='Roblox Player'; $('region').textContent='公开服务器'; $('roomActions').hidden=false;
    for (const key of ['copy','rejoin','save','record','rpc','volume','mute']) $(key).disabled=false;
    $('volumeThumb').value=68; $('percent').textContent='68%'; $('rpcHint').textContent='正在共享游戏状态'; $('rpc').checked=true;
    $('replayStatus').textContent='即时回放已就绪'; $('saveChord').hidden=false; $('saveChord').textContent='Alt + Shift + S'; $('feedback').textContent='按 Esc 返回游戏';
  },{mode,seed});
  controls.push(await take('overlay',page.locator('#drawer')));
  await page.close();
  const css = (await Promise.all([sheet(dir,'windows',windows),sheet(dir,'controls',controls),sheet(dir,'setup',[installer])])).join('\n');
  if (positions) assert.equal(css,positions,'inconsistent screenshot bounds between themes');
  positions=css;
  palettes.push({seed,mode,colors:palette.colors});
  console.log(dir,palette.colors.primary);
}

try {
  for(const seed of seeds) await Promise.all(['light','dark'].map(mode=>capture(seed,mode)));
  const css=['/* Generated from the launcher by npm run capture. */',positions];
  for (const seed of seeds) for(const mode of ['light','dark']) {
    const {colors}=palettes.find(p=>p.seed===seed&&p.mode===mode);
    const dir=`/screenshots/${seed.slice(1).toLowerCase()}-${mode}`;
    const rules=['windows','controls','setup','icon'].map(id=>`  --shot-${id}:url('${dir}/${id}.${id==='icon'?'svg':'webp'}');`);
    for(const [key,val] of Object.entries(colors))rules.push(`  --app-${key}:${val};`);
    const block=`{\n${rules.join('\n')}\n}`;
    if(seed===seeds[0])css.push(mode==='light'?`:root ${block}`:`@media (prefers-color-scheme:dark) { :root:not([data-mode]) ${block} }`);
    css.push(`:root[data-seed="${seed}"][data-mode="${mode}"] ${block}`);
  }
  await writeFile('src/styles/palettes.css',css.join('\n')+'\n');
} finally { await browser.close(); server.httpServer.close() }
