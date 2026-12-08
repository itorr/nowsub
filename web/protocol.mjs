export const defaultStyle = Object.freeze({
  font: null, hue: 116, fontFile: null, backgroundImage: null, backgroundFill: false, backgroundScale: 1, backgroundInsets: null, backgroundSlices: null, terminal: false, size: 50, hold: 4, outline: 8, shadow: 55, blur: 5, distance: 3,
  bubble: false, textColor: '#ffffff', outlineColor: '#000000', letterSpacing: 1.1, lineHeight: 1.18,
});

const limits = {
  size: [12, 150], hold: [.5, 30], outline: [0, 24], shadow: [0, 100],
  backgroundScale: [1, 4], blur: [0, 16], distance: [0, 32], letterSpacing: [.8, 1.5], lineHeight: [.8, 2],
};

export function mergeStyle(current, update) {
  const result = { ...current };
  if (!update || typeof update !== 'object') return result;
  for (const [key, [min, max]] of Object.entries(limits)) {
    if (Number.isFinite(update[key])) result[key] = Math.max(min, Math.min(max, update[key]));
  }
  if (Number.isInteger(update.hue) && update.hue >= 0 && update.hue <= 255) result.hue = update.hue;
  if (update.font === null || (typeof update.font === 'string' && update.font.length <= 100)) {
    result.font = update.font?.trim() || null;
    if (!('fontFile' in update)) result.fontFile = null;
  }
  if (update.fontFile === null) result.fontFile = null;
  if (typeof update.fontFile === 'string' && update.fontFile.length <= 1024) {
    try {
      const url = new URL(update.fontFile);
      if (url.protocol === 'https:' && !url.username && !url.password) result.fontFile = url.href;
    } catch { /* Keep the previous font resource. */ }
  }
  if (typeof update.backgroundFill === 'boolean') result.backgroundFill = update.backgroundFill;
  const insets = update.backgroundInsets;
  if (insets === null) result.backgroundInsets = null;
  if (Array.isArray(insets) && insets.length === 2
      && insets.every(value => Number.isFinite(value) && value >= 0 && value <= .45)) {
    result.backgroundInsets = [...insets];
  }
  const slices = update.backgroundSlices;
  if (slices === null) result.backgroundSlices = null;
  if (Array.isArray(slices) && slices.length === 4
      && slices.every(value => Number.isFinite(value) && value >= 0 && value < 1)
      && slices[0] + slices[2] < 1 && slices[1] + slices[3] < 1) {
    result.backgroundSlices = [...slices];
  }
  if (typeof update.terminal === 'boolean') result.terminal = update.terminal;
  if (typeof update.bubble === 'boolean') result.bubble = update.bubble;
  if (update.backgroundImage === null) result.backgroundImage = null;
  if (typeof update.backgroundImage === 'string' && update.backgroundImage.length <= 60 * 1024 + 'data:image/webp;base64,'.length
      && /^data:image\/(png|webp);base64,[a-z\d+/]+={0,2}$/i.test(update.backgroundImage)) {
    result.backgroundImage = update.backgroundImage;
  }
  for (const key of ['textColor', 'outlineColor']) {
    if (typeof update[key] === 'string' && /^#[a-f\d]{6}$/i.test(update[key])) {
      result[key] = update[key].toLowerCase();
    }
  }
  return result;
}

const portPattern = /^\d{1,5}$/;
function validPort(port) {
  return portPattern.test(port) && Number(port) > 0 && Number(port) <= 65535;
}

export function captionEndpoint(search) {
  const params = new URLSearchParams(search);
  const requestedPort = params.get('port') || '';
  let port = validPort(requestedPort) ? Number(requestedPort) : 45261;
  try {
    const requested = new URL(params.get('api'));
    if (requested.protocol === 'ws:' && ['127.0.0.1', 'localhost', '[::1]'].includes(requested.hostname)
        && requested.pathname === '/v1/captions' && !requested.username && !requested.password
        && !requested.search && !requested.hash) {
      port = Number(requested.port || '80');
      if (!validPort(String(port))) port = 45261;
    }
  } catch { /* 端口参数可独立使用。 */ }
  return `ws://127.0.0.1:${port}/v1/captions`;
}

const previewText = {
  zh: '实时字幕预览',
  ja: '字幕プレビュー',
  yue: '即時字幕預覽',
  en: 'Live captions preview',
  ko: '실시간 자막 미리보기',
};

export function captionPreview(language, translation) {
  const directions = Array.isArray(translation?.directions) ? translation.directions
    : typeof translation?.direction === 'string' ? [translation.direction] : [];
  const pairs = directions.filter(direction => typeof direction === 'string').map(direction => direction.split('-'));
  const from = pairs[0]?.[0];
  const source = Object.hasOwn(previewText, language) ? language : Object.hasOwn(previewText, from) ? from : 'zh';
  const targets = !translation?.enabled ? [] : pairs.some(([, to]) => to)
    ? pairs.filter(([from]) => from === source).map(([, to]) => to)
    : [{ zh: 'ja', ja: 'zh', yue: 'zh', en: 'zh' }[source]];
  const translated = targets.map(target => previewText[target]).filter(Boolean);
  return [previewText[source], ...(translated.length ? translated : [''])];
}

