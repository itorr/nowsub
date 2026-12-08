import { connectCaptionFeed } from './edo-captions.mjs';
import { captionEndpoint, captionLines, captionPreview, defaultStyle, mergeStyle, createCaptionHistory, captionLayoutKey, readCaptionLayout, arrangeCaptionRows } from './protocol.mjs';
import { effectiveSmartStyle } from './smart-launch.mjs';

const translationGraceMs = 2500;
const host = location.origin === 'https://app.nowsub.invalid' ? window.nowsub : null;
const view = host && new URLSearchParams(location.search).get('view');
const settings = view === 'settings';
const spout = Boolean(host && location.pathname === '/spout.html');
const floating = host && !spout;
document.body.dataset.view = settings ? 'settings' : 'caption';

if (settings) {
  const { mountSettings } = await import('./settings.mjs');
  subscribeHost(mountSettings(host));
} else {
  const { createRenderer } = await import('./renderer.mjs');
  const { mountCaptionWindowControls, captionTextStyleKey } = await import('./window-controls.mjs');
  const caption = document.querySelector('#caption');
  const [drawCaptionControls, showLoading] = floating ? await Promise.all([
    import('./caption-controls.mjs').then(module => module.drawCaptionControls),
    import('./loading-shader.mjs').then(module => module.createLoadingIndicator(caption)),
  ]) : [];
  const webSkin = floating ? (await import('./web-skin.mjs')).mountWebSkin(caption) : null;
  const controls = document.querySelector('#caption-controls');
  caption.hidden = false;
  const raster = caption.querySelector('#raster');
  if (floating) mountCaptionWindowControls(host, caption);
  const publishFrame = spout ? (await import('./spout.mjs')).mountSpout(raster) : undefined;
  let outlineBounds;
  let lastGeometry;
  const draw = createRenderer(caption, raster, undefined, publishFrame, floating ? bounds => {
    outlineBounds = bounds;
    redrawControls();
  } : undefined, Boolean(floating));
  let style = { ...defaultStyle };
  let smartProfile = null;
  let lines = [];
  const history = createCaptionHistory();
  let rolling = false;
  let localLayout = readCaptionLayout();
  window.addEventListener('storage', event => {
    if(event.key===captionTextStyleKey)redraw();
    if (event.key === captionLayoutKey || event.key === null) {
      localLayout = readCaptionLayout();
      redraw();
    }
  });
  let skinPage;
  let fontOverride = null;
  let captionLanguage;
  let captionFinal = true;
  let captionSequence = 0;
  let arrived = 0;
  let expiry = 0;
  let persistent = false;
  let awaitingFinalTranslation = false;
  let translationPlaceholder = false;
  let editing = false;
  let hovering = false;
  let loading = false;
  let locked = false;
  let previewLanguage = 'auto';
  let previewLocale = 'zh';
  let loadingLabel;
  let previewTranslation;
  const redrawControls = () => {
    const geometry = drawCaptionControls?.(controls, hovering, locked, outlineBounds);
    if (!geometry) return;
    const key = geometry.map(value => Math.round(value * 10000)).join(',');
    if (key !== lastGeometry) {
      lastGeometry = key;
      void host.setCaptionGeometry?.(geometry).catch(() => {});
    }
  };

  function redraw() {
    clearTimeout(expiry);
    const renderStyle = smartProfile ? effectiveSmartStyle(smartProfile) : style;
    const layout = smartProfile ? smartProfile.layout : localLayout;
    const hold = renderStyle.hold * 1000;
    const remaining = (awaitingFinalTranslation ? Math.max(hold, translationGraceMs) : hold) - (Date.now() - arrived);
    if (!persistent && remaining <= 0) { lines = []; history.reset(); }
    const hasLines = lines.some(Boolean);
    const preview = editing && (!hasLines || persistent);
    const hasDirection = previewTranslation?.enabled
      && (previewTranslation.direction || previewTranslation.directions?.length);
    const sampleLanguage = previewLanguage === 'auto' && !hasDirection ? previewLocale : previewLanguage;
    const historyMode = Boolean(floating && (!skinPage || smartProfile));
    const sample = captionPreview(sampleLanguage, previewTranslation);
    const previewLines = historyMode ? arrangeCaptionRows(['历史句字幕预览', '当前句字幕预览'], layout) : sample;
    const contentLines = rolling ? arrangeCaptionRows(lines, layout) : lines;
    const visibleLines = loading ? [] : preview ? previewLines : contentLines;
    const placeholder = !preview && translationPlaceholder;
    const webDraws = webSkin?.(smartProfile ? null : skinPage, {
      lines: visibleLines.filter(Boolean),
      placeholder,
      lang: (preview ? sampleLanguage : captionLanguage) || null,
      final: preview || captionFinal,
      preview,
      sequence: captionSequence,
      layout: { size: style.size, letterSpacing: style.letterSpacing, lineHeight: style.lineHeight, fontOverride },
    });
    const paintStyle=smartProfile?renderStyle:style;
    draw(webDraws ? [] : visibleLines, historyMode ? { ...paintStyle, history: true, historyOrder: layout.order, historyAlign: layout.historyAlign, currentAlign: layout.currentAlign, historyPosition: layout.historyPosition, currentPosition: layout.currentPosition, historyOffsetPx: layout.historyOffsetPx, currentOffsetPx: layout.currentOffsetPx, rowGap: layout.gap, previousSize: layout.previousSize, currentSize: layout.currentSize, lineHeight: Math.max(1.2, renderStyle.lineHeight) } : paintStyle, placeholder);
    if (hasLines && !persistent) expiry = setTimeout(redraw, Math.max(1, remaining));
  }

  function receive(message, replaceStyle = false) {
    const data = message?.data;
    if (floating && message?.type === 'smartLaunch') {
      smartProfile = message.active ? message.data : null;
      redraw();
    } else if (message?.type === 'style') {
      style = mergeStyle(replaceStyle ? defaultStyle : style, data);
      skinPage = message.web;
      fontOverride = message.fontOverride ?? null;
      redraw();
    } else if (floating && message?.type === 'window') {
      caption.dataset.background = data?.background || 'transparent';
      locked = Boolean(data?.locked || data?.clickThrough);
      redrawControls();
    } else if (floating && message?.type === 'language') {
      previewLanguage = message.lang;
      if (typeof message.locale === 'string') {
        previewLocale = message.locale;
        document.documentElement.lang = previewLocale;
      }
      const labels = message.messages;
      if (labels) {
        document.title = labels.captionTitle;
        caption.setAttribute('aria-label', labels.captions);
        loadingLabel = labels.loadingModel;
        showLoading(loading, loadingLabel);
      }
      redraw();
    } else if (floating && message?.type === 'translation') {
      previewTranslation = message;
      redraw();
    } else if (floating && message?.type === 'modelLoading') {
      loading = data === true;
      showLoading(loading, loadingLabel);
      redraw();
    } else if (floating && message?.type === 'editing') {
      editing = data?.settings === true;
      hovering = data?.hover === true;
      redrawControls();
      redraw();
    } else if (message?.type === 'caption') {
      rolling = Boolean(floating && (!skinPage || smartProfile) && !data?.demo);
      if (rolling) {
        const result = history.accept(data, data?.final !== false && message.transient !== true);
        lines = result.lines;
        if (!result.changed) { redraw(); return; }
      } else { history.reset(); }
      if (!rolling)
      lines = captionLines(data);
      captionLanguage = typeof data?.lang === 'string' ? data.lang : null;
      captionFinal = data?.final !== false && message.transient !== true;
      captionSequence++;
      translationPlaceholder = !rolling && (data?.translation?.pending === true || data?.translation?.unavailable === true)
        && !(typeof data.translation.text === 'string' && data.translation.text.trim());
      awaitingFinalTranslation = data?.translation?.pending === true && Number.isFinite(data?.dur);
      persistent = Boolean(host && data?.demo === true);
      const timestamp = data?.at ?? message.at;
      const now = Date.now();
      arrived = Number.isFinite(timestamp) && timestamp > 0 ? Math.min(now, timestamp) : now;
      redraw();
    }
  }

  new ResizeObserver(() => {
    redraw();
    redrawControls();
  }).observe(caption);
  window.addEventListener('resize', redraw);
  redraw();
  if (host) subscribeHost(receive);
  else connectCaptionFeed(window.edo, new URLSearchParams(location.search).get('edo') === '1',
    receive, connectSource);
  if (floating) {
    caption.addEventListener('dblclick', () => host.showSettings?.());
    window.addEventListener('keydown', event => {
      if (event.ctrlKey && event.key === ',') {
        event.preventDefault();
        void host.showSettings?.();
      }
    });
    if (typeof host.moveWindow === 'function') {
      caption.addEventListener('pointerdown', event => {
        if (event.button === 0 && !event.altKey) void host.moveWindow();
      });
    }
  }
}

