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

  function apply(seedHex, scheme, variant) {
    const [h, sat] = hexToHsl(seedHex);
    const isDark = scheme !== 'light';
    const isMono = variant === 'monochrome';
    const boost = variant === 'vibrant' ? 1.25 : variant === 'expressive' ? 1.15 : 1;
    const pSat = isMono ? 0 : Math.min(92, Math.max(40, Math.round(sat * boost)));
    const sHue = variant === 'expressive' ? (h + 25) % 360 : h;
    const sSat = isMono ? 0 : Math.min(38, Math.max(18, Math.round(pSat * 0.36)));
    const nSat = isMono ? 0 : 10;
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
      '--sys-primary': hsl(h, pSat, 72),
      '--sys-on-primary': hsl(h, pSat, 14),
      '--sys-primary-container': hsl(h, Math.max(pSat - 8, 0), 23),
      '--sys-on-primary-container': hsl(h, Math.min(pSat + 10, 95), 90),
      '--sys-secondary-container': hsl(sHue, sSat, 25),
      '--sys-on-secondary-container': hsl(sHue, sSat, 90),
      '--sys-error': '#ffb4ab',
      '--sys-on-error': '#690005',
      '--sys-error-container': '#6b1d1c',
      '--sys-on-error-container': '#ffdad6'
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
      '--sys-primary': hsl(h, pSat, 34),
      '--sys-on-primary': '#ffffff',
      '--sys-primary-container': hsl(h, Math.min(pSat + 10, 92), 86),
      '--sys-on-primary-container': hsl(h, pSat, 13),
      '--sys-secondary-container': hsl(sHue, sSat + 10, 86),
      '--sys-on-secondary-container': hsl(sHue, sSat, 14),
      '--sys-error': '#ba1a1a',
      '--sys-on-error': '#ffffff',
      '--sys-error-container': '#ffdad6',
      '--sys-on-error-container': '#410002'
    };

    const root = document.documentElement;
    Object.entries(tokens).forEach(([k, v]) => root.style.setProperty(k, v));
    root.style.colorScheme = isDark ? 'dark' : 'light';
  }

  return { apply };
})();
