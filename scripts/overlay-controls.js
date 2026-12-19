// The M3E connected group supplies radio semantics and exclusive selection.
// A setting always needs one value, including on a second click of the active item.
export function bindChoice(group, change) {
  const choices = [...group.children];
  const select = value => {
    for (const button of choices) {
      button.selected = button.value === value;
      button.tabIndex = button.selected ? 0 : -1;
    }
  };
  for (const button of choices) {
    button.addEventListener('beforeinput', e => { if (button.selected) e.preventDefault(); });
    button.addEventListener('change', () => {
      if (!button.selected) return;
      select(button.value);
      change(button.value);
    });
    button.addEventListener('keydown', event => {
      const step = { ArrowLeft: -1, ArrowUp: -1, ArrowRight: 1, ArrowDown: 1 }[event.key];
      if (!step || event.altKey || event.metaKey || event.ctrlKey) return;
      event.preventDefault();
      const next = choices[(choices.indexOf(button) + step + choices.length) % choices.length];
      next.focus();
      next.click();
    });
  }
  select(choices.find(b => b.selected)?.value);
  return select;
}

export function duration(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  const two = value => String(value).padStart(2, '0');
  return `${s >= 3600 ? Math.floor(s / 3600) + ':' : ''}${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}

export function applyOverlayTheme(settings) {
  const theme = document.getElementById('appTheme');
  if (settings?.color) {
    for (const key of ['scheme', 'color', 'variant', 'contrast']) {
      if (settings[key]) theme.setAttribute(key, settings[key]);
    }
    theme.setAttribute('motion', settings.expressiveMotion === false ? 'standard' : 'expressive');
  }
  window.VStarstrapMonet.apply(theme.getAttribute('color'), theme.getAttribute('scheme'), theme.getAttribute('variant'), false);
  return theme.updateComplete;
}
