const steps = {
  'caption-row-gap': 1,
  'caption-outline-width': 1,
  'letter-spacing': .1,
  'line-height': .01,
  hold: .1,
  'caption-previous-size': 1,
  'caption-current-size': 1,
  'segmentation-chars': 1,
  'segmentation-silence': 5,
  'segmentation-limit': 1,
  'segmentation-overlap': 5,
  'recognition-interim': 5,
  'recognition-min-speech': 5,
  'recognition-vad': .01,
  'recognition-rms': .001,
  'background-opacity': 1,
  'text-opacity': 1,
};

export function wheelValue(value, direction, step, min, max) {
  return Math.max(min, Math.min(max, Number((value + direction * step).toFixed(6))));
}

export function mountRangeWheel(root) {
  for (const range of root.querySelectorAll('input[type="range"]')) {
    const id = range.id.replace(/^smart-/, '');
    const position = id.match(/^caption-(history|current)-position$/);
    const step = position ? 1 : steps[id];
    if (!step) continue;
    const prefix = range.id.startsWith('smart-') ? 'smart-' : '';
    const target = position ? root.querySelector(`#${prefix}caption-${position[1]}-offset-px`) : range;
    if (!target) continue;
    const dragStep = range.step;
    const finerWheel = !position && step < Number(dragStep);
    if (finerWheel) {
      // 原生 range 会把 5ms 值吸附到 25/50ms 网格；滚轮与数值输入时临时细化，拖动仍用原步长。
      const fine = () => { range.step = String(step); };
      range.addEventListener('pointerdown', () => { range.step = dragStep; });
      range.addEventListener('keydown', () => { range.step = dragStep; });
      const number = root.querySelector(`#${range.id}-number`);
      if (number) {
        number.step = String(step);
        number.addEventListener('input', fine, {capture: true});
        number.addEventListener('change', fine, {capture: true});
      }
    }
    range.addEventListener('wheel', event => {
      // Leave browser zoom and horizontal scrolling available.
      if (range.disabled || target.disabled || event.ctrlKey || event.metaKey || !event.deltaY) return;
      event.preventDefault();
      if (finerWheel) range.step = String(step);
      let value = wheelValue(target.valueAsNumber || 0, event.deltaY < 0 ? 1 : -1,
        step, Number(target.min), Number(target.max));
      // 临时字幕保留后端约束：0 关闭，开启至少 50ms。
      if (id === 'recognition-interim' && value > 0 && value < 50) value = event.deltaY < 0 ? 50 : 0;
      if (value === target.valueAsNumber) return;
      target.valueAsNumber = value;
      target.dispatchEvent(new Event('input', {bubbles: true}));
      target.dispatchEvent(new Event('change', {bubbles: true}));
    }, {passive: false});
  }
}