function captionText(text) {
  return typeof text === 'string' ? text.trim().slice(0, 4096) : '';
}

export function captionLines(data) {
  const original = captionText(data?.text);
  const translated = captionText(data?.translation?.text);
  const placeholder = data?.translation?.pending === true || data?.translation?.unavailable === true;
  if (translated) {
    const additional = data.translation.additional;
    const other = Array.isArray(additional) ? captionText(additional[0]?.text) : '';
    return other ? [original, translated, other] : [original, translated];
  }
  const count = placeholder && data.translation.count === 2 ? 2 : 1;
  return [original, ...Array(count).fill(placeholder ? original : '')];
}

// Rolling recognition history. Interim revisions belong to the current utterance;
// late translation replies update their original slot instead of advancing history.
export function createCaptionHistory() {
  let previous, current, newest = -Infinity;
  const reset = () => { previous = current = undefined; newest = -Infinity; };
  const row = item => item ? [item.text, ...item.translations].filter(Boolean).join(' ｜ ') : '';
  const snapshot = changed => ({ lines: [row(previous), row(current)], changed });
  return {
    reset,
    accept(data, final) {
      const text = captionText(data?.text).replace(/[\r\n]+/gu, ' ');
      if (!text) { reset(); return snapshot(true); }
      const id = Number.isFinite(data?.t0) ? data.t0 : null;
      final = final || (id !== null && Number.isFinite(data?.dur));
      const translated = [data?.translation?.text,
        ...(Array.isArray(data?.translation?.additional) ? data.translation.additional.map(x => x?.text) : [])]
        .map(captionText).filter(Boolean);
      const item = { id, text, translations: translated, final };
      if (id !== null && previous?.id === id) {
        previous = item;
        return snapshot(false);
      }
      if (id !== null && current?.id === id) {
        current = item;
        return snapshot(false);
      }
      if (id !== null && id < newest) return snapshot(false);
      if (final && id === null && current?.final && current.text === text) {
        current = item;
        return snapshot(false);
      }
      if (current?.final) previous = current;
      current = item;
      if (id !== null) newest = Math.max(newest, id);
      return snapshot(true);
    },
  };
}

export const captionLayoutKey = 'nowsub.local.caption-layout.v1';
export function captionPosition(value, legacy) {
  return Number.isFinite(value) ? Math.max(-100, Math.min(100, value)) : legacy === 'left' ? -100 : legacy === 'right' ? 100 : 0;
}
export function captionPixelOffset(value) {
  return Number.isFinite(value) ? Math.max(-32768, Math.min(32768, Math.round(value))) : 0;
}
export function captionHorizontalOffset(width, percent, pixels) {
  return width * captionPosition(percent) / 100 + captionPixelOffset(pixels);
}
function captionAnchor(value, align, version) {
  const position = captionPosition(value, version === 2 ? undefined : align);
  return version === 2 ? { align: ['left', 'right'].includes(align) ? align : 'center', position }
    : { align: position === -100 ? 'left' : position === 100 ? 'right' : 'center', position: Math.abs(position) === 100 ? 0 : position / 2 };
}
export function readCaptionLayout() {
  try {
    const value = JSON.parse(localStorage.getItem(captionLayoutKey) || '{}');
    const history = captionAnchor(value?.historyPosition, value?.historyAlign, value?.anchorOffsetVersion);
    const current = captionAnchor(value?.currentPosition, value?.currentAlign, value?.anchorOffsetVersion);
    return { anchorOffsetVersion: 2, rows: value?.rows === 1 ? 1 : 2,
      order: value?.order === 'current-first' ? 'current-first' : 'history-first',
      historyAlign: history.align, historyPosition: history.position,
      currentAlign: current.align, currentPosition: current.position,
      historyOffsetPx: captionPixelOffset(value?.historyOffsetPx),
      currentOffsetPx: captionPixelOffset(value?.currentOffsetPx),
      gap: Number.isFinite(value?.gap) ? Math.max(0, Math.min(100, value.gap)) : 2,
      previousSize: Number.isFinite(value?.previousSize) ? Math.max(1, Math.min(150, value.previousSize)) : null,
      currentSize: Number.isFinite(value?.currentSize) ? Math.max(1, Math.min(150, value.currentSize)) : null };
  } catch { return { anchorOffsetVersion: 2, rows: 2, order: 'history-first', historyAlign: 'center', currentAlign: 'center', historyPosition: 0, currentPosition: 0, historyOffsetPx: 0, currentOffsetPx: 0, gap: 2, previousSize: null, currentSize: null }; }
}

export function arrangeCaptionRows(lines, layout) {
  if (!lines.length) return [];
  if (layout.rows === 1) return lines.slice(-1);
  return layout.order === 'current-first' ? [...lines].reverse() : lines;
}
