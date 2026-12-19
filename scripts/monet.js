import { Image as TauriImage } from '@tauri-apps/api/image';
import { getCurrentWindow } from '@tauri-apps/api/window';
import markSvg from '../src-tauri/vstarstrap.svg?raw';

window.VStarstrapMonet = (function () {
  function hexToHsl(hex) {
    let h = String(hex || '#C9B6F2').replace('#', '').trim();
    if (h.length === 3) h = h.split('').map(c => c + c).join('');
    const r = parseInt(h.slice(0, 2), 16) / 255;
    const g = parseInt(h.slice(2, 4), 16) / 255;
    const b = parseInt(h.slice(4, 6), 16) / 255;
    const max = Math.max(r, g, b), min = Math.min(r, g, b);
    let hue = 0, s = 0, l = (max + min) / 2;
    if (max !== min) {
      const d = max - min;
      s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
      if (max === r) hue = (g - b) / d + (g < b ? 6 : 0);
      else if (max === g) hue = (b - r) / d + 2;
      else hue = (r - g) / d + 4;
      hue *= 60;
    }
    return [Math.round(hue), Math.round(s * 100), Math.round(l * 100)];
  }

  function rgbToHex(color) {
    if (!color) return '';
    if (color.startsWith('#')) return color.toUpperCase();
    // CSSOM serializes color-mix(in srgb, ...) as fractional sRGB channels.
    const srgb = color.match(/^color\(srgb ([\d.]+) ([\d.]+) ([\d.]+)\)$/);
    if (srgb) return '#' + srgb.slice(1).map(n => Math.round(Number(n) * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
    const match = color.match(/rgba?\((\d+)[,\s]+(\d+)[,\s]+(\d+)/i);
    if (!match) return color;
    const hex = n => Number(n).toString(16).padStart(2, '0').toUpperCase();
    return `#${hex(match[1])}${hex(match[2])}${hex(match[3])}`;
  }

  // Shift the six colours of the supplied artwork together, retaining the
  // contrast between the crests, the two bands and the two outer layers.
  const brandTones = {
    dark: ['#1e1235', '#2a1b4a', '#b99af7', '#9b7be0', '#e7d9ff', '#d2bdfc'],
    light: ['#e3d4ff', '#f1e9ff', '#5b3ba8', '#6e4cc0', '#7c55d6', '#9c7be8']
  };
  const layers = ['outer', 'inner', 'upper', 'upper-wave', 'lower', 'lower-wave'];
  let currentMark, iconTimer;

  async function updateWindowIcon(uri) {
    const source = new Image();
    source.src = uri;
    await source.decode();
    if (currentMark !== uri) return;
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 64;
    const ctx = canvas.getContext('2d');
    ctx.drawImage(source, 0, 0, 64, 64);
    const pixels = ctx.getImageData(0, 0, 64, 64).data;
    const image = await TauriImage.new(new Uint8Array(pixels.buffer), 64, 64);
    try {
      if (currentMark === uri) await getCurrentWindow().setIcon(image);
    } finally {
      await image.close();
    }
  }

  function applyBrand(seed, scheme, variant, nativeIcon) {
    if (!/^#[a-f\d]{6}$/i.test(seed)) seed = '#c9b6f2';
    const [h, s, l] = hexToHsl(seed);
    const tones = brandTones[scheme] || brandTones.dark;
    const palette = {};
    for (const [index, layer] of layers.entries()) {
      const [baseHue, saturation, tone] = hexToHsl(tones[index]);
      const chroma = variant === 'monochrome' ? 0 : saturation * s / 100;
      const shift = (l - 39) * .1;
      palette[layer] = seed.toLowerCase() === '#c9b6f2' && variant !== 'monochrome' ? tones[index]
        : `hsl(${h + baseHue - 259} ${chroma}% ${Math.min(98, tone + shift)}%)`;
    }
    // External SVGs don't inherit the document's custom properties. Bake the
    // same palette into a local vector URL; only Windows needs RGBA pixels.
    const svg = markSvg.replace(/var\(--vstar-([a-z-]+), #[a-fA-F0-9]+\)/g, (_, role) => palette[role]);
    const uri = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
    if (currentMark === uri) return;
    currentMark = uri;
    const style = document.getElementById('appTheme').style;
    for (const [role, color] of Object.entries(palette)) style.setProperty('--brand-' + role, color);
    style.setProperty('--vstar-mark', `url("${uri}")`);
    document.querySelector('link[rel="icon"]').href = uri;
    if (nativeIcon && window.__TAURI_INTERNALS__) {
      clearTimeout(iconTimer);
      iconTimer = setTimeout(() => updateWindowIcon(uri).catch(console.warn), 80);
    }
  }

  function apply(seedHex, scheme, variant, nativeIcon = true) {
    applyBrand(seedHex, scheme, variant, nativeIcon);
    const isDark = scheme !== 'light';
    document.documentElement.style.colorScheme = isDark ? 'dark' : 'light';

    // When <m3e-theme> is defined, official Material Color Utilities HCT tokens
    // (--md-sys-color-*) drive the entire UI via CSS variable binding in tokens.css.
    // Only compute fallback HSL tokens when <m3e-theme> has not hydrated.
    if (customElements.get('m3e-theme')) return;

    const [h, sat] = hexToHsl(seedHex);
    const isMono = variant === 'monochrome';
    const boost = variant === 'vibrant' ? 1.25 : variant === 'expressive' ? 1.15 : 1;
    const pSat = isMono ? 0 : Math.min(92, Math.max(40, Math.round(sat * boost)));
    const sHue = variant === 'expressive' ? (h + 25) % 360 : h;
    const sSat = isMono ? 0 : Math.min(38, Math.max(18, Math.round(pSat * 0.36)));
    const tHue = (h + (variant === 'expressive' ? 110 : 60)) % 360;
    const tSat = isMono ? 0 : Math.min(58, Math.max(26, Math.round(pSat * 0.52)));
    const nSat = isMono ? 0 : (variant === 'vibrant' ? 14 : 10);
    const hsl = (hh, ss, ll) => `hsl(${hh} ${ss}% ${ll}%)`;

    const tokens = isDark ? {
      '--sys-surface': hsl(h, nSat, 8),
      '--sys-surface-container-lowest': hsl(h, nSat, 5),
      '--sys-surface-container-low': hsl(h, nSat, 10.5),
      '--sys-surface-container': hsl(h, nSat, 13.5),
      '--sys-surface-container-high': hsl(h, nSat, 17.5),
      '--sys-surface-container-highest': hsl(h, nSat, 22),
      '--sys-on-surface': hsl(h, Math.min(nSat, 8), 90),
      '--sys-on-surface-variant': hsl(h, Math.min(nSat + 4, 14), 74),
      '--sys-outline': hsl(h, nSat, 56),
      '--sys-outline-variant': hsl(h, nSat, 28),
      '--sys-primary': hsl(h, pSat, 72),
      '--sys-on-primary': hsl(h, pSat, 14),
      '--sys-primary-container': hsl(h, Math.max(pSat - 8, 0), 23),
      '--sys-on-primary-container': hsl(h, Math.min(pSat + 10, 95), 90),
      '--sys-secondary': hsl(sHue, sSat, 76),
      '--sys-on-secondary': hsl(sHue, sSat, 16),
      '--sys-secondary-container': hsl(sHue, sSat, 25),
      '--sys-on-secondary-container': hsl(sHue, sSat, 90),
      '--sys-tertiary': hsl(tHue, tSat, 78),
      '--sys-on-tertiary': hsl(tHue, tSat, 18),
      '--sys-tertiary-container': hsl(tHue, tSat, 27),
      '--sys-on-tertiary-container': hsl(tHue, tSat, 92),
      '--sys-error': '#ffb4ab',
      '--sys-on-error': '#690005',
      '--sys-error-container': '#93000a',
      '--sys-on-error-container': '#ffdad6',
      '--sys-inverse-surface': '#e0e3e5',
      '--sys-inverse-on-surface': '#2b3133'
    } : {
      '--sys-surface': hsl(h, nSat + 8, 97),
      '--sys-surface-container-lowest': '#ffffff',
      '--sys-surface-container-low': hsl(h, nSat + 8, 94),
      '--sys-surface-container': hsl(h, nSat + 8, 91),
      '--sys-surface-container-high': hsl(h, nSat + 8, 87.5),
      '--sys-surface-container-highest': hsl(h, nSat + 8, 84),
      '--sys-on-surface': hsl(h, nSat, 11),
      '--sys-on-surface-variant': hsl(h, nSat + 4, 30),
      '--sys-outline': hsl(h, nSat, 46),
      '--sys-outline-variant': hsl(h, nSat, 76),
      '--sys-primary': hsl(h, pSat, 34),
      '--sys-on-primary': '#ffffff',
      '--sys-primary-container': hsl(h, Math.min(pSat + 10, 92), 86),
      '--sys-on-primary-container': hsl(h, pSat, 13),
      '--sys-secondary': hsl(sHue, sSat, 36),
      '--sys-on-secondary': '#ffffff',
      '--sys-secondary-container': hsl(sHue, sSat + 10, 86),
      '--sys-on-secondary-container': hsl(sHue, sSat, 14),
      '--sys-tertiary': hsl(tHue, tSat, 38),
      '--sys-on-tertiary': '#ffffff',
      '--sys-tertiary-container': hsl(tHue, tSat + 10, 87),
      '--sys-on-tertiary-container': hsl(tHue, tSat, 15),
      '--sys-error': '#ba1a1a',
      '--sys-on-error': '#ffffff',
      '--sys-error-container': '#ffdad6',
      '--sys-on-error-container': '#410002',
      '--sys-inverse-surface': '#2b3133',
      '--sys-inverse-on-surface': '#edf1f3'
    };

    const root = document.documentElement;
    Object.entries(tokens).forEach(([k, v]) => root.style.setProperty(k, v));
  }

  function readComputedHex(el, prop) {
    if (!el) return '';
    const style = getComputedStyle(el);
    return rgbToHex(prop ? style.getPropertyValue(prop).trim() : style.backgroundColor);
  }

  return { apply, readComputedHex };
})();
