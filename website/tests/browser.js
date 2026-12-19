import assert from 'node:assert/strict';
import { mkdir } from 'node:fs/promises';
import { preview } from 'vite';
import { chromium } from 'playwright-core';

const server = await preview({preview:{host:'127.0.0.1',port:0,open:false}});
const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
const output = 'test-results';
await mkdir(output,{recursive:true});
let browser;
const errors = [];
const fixtures = {
  unpublished: {status:'unpublished'},
  missing: {status:'missing',tag:'v1.2.3',page:'https://github.com/IFIAnder/VStarStrap/releases/tag/v1.2.3'},
  ready: {status:'ready',tag:'v1.2.3',page:'https://github.com/IFIAnder/VStarStrap/releases/tag/v1.2.3',
    published:'2026-12-12T10:00:00Z',bytes:20012900,sha256:'b4'.repeat(32),
    url:'https://github.com/IFIAnder/VStarStrap/releases/download/v1.2.3/VStarStrap_1.2.3_x64-setup.exe'},
  error: {status:'error'},
};
const alpha = {status:'ready', tag:'v0.1.1-alpha',page:'https://github.com/IFIAnder/VStarStrap/releases/tag/v0.1.1-alpha',
  published:'2026-12-18T23:04:04Z',bytes:66623339,sha256:'ae'.repeat(32),
  url:'https://github.com/IFIAnder/VStarStrap/releases/download/v0.1.1-alpha/VStarStrap_0.1.1-alpha_x64-setup.exe'};