function subscribeHost(receive) {
  const live = new Set();
  host.subscribe(message => {
    if (message?.type) live.add(message.type);
    receive(message);
  });
  Promise.resolve(host.getState()).then(snapshot => {
    if (!Array.isArray(snapshot)) return;
    for (const message of snapshot) {
      if (!live.has(message?.type)) receive(message);
    }
  }).catch(error => console.warn('NowSub bridge state:', error));
}

function connectSource(receive) {
  const url = captionEndpoint(location.search);
  let socket;
  let timer;
  let wait = 350;
  let closed = false;
  let permission;
  let permissionChecked = false;
  const events = new AbortController();
  const { signal } = events;

  function start() {
    clearTimeout(timer);
    if (closed || socket || permission?.state === 'denied') return;
    try {
      socket = new WebSocket(url);
    } catch {
      schedule();
      return;
    }
    socket.addEventListener('open', () => { wait = 350; });
    socket.addEventListener('message', event => {
      if (closed || typeof event.data !== 'string') return;
      try { receive(JSON.parse(event.data)); } catch { /* 忽略非字幕协议消息。 */ }
    });
    socket.addEventListener('close', () => {
      socket = null;
      if (closed) return;
      receive({ type: 'caption', data: { text: '' } });
      schedule();
    });
  }

  function schedule() {
    if (closed || permission?.state === 'denied') return;
    timer = setTimeout(start, wait);
    wait = Math.min(wait * 2, 2500);
    if (permissionChecked || !navigator.permissions) return;
    permissionChecked = true;
    void navigator.permissions.query({ name: 'loopback-network' }).then(state => {
      if (closed) return;
      permission = state;
      permission.addEventListener('change', () => {
        if (permission.state === 'granted') start();
      }, { signal });
    }).catch(() => {});
  }

  function pause() {
    closed = true;
    clearTimeout(timer);
    socket?.close();
  }

  window.addEventListener('pointerdown', start, { signal });
  window.addEventListener('keydown', start, { signal });
  window.addEventListener('pagehide', pause, { signal });
  window.addEventListener('pageshow', event => {
    if (!event.persisted) return;
    closed = false;
    start();
  }, { signal });
  start();
  return () => {
    events.abort();
    pause();
  };
}
