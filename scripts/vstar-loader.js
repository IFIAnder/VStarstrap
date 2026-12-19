// Adapted from the supplied VStarstrap loader. Only the live launch card owns
// SVG ids and a frame clock; the settings thumbnail uses the static artwork.
const beatDuration = 1.65;
const radians = Math.PI / 180;
const droplets = [
  // angle, inner/outer distance, radius, phase, colour
  [-18, 175, 236, 13, 0, 'upper'], [162, 175, 236, 13, 0, 'lower'],
  [26, 182, 228, 8.5, .06, 'lower'], [206, 182, 228, 8.5, .06, 'upper'],
  [-64, 186, 224, 7, .5, 'upper'], [116, 186, 224, 7, .5, 'lower']
];

// Rotation stays on the group, so the harmonic samples are reusable.
const contour = Array.from({ length: 96 }, (_, i) => {
  const a = i * Math.PI / 48;
  return [Math.cos(a), Math.sin(a), Math.cos(8 * a), Math.cos(4 * a)];
});

function cookie(element, angle, base, lobes, coil) {
  let path = '';
  for (const [x, y, a8, a4] of contour) {
    const radius = base + lobes * a8 + coil * a4;
    path += `${path ? 'L' : 'M'}${(radius * x).toFixed(1)} ${(radius * y).toFixed(1)}`;
  }
  element.setAttribute('d', path + 'Z');
  element.setAttribute('transform', `rotate(${angle})`);
}

function wave(phase, amplitude, base) {
  let path = `M-160 ${base}`;
  for (let x = -160; x <= 160; x += 16) {
    const y = base + amplitude * (Math.sin(x / 46 + phase) + .28 * Math.cos(x / 25 - 1.35 * phase));
    path += `L${x} ${y.toFixed(1)}`;
  }
  return path + 'L160 -165H-160Z';
}

function beat(time) {
  const index = Math.floor(time);
  const u = time - index;
  const coil = u < .18 ? Math.sin(u / .18 * Math.PI) : 0;
  const t = (u - .18) / .82;
  const whip = t < 0 ? -.09 * coil : 1 - Math.exp(-5.4 * t) * Math.cos(3.1 * t * Math.PI);
  const pulse = Math.max(0, (u - .16) / .84);
  const impulse = Math.sin(Math.min(1, 2.4 * pulse) * Math.PI) * Math.exp(-2.8 * pulse);
  return { index, coil, whip, impulse, rotation: 14 + (index + whip) * 45 };
}

export function createVStarLoader(host) {
  const svg = document.getElementById('vstarLoaderTemplate').content.firstElementChild.cloneNode(true);
  host.append(svg);
  const parts = Object.fromEntries([...svg.querySelectorAll('[data-vstar]')].map(el => [el.dataset.vstar, el]));
  const drops = droplets.map(([, , , , , color]) => {
    const circle = document.createElementNS(svg.namespaceURI, 'circle');
    circle.setAttribute('fill', `var(--vstar-${color})`);
    parts.drops.append(circle);
    return circle;
  });

  function render(seconds) {
    const time = seconds / beatDuration;
    const { index, coil, whip, impulse, rotation } = beat(time);
    const lag = beat(Math.max(0, seconds - .085) / beatDuration);
    cookie(parts.outer, rotation, 204 - 14 * coil + 13 * impulse,
      18 - 10 * coil + 9 * impulse, 16 * coil - 4 * impulse);
    cookie(parts.inner, lag.rotation + 6 * lag.impulse, 169 - 10 * coil + 10 * lag.impulse,
      14 - 7 * coil + 7 * lag.impulse, 11 * coil);
    const angle = 14 + Math.floor(index / 2) * 90 + (index % 2 ? whip * 90 : impulse * 11 - coil * 6);
    const sx = .94 - .07 * coil + .11 * impulse;
    const sy = .94 - .04 * coil + .04 * impulse;
    parts.emblem.setAttribute('transform', `rotate(${angle}) scale(${sx} ${sy})`);
    const x = -coil * 4 + impulse * 16;
    const y = coil * 4 - impulse * 15;
    parts.up.setAttribute('transform', `translate(${x} ${y})`);
    parts.lo.setAttribute('transform', `translate(${-x} ${-y})`);
    const phase = seconds * 4.2 + (index + whip) * 2.2;
    const amp = 14 + 14 * impulse;
    const crest = -88 + 14 * impulse - 8 * coil;
    parts.upWave.setAttribute('d', wave(phase, amp, crest));
    parts.loWave.setAttribute('d', wave(phase + 1.4, amp, crest));
    droplets.forEach(([start, min, max, r, shift], i) => {
      const life = ((time + shift) % 1 - .16) / .62;
      if (life <= 0 || life >= 1) return drops[i].setAttribute('r', '0');
      const distance = max - (max - min) * (1 - life) ** 3;
      const direction = (start + rotation * .4 + life * 26) * radians;
      drops[i].setAttribute('cx', Math.cos(direction) * distance);
      drops[i].setAttribute('cy', Math.sin(direction) * distance);
      drops[i].setAttribute('r', r * Math.sin(life * Math.PI));
    });
  }

  let frame, previous, elapsed;
  function tick(now) {
    elapsed += Math.min(50, now - (previous ?? now));
    previous = now;
    render(elapsed / 1000);
    frame = requestAnimationFrame(tick);
  }
  return function setRunning(active) {
    if (active === host.classList.contains('animating')) return;
    host.classList.toggle('animating', active);
    if (active) {
      previous = undefined;
      elapsed = 0;
      render(0);
      frame = requestAnimationFrame(tick);
    } else {
      cancelAnimationFrame(frame);
    }
  };
}