async function create(width, height, colorScheme='light', reducedMotion='reduce', state='unpublished', preview) {
  const page=await browser.newPage({viewport:{width,height},colorScheme,reducedMotion});
  page.setDefaultTimeout(5500);
  page.on('pageerror',e=>errors.push(e.message));
  page.on('console',msg=>{if(msg.type()==='error' && !msg.text().includes('502'))errors.push(msg.text())});
  await page.route('**/api/release',route=>{
    const response=fixtures[state];
    if(state==='error')state='ready';
    return route.fulfill({json:{...response,preview},status:response.status==='error'?502:200});
  });
  return page;
}
async function open(page,path) {
  const result=await page.goto(origin+path);
  assert.equal(result.status(),200,path);
  await page.waitForSelector('.theme-toggle');
  await page.evaluate(async()=>{
    const pictures=[...document.images];
    await Promise.all(pictures.map(img=>{img.loading='eager';return img.decode()}));
    await document.fonts.ready;
  });
}
async function checkLayout(page) {
  const {width}=page.viewportSize();
  const issues=await page.evaluate(()=>{
    const issues=[];
    if (document.documentElement.scrollWidth>innerWidth) issues.push('horizontal overflow');
    for (const el of document.querySelectorAll('.nav-wrap,.pane,.compact,.rail,.segments,.colors, .window .stats>div,.join-frame,.mods-frame,.integration-frame,.release,.actions,.intro,.feature-copy,summary,.hash,footer')) {
      if(!el.offsetWidth)continue;
      if (el.scrollWidth>el.clientWidth+1 || el.scrollHeight>el.clientHeight+1) issues.push(`${el.className}: ${el.scrollWidth}/${el.clientWidth} ${el.scrollHeight}/${el.clientHeight}`);
    }
    for (const el of document.querySelectorAll('a, button, summary')) {
      if (el.classList.contains('skip') || !el.offsetWidth)continue;
      const rect = el.getBoundingClientRect();
      if (rect.right>innerWidth+1 || rect.left< -1)issues.push('out of view: '+el.outerHTML.slice(0,80));
    }
    return issues;
  });
  assert.deepEqual(issues,[],`${width} ${page.url()}: ${issues.join(', ')}`);
}
async function checkTheme(page, seed, mode) {
  const dir = '/screenshots/' + seed.slice(1).toLowerCase() + '-' + mode + '/';
  const result = await page.evaluate(async () => {
    const app = document.querySelector('#preview-theme');
    if (app) await app.updateComplete;
    const items = [...document.querySelectorAll('.logo,.shot')];
    const urls = new Set(items.map(el=>getComputedStyle(el).backgroundImage));
    await Promise.all([...urls].map(async url=>{
      const image = new Image();
      image.src = url.split('"')[1];
      await image.decode();
    }));
    return {
      favicon:document.querySelector('link[rel=icon]').getAttribute('href'),
      logos:items.filter(i=>i.matches('.logo')).map(el=>getComputedStyle(el).backgroundImage),
      shots:items.filter(i=>i.matches('.shot')).map(el=>getComputedStyle(el).backgroundImage),
      checked:document.querySelector('input:checked')?.value,
      primary:getComputedStyle(document.querySelector('.nav-download')).backgroundColor,
      launch:app && getComputedStyle(document.querySelector('.launch-action b')).backgroundColor,
    };
  });
  assert.equal(result.favicon,dir+'icon.svg');
  assert.ok(result.logos.length>=2 && result.logos.every(url=>url.includes(result.favicon)), 'all logos must match the favicon');
  assert.ok(result.shots.length>0 && result.shots.every(url=>url.includes(dir)), 'all component screenshots must match the active palette');
  if(result.launch) assert.equal(result.checked,seed);
  return result;
}
async function audit(page) {
  if(!await page.evaluate(()=>Boolean(window.axe))) await page.addScriptTag({path:'node_modules/axe-core/axe.min.js'});
  const violations=await page.evaluate(async()=>{
    const result=await window.axe.run(document,{runOnly:{type:'tag',values:['wcag2a','wcag2aa','wcag21a','wcag21aa','wcag22aa']}});
    return result.violations.map(v=>[v.id,v.nodes.slice(0,3).map(n=>[n.target,n.failureSummary])]);
  });
  if(violations.length)errors.push(JSON.stringify([page.url(),violations]));
}
async function screenshot(page,name,fullPage=false) {
  await page.screenshot({path:`${output}/${name}.png`,fullPage,animations:'disabled'});
}
try {
  browser=await chromium.launch(process.env.CHROME_BIN?{executablePath:process.env.CHROME_BIN}:{channel:'chrome'});
  for(const [w,h] of [[1920,1080],[1440,940],[1280,830],[1024,820],[960,970],[768,1024],[390,844],[360,800],[320,720]]) {
    const page=await create(w,h,w===1280||w===360?'dark':'light');
    for (const path of ['/','/en/','/download/','/en/download/']) {
      await open(page,path);
      assert.equal(await page.locator('html').getAttribute('lang'),path.startsWith('/en/')?'en':'zh-CN');
      assert.equal(await page.locator('h1').count(),1);
      await checkLayout(page);
      if(w===1440||w===360) await audit(page);
      if([1440,1280,390].includes(w) && !path.includes('en/')) {
        const file = (path==='/'?'home':'download')+'-'+w;
        await screenshot(page,file);
        if(w!==1280)await screenshot(page,file+'-full',true);
      }
    }
    await page.close();
    console.log(`${w}px: 4 layouts OK`);
  }
  {
    const page=await create(1366,900);
    await open(page,'/');
    const colors=new Set(), buttons=new Set();
    for (const mode of ['dark','light']) {
      await page.emulateMedia({colorScheme:mode});
      await page.waitForFunction(mode=>document.documentElement.dataset.mode===mode,mode);
      for(const radio of await page.locator('input[name=seed]').all()) {
        await radio.check();
        const rendered=await checkTheme(page,await radio.inputValue(),mode);
        colors.add(rendered.launch);
        buttons.add(rendered.primary);
        await audit(page);
      }
    }
    assert.equal(colors.size,16,'every seed and scheme must change the rendered launch control');
    assert.equal(buttons.size,16,'every seed and scheme must change the site buttons');
    await page.keyboard.press('ArrowLeft');
    assert.equal(await page.locator('input:checked').inputValue(),'#0F766E');
    await page.locator('input[name=seed]').nth(1).check();
    await checkTheme(page,'#6750A4','light');
    await screenshot(page,'preview-purple');
    await page.locator('.theme-toggle').click();
    assert.equal(await page.evaluate(()=>document.querySelector('#preview-theme').isDark),true);
    assert.match(await page.locator('.shot').first().evaluate(el=>getComputedStyle(el).backgroundImage),/6750a4-dark\/windows\.webp/);
    await page.reload();
    assert.equal(await page.locator('html').getAttribute('data-scheme'),'dark');
    await checkTheme(page,'#6750A4','dark');
    await page.locator('.theme-toggle').click();
    assert.equal(await page.locator('html').getAttribute('data-scheme'),null);
    await page.emulateMedia({colorScheme:'dark'});
    await page.waitForFunction(()=>document.querySelector('#preview-theme').isDark);
    await page.emulateMedia({colorScheme:'light'});
    for (const id of ['minimal','vista','fluent','m3e']) {
      await page.click(`[data-style=${id}]`);
      assert.equal(await page.locator('[data-window]:visible').getAttribute('data-window'),id);
    }
    await page.click('.demo');
    await page.locator('summary').nth(2).focus();
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('details[open]').count(),2);
    await page.keyboard.press('Space');
    assert.equal(await page.locator('details[open]').count(),1);
    await page.locator('#navigation a[href="/#faq"]').click();
    await page.locator('#language').click();
    await page.waitForURL(origin+'/en/#faq');
    await checkTheme(page,'#6750A4','light');
    await page.click('.nav-download');
    await page.waitForURL(origin+'/en/download/');
    await page.click('#language');
    await page.waitForURL(origin+'/download/');
    await checkTheme(page,'#6750A4','light');
    await page.close();
    console.log('8 palettes, system + pinned scheme, splash styles, keyboard, FAQ, routes OK');
  }
  {
    const page=await create(390,840,'dark','no-preference');
    await open(page,'/');
    await page.click('.menu-trigger');
    await page.waitForSelector('#navigation:popover-open');
    await page.keyboard.press('Escape');
    assert.equal(await page.isVisible('#navigation'),false);
    await page.click('.menu-trigger');
    await page.click('#navigation a[href="/#features"]');
    await page.waitForURL(origin+'/#features');
    assert.equal(await page.isVisible('#navigation'),false);
    await page.click('.demo');
    assert.ok(await page.locator('.island').evaluate(el=>el.getAnimations().length>0));
    await page.emulateMedia({reducedMotion:'reduce'});
    await page.setViewportSize({width:1280,height:820});
    await page.waitForSelector('.menu-trigger',{state:'hidden'});
    await page.emulateMedia({forcedColors:'active'});
    await checkLayout(page);
    await page.close();
    console.log('narrow menu, animation, resize and forced colors OK');
  }
  for(const state of Object.keys(fixtures)) {
    const page=await create(390,844,'light','reduce',state);
    await open(page,'/download/');
    await page.waitForSelector(`[data-status=${state}]`);
    await checkLayout(page);
    assert.equal(await page.isVisible('#asset'),state==='ready');
    assert.equal(await page.isVisible('#stable-release .proxy-asset'),state==='ready');
    assert.equal(await page.isVisible('#build-guide'),state==='unpublished');
    if(state==='error') {await page.click('#retry');await page.waitForSelector('[data-status=ready]')}
    if(state==='ready'||state==='error') {
      assert.equal(await page.locator('#asset').getAttribute('href'),fixtures.ready.url);
      assert.equal(await page.locator('#stable-release .proxy-asset').getAttribute('href'),`https://gh-proxy.org/${fixtures.ready.url}`);
      assert.equal(await page.locator('#stable-release .hash code').textContent(),fixtures.ready.sha256);
      await page.evaluate(()=>Object.defineProperty(navigator,'clipboard',{value:{writeText: async value=>window.testDigest=value}}));
      await page.click('.hash button');
      assert.equal(await page.evaluate(()=>window.testDigest),fixtures.ready.sha256);
      await page.setViewportSize({width:990,height:840});
      await checkLayout(page);
    }
    await page.close();
  }
  console.log('All 4 download states + retry and checksum OK');
  for (const state of ['unpublished','missing','ready']) {
    const page=await create(360,800,'light','reduce',state,alpha);
    for (const path of ['/download/','/en/download/']) {
      await open(page,path);
      const both=state==='ready';
      await page.waitForSelector('#preview-asset');
      assert.equal(await page.isVisible('#asset'),both);
      assert.equal(await page.isVisible('#build-guide'),false);
      assert.equal(await page.locator('.all-releases:visible').count(),1);
      assert.equal(await page.locator('#preview-asset').getAttribute('href'),alpha.url);
      const proxy=page.locator('#preview-release .proxy-asset');
      assert.equal(await proxy.getAttribute('href'),`https://gh-proxy.org/${alpha.url}`);
      assert.equal(await proxy.getAttribute('referrerpolicy'),'no-referrer');
      assert.equal(await proxy.innerText(),path.startsWith('/en/')?'GH Proxy mirror':'GH Proxy 加速');
      assert.equal(await page.locator('#preview-asset').innerText(),path.startsWith('/en/')?'Download preview':'下载测试版');
      assert.equal(await page.locator('#preview-release .release-notes').getAttribute('href'),alpha.page);
      assert.ok((await page.locator('#preview-title').innerText()).includes(alpha.tag));
      assert.equal(await page.locator('#preview-release .hash code').textContent(),alpha.sha256);
      await page.evaluate(()=>Object.defineProperty(navigator,'clipboard',{value:{writeText:async value=>window.testDigest=value}}));
      await page.click('#preview-release .hash button');
      assert.equal(await page.evaluate(()=>window.testDigest),alpha.sha256);
      if (both) {
        assert.equal(await page.locator('#asset').getAttribute('href'),fixtures.ready.url);
        assert.equal(await page.locator('#stable-release .proxy-asset').getAttribute('href'),`https://gh-proxy.org/${fixtures.ready.url}`);
        await page.click('#stable-release .hash button');
        assert.equal(await page.evaluate(()=>window.testDigest),fixtures.ready.sha256);
      }
      await checkLayout(page);
      await audit(page);
      await page.setViewportSize({width:1440,height:940});
      await checkLayout(page);
      await page.setViewportSize({width:360,height:800});
    }
    await page.close();
  }
  console.log('Preview-only and dual-channel downloads, localized labels, links and independent checksums OK');
  for (const invalid of [{sha256:null},{url:alpha.url+'?extra=1'},{url:alpha.url.replace('github.com','other.example')}]) {
    const page=await create(320,720,'light','reduce','unpublished',{...alpha,...invalid});
    await open(page,'/download/');
    await page.waitForSelector('#preview-asset');
    assert.equal(await page.isVisible('.proxy-asset'), false);
    assert.equal(await page.locator('.proxy-asset[href]').count(),0);
    await page.close();
  }
  assert.deepEqual(errors,[]);
  console.log('No JS/console errors or axe WCAG A/AA violations in audited views.');
} finally {
  await browser?.close();
  server.httpServer.close();
}
