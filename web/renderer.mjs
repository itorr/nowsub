import { balancedLines } from './balanced-lines.mjs';
import { defaultStyle, captionHorizontalOffset } from './protocol.mjs';

const maxLines = 3;
const words = segmenter('word');
const graphemes = segmenter('grapheme');

function segmenter(granularity) {
  return typeof Intl.Segmenter === 'function' ? new Intl.Segmenter(undefined, { granularity }) : null;
}

function segments(text, engine) {
  return engine ? Array.from(engine.segment(text), item => item.segment) : Array.from(text);
}

function measureSpaced(context, text, spacing) {
  if ('letterSpacing' in context || !spacing) return context.measureText(text).width;
  const glyphs = segments(text, graphemes);
  return glyphs.reduce((sum, glyph) => sum + context.measureText(glyph).width, 0)
    + Math.max(0, glyphs.length - 1) * spacing;
}

function paintLine(context, text, x, y, limit, stroke, spacing) {
  if ('letterSpacing' in context || !spacing) {
    if (stroke) context.strokeText(text, x, y, limit);
    context.fillText(text, x, y, limit);
    return;
  }
  // 旧版 OBS 浏览器的 Canvas 没有 letterSpacing，用字素簇处理额外间距。
  const glyphs = segments(text, graphemes);
  const width = measureSpaced(context, text, spacing);
  const scale = width > limit ? limit / width : 1;
  const align = context.textAlign;
  let offset = x - width * scale * (align === 'left' || align === 'start' ? 0 : align === 'right' || align === 'end' ? 1 : .5);
  context.textAlign = 'center';
  for (const glyph of glyphs) {
    const glyphWidth = context.measureText(glyph).width;
    const center = offset + glyphWidth * scale / 2;
    if (stroke) context.strokeText(glyph, center, y, glyphWidth * scale);
    context.fillText(glyph, center, y, glyphWidth * scale);
    offset += (glyphWidth + spacing) * scale;
  }
  context.textAlign = align;
}

export function wrapCaption(text, limit, measure, rowLimit = maxLines) {
  const lines = [];
  for (const paragraph of text.split(/\r?\n/u)) {
    const balanced = balancedLines(paragraph, limit, rowLimit - lines.length, measure);
    if (balanced) {
      lines.push(...balanced);
      continue;
    }
    let line = '';
    const pieces = segments(paragraph, words).flatMap(word =>
      /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}]/u.test(word)
        ? segments(word, graphemes) : [word]);
    for (const word of pieces) {
      if (line && measure(line + word) > limit) {
        lines.push(line.trimEnd());
        line = '';
      }
      const next = line ? word : word.trimStart();
      if (measure(next) <= limit) {
        line += next;
        continue;
      }
      for (const glyph of segments(next, graphemes)) {
        if (line && measure(line + glyph) > limit) {
          lines.push(line.trimEnd());
          line = '';
        }
        line += glyph;
      }
    }
    lines.push(line.trimEnd());
  }
  if (lines.length > rowLimit) {
    const last = segments(lines[rowLimit - 1], graphemes);
    while (last.length && measure(last.join('') + '…') > limit) last.pop();
    lines.length = rowLimit;
    lines[rowLimit - 1] = last.join('').trimEnd() + '…';
  }
  return lines;
}

function fitCaptionTail(text, limit, measure) {
  const line = text.replace(/\s+/gu, ' ').trim();
  if (measure(line) <= limit) return line;
  const letters = segments(line, graphemes);
  let start = 0;
  let end = letters.length;
  while (start < end) {
    const middle = Math.floor((start + end) / 2);
    const candidate = '…' + letters.slice(middle).join('').trimStart();
    if (measure(candidate) <= limit) end = middle;
    else start = middle + 1;
  }
  return '…' + letters.slice(start).join('').trimStart();
}

function initializeGl(canvas) {
  const gl = canvas.getContext('webgl2', {
    alpha: true, premultipliedAlpha: true, antialias: false, depth: false, stencil: false,
    powerPreference: 'low-power',
  });
  if (!gl || gl.isContextLost()) return null;
  const program = gl.createProgram();
  const texture = gl.createTexture();
  const shaders = [];
  try {
    for (const [type, source] of [
      [gl.VERTEX_SHADER, `#version 300 es
        out vec2 uv;
        void main() {
          const vec2 vertices[3] = vec2[3](vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
          vec2 position = vertices[gl_VertexID];
          uv = (position + 1.) * .5;
          gl_Position = vec4(position, 0., 1.);
        }`],
      [gl.FRAGMENT_SHADER, `#version 300 es
        precision mediump float;
        in vec2 uv;
        uniform sampler2D layer;
        out vec4 color;
        void main() { color = texture(layer, uv); }`],
    ]) {
      const shader = gl.createShader(type);
      if (!shader) throw new Error('WebGL shader allocation failed');
      shaders.push(shader);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    // Canvas 像素上传一次时预乘，直接写入以预乘格式合成的默认帧缓冲。
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
    return { gl, program, texture, limit: gl.getParameter(gl.MAX_TEXTURE_SIZE) };
  } catch {
    gl.deleteProgram(program);
    gl.deleteTexture(texture);
    return null;
  } finally {
    for (const shader of shaders) gl.deleteShader(shader);
  }
}

function resize(canvas, width, height) {
  if (canvas.width !== width) canvas.width = width;
  if (canvas.height !== height) canvas.height = height;
}

const captionFadeMs = 200;
const terminalBlinkMs = 500;

function paintBubble(context, x, y, width, height, tail, stroke, dpr) {
  const right = x + width;
  const bottom = y + height;
  const center = x + width / 2;
  const base = Math.min(tail * .8, width * .18);
  const radius = Math.min(height / 2, width * .23);
  context.save();
  context.setTransform(dpr, 0, 0, dpr, 0, 0);
  context.beginPath();
  context.moveTo(x + radius, y);
  context.arcTo(right, y, right, bottom, radius);
  context.arcTo(right, bottom, x, bottom, radius);
  context.lineTo(center + base, bottom);
  context.quadraticCurveTo(center + base * .68, bottom, center + base * .35, bottom + tail * .27);
  context.lineTo(center - base * .35, bottom + tail * .9);
  context.quadraticCurveTo(center - base * .65, bottom + tail * 1.13, center - base * .62, bottom + tail * .72);
  context.lineTo(center - base * .58, bottom + tail * .3);
  context.quadraticCurveTo(center - base * .6, bottom, center - base, bottom);
  context.arcTo(x, bottom, x, y, radius);
  context.arcTo(x, y, right, y, radius);
  context.closePath();
  context.fillStyle = '#fff';
  context.strokeStyle = '#000';
  context.lineJoin = 'round';
  context.lineWidth = stroke;
  context.fill();
  context.stroke();
  context.restore();
}

function typedCount(row, now) {
  return Math.min(row.glyphs.length, row.prefix + Math.floor((now - row.started) / row.step));
}

function terminalRow(text, previous, now, hold) {
  if (text === previous?.text) return previous;
  const glyphs = segments(text, graphemes);
  const typed = previous ? typedCount(previous, now) : 0;
  let prefix = 0;
  while (prefix < typed && prefix < glyphs.length && glyphs[prefix] === previous.glyphs[prefix]) prefix++;
  const step = Math.min(48, Math.min(680, hold * 550) / Math.max(1, glyphs.length - prefix));
  return { text, glyphs, prefix, step, started: now };
}

function paintTerminal(context, rows, cursor, blink, width, height, style, family, dpr, viewportScale) {
  const left = width * .04;
  const panelWidth = width * .92;
  const padding = Math.min(22, width * .045, height * .09);
  const rowScale = rows.length > 1 ? 1.72 : 1;
  const size = Math.min(style.size * viewportScale, panelWidth * .2,
    (height * .88 - padding * 2) / (rowScale * Math.max(1, style.lineHeight)));
  const lineHeight = size * Math.max(1, style.lineHeight);
  const bottom = height * .94;
  const panelHeight = lineHeight * rowScale + padding * 2;
  context.setTransform(dpr, 0, 0, dpr, 0, 0);
  context.fillStyle = 'rgba(7, 19, 15, .92)';
  context.beginPath();
  if (context.roundRect) context.roundRect(left, bottom - panelHeight, panelWidth, panelHeight, Math.min(8, padding));
  else context.rect(left, bottom - panelHeight, panelWidth, panelHeight);
  context.fill();
  context.textAlign = 'center';
  context.textBaseline = 'middle';
  const textLeft = left + padding + size * .9;
  let y = bottom - panelHeight + padding;
  for (let i = 0; i < rows.length; i++) {
    const rowSize = size * (i === 0 ? 1 : .72);
    const center = y + lineHeight * (i === 0 ? .5 : .36);
    y += lineHeight;
    if (rows[i] === null) continue;
    context.font = `700 ${rowSize}px ${family}`;
    const spacing = (style.letterSpacing - 1) * rowSize;
    if ('letterSpacing' in context) context.letterSpacing = `${spacing}px`;
    const measure = value => measureSpaced(context, value, spacing);
    const cursorWidth = rowSize * .48;
    const limit = Math.max(1, left + panelWidth - padding - textLeft - cursorWidth - rowSize * .13);
    const line = fitCaptionTail(rows[i], limit, measure);
    const lineWidth = Math.min(limit, measure(line));
    context.fillStyle = '#6be7a1';
    context.fillText('>', left + padding + rowSize * .29, center, size * .72);
    context.fillStyle = style.textColor;
    if (line) paintLine(context, line, textLeft + lineWidth / 2, center, limit, false, spacing);
    if (i === cursor && blink) {
      context.fillStyle = '#6be7a1';
      context.fillRect(textLeft + lineWidth + rowSize * .1, center - rowSize * .37, cursorWidth, rowSize * .74);
    }
  }
}

function drawFillBackground(context, image, width, height, bounds, slices) {
  const { naturalWidth, naturalHeight } = image;
  const scale = Math.min(width / naturalWidth, height / naturalHeight);
  const left = Math.round(naturalWidth * (slices?.[0] ?? .21));
  const right = Math.round(naturalWidth * (slices?.[2] ?? .21));
  const top = Math.round(naturalHeight * (slices?.[1] ?? .51));
  const bottom = Math.min(naturalHeight - top - 1, Math.round(naturalHeight * (slices?.[3] ?? .42)));
  const sourceX = [0, left, naturalWidth - right, naturalWidth];
  const sourceY = [0, top, naturalHeight - bottom, naturalHeight];
  const targetX = [0, Math.round(left * scale), width - Math.round(right * scale), width];
  const targetY = [0, Math.round(top * scale), height - Math.round(bottom * scale), height];
  for (let y = 0; y < 3; y++) {
    for (let x = 0; x < 3; x++) {
      const w = targetX[x + 1] - targetX[x];
      const h = targetY[y + 1] - targetY[y];
      const sourceWidth = sourceX[x + 1] - sourceX[x];
      const sourceHeight = sourceY[y + 1] - sourceY[y];
      if (w <= 0 || h <= 0 || sourceWidth <= 0 || sourceHeight <= 0) continue;
      context.drawImage(image, sourceX[x], sourceY[y], sourceWidth, sourceHeight,
        targetX[x], targetY[y], w, h);
    }
  }
  const project = y => {
    const row = y <= sourceY[1] ? 0 : y <= sourceY[2] ? 1 : 2;
    const sourceHeight = sourceY[row + 1] - sourceY[row];
    return targetY[row] + (sourceHeight ? (y - sourceY[row]) / sourceHeight *
      (targetY[row + 1] - targetY[row]) : 0);
  };
  return bounds.map(project);
}

function visibleBackgroundBounds(image) {
  const stripe = document.createElement('canvas');
  stripe.width = 1;
  stripe.height = image.naturalHeight;
  const context = stripe.getContext('2d', { willReadFrequently: true });
  if (!context) return [0, stripe.height];
  context.drawImage(image, Math.floor(image.naturalWidth / 2), 0, 1, stripe.height, 0, 0, 1, stripe.height);
  const alpha = context.getImageData(0, 0, 1, stripe.height).data;
  let first = 0;
  let last = stripe.height - 1;
  while (first <= last && alpha[first * 4 + 3] < 128) first++;
  while (last > first && alpha[last * 4 + 3] < 128) last--;
  return first <= last ? [first, last + 1] : [0, stripe.height];
}

function compactFrame(image, width, height, slices) {
  const { naturalWidth, naturalHeight } = image;
  const sourceLeft = Math.round(naturalWidth * (slices?.[0] ?? .19));
  const sourceRight = Math.round(naturalWidth * (slices?.[2] ?? .14));
  const scale = Math.min(height / naturalHeight, width * .64 / (sourceLeft + sourceRight));
  return {
    sourceLeft, sourceRight,
    left: sourceLeft * scale,
    right: sourceRight * scale,
    height: naturalHeight * scale,
  };
}

function drawCompactBackground(context, image, width, height, frame) {
  const { sourceLeft, sourceRight, left, right } = frame;
  const { naturalWidth, naturalHeight } = image;
  const source = [0, sourceLeft, naturalWidth - sourceRight, naturalWidth];
  const target = [0, Math.round(left), width - Math.round(right), width];
  const panelHeight = Math.min(height, Math.round(frame.height));
  if (panelHeight <= 0) return;
  for (let i = 0; i < 3; i++) {
    const sw = source[i + 1] - source[i];
    const w = target[i + 1] - target[i];
    if (sw > 0 && w > 0) {
      context.drawImage(image, source[i], 0, sw, naturalHeight,
        target[i], height - panelHeight, w, panelHeight);
    }
  }
}

export function createRenderer(container, raster = container.querySelector('#raster'),
  composite = container.querySelector('#composite'), publishFrame, publishBounds, wideCaption = false) {
  const context = raster.getContext('2d', { alpha: true });
  const shadowMask = document.createElement('canvas');
  const shadowContext = shadowMask.getContext('2d', { alpha: true });
  let backend;
  let previous;
  let initialized = false;
  let imageSource;
  let background;
  let backgroundBounds;
  let backgroundFailed = false;
  let showingCaption = false;
  let hideTimer;
  let fades = [];
  let fontSource;
  let fontFace;
  let fontSerial = 0;
  let terminalRows = [];
  let terminalTimer;

  function cancelFade() {
    clearTimeout(hideTimer);
    hideTimer = undefined;
    for (const animation of fades) animation.cancel();
    fades = [];
  }

  function fadeCaption(visible) {
    const from = fades.length ? getComputedStyle(raster).opacity : Number(!visible);
    cancelFade();
    if (typeof raster.animate !== 'function' || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches) return;
    fades = [raster, composite].map(canvas => canvas.animate(
      [{ opacity: from }, { opacity: Number(visible) }],
      { duration: captionFadeMs, easing: visible ? 'ease-out' : 'ease-in', fill: 'both' },
    ));
    if (!visible) hideTimer = setTimeout(() => {
      cancelFade();
      draw(...previous);
    }, captionFadeMs);
  }

  function updateAssets(style) {
    if (imageSource !== style.backgroundImage) {
      imageSource = style.backgroundImage;
      background = null;
      backgroundFailed = false;
      if (imageSource) {
        const image = new Image();
        const source = imageSource;
        image.onload = () => {
          if (source !== imageSource) return;
          background = image;
          try { backgroundBounds = visibleBackgroundBounds(image); } catch { backgroundBounds = [0, image.naturalHeight]; }
          draw(...previous);
        };
        image.onerror = () => {
          if (source !== imageSource) return;
          backgroundFailed = true;
          draw(...previous);
        };
        image.src = source;
      }
    }
    if (fontSource === style.fontFile) return;
    fontSource = style.fontFile;
    const serial = ++fontSerial;
    if (fontFace) document.fonts.delete(fontFace);
    fontFace = null;
    if (!fontSource || typeof FontFace !== 'function' || !document.fonts) return;
    const face = new FontFace(`NowSubSkin${serial}`, `url(${JSON.stringify(fontSource)})`, { weight: '700' });
    void face.load().then(loaded => {
      if (serial !== fontSerial) return;
      document.fonts.add(loaded);
      fontFace = loaded;
      draw(...previous);
    }).catch(() => { /* The local font will continue to render live captions. */ });
  }

  function present(filled) {
    if (publishFrame) {
      publishFrame();
      return;
    }
    if (!backend || backend.gl.isContextLost() || raster.width > backend.limit || raster.height > backend.limit) {
      raster.hidden = false;
      composite.hidden = true;
      return;
    }
    const { gl, program, texture } = backend;
    try {
      resize(composite, raster.width, raster.height);
      gl.viewport(0, 0, raster.width, raster.height);
      if (filled) {
        gl.useProgram(program);
        gl.bindTexture(gl.TEXTURE_2D, texture);
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, raster);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      } else {
        gl.clearColor(0, 0, 0, 0);
        gl.clear(gl.COLOR_BUFFER_BIT);
      }
      if (gl.getError() !== gl.NO_ERROR) throw new Error('WebGL caption presentation failed');
      raster.hidden = true;
      composite.hidden = false;
    } catch {
      raster.hidden = false;
      composite.hidden = true;
    }
  }

  function draw(captions, style, translationPlaceholder) {
    previous = [captions, style, translationPlaceholder];
    clearTimeout(terminalTimer);
    updateAssets(style);
    const texts = style.history && captions.some(Boolean) ? captions : captions.filter(Boolean);
    const { width, height } = container.getBoundingClientRect();
    const ready = !imageSource || background || backgroundFailed;
    const visible = Boolean(ready && texts.length && width && height);
    if (!visible || !style.terminal) terminalRows = [];
    if (visible !== showingCaption) {
      if (visible || (!texts.length && width && height)) {
        fadeCaption(visible);
      } else {
        cancelFade();
      }
      showingCaption = visible;
    }
    if (!visible && hideTimer !== undefined) {
      publishFrame?.();
      return;
    }
    const dpr = window.devicePixelRatio || 1;
    const pixelsWide = Math.max(1, Math.round(width * dpr));
    const pixelsHigh = Math.max(1, Math.round(height * dpr));
    resize(raster, pixelsWide, pixelsHigh);
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.clearRect(0, 0, pixelsWide, pixelsHigh);
    if (!visible) {
      present(false);
      return;
    }

    if (!publishFrame && !initialized) {
      initialized = true;
      try { backend = initializeGl(composite); } catch { backend = null; }
    }

    const viewportScale = style.history ? 1 : Math.sqrt(width / 900 * (height / 300));
    if (style.terminal) {
      const now = performance.now();
      const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      terminalRows = texts.map((text, index) => translationPlaceholder && index > 0
        ? null : terminalRow(text, terminalRows[index], now, style.hold));
      const counts = terminalRows.map(row => row && (reduced ? row.glyphs.length : typedCount(row, now)));
      const typing = terminalRows.findIndex((row, index) => row && counts[index] < row.glyphs.length);
      const cursor = typing < 0 ? terminalRows.findLastIndex(Boolean) : typing;
      const elapsed = now - terminalRows[cursor].started;
      const blink = reduced || typing >= 0 || Math.floor(elapsed / terminalBlinkMs) % 2 === 0;
      const family = [fontFace?.family, style.font && JSON.stringify(style.font), 'monospace'].filter(Boolean).join(', ');
      paintTerminal(context, terminalRows.map((row, index) => row && row.glyphs.slice(0, counts[index]).join('')),
        cursor, blink, width, height, style, family, dpr, viewportScale);
      present(true);
      if (!reduced) {
        const delay = typing < 0 ? terminalBlinkMs - elapsed % terminalBlinkMs
          : Math.max(32, terminalRows[typing].step);
        terminalTimer = setTimeout(() => draw(...previous), delay);
      }
      return;
    }

    const bubble = style.bubble;
    const fillWindow = Boolean(background && style.backgroundFill);
    const compact = Boolean(background && !fillWindow);
    const padding = style.outline * viewportScale / 2 + style.blur * 2 + 6;
    const size = style.size * viewportScale;
    const backgroundScale = style.backgroundScale ?? 1;
    const normalGap = size * .18;
    const gap = compact && backgroundScale > 1 ? size * .06 : normalGap;
    const gaps = gap * (texts.length - 1);
    // 用默认字号确定框高，用户字号只调整框内文字。
    const referenceSize = defaultStyle.size * viewportScale;
    const referenceHeight = referenceSize * (style.lineHeight * (1 + .72 * (texts.length - 1))
      + .18 * (texts.length - 1));
    const compactHeight = Math.ceil((referenceHeight + padding * 2) * dpr / .74) * backgroundScale;
    const frame = compact
      ? compactFrame(background, pixelsWide, Math.min(pixelsHigh, compactHeight), style.backgroundSlices)
      : null;
    const tightHistory = style.history && !bubble && !frame && !fillWindow;
    const insets = background ? style.backgroundInsets : null;
    const plainWideCaption = wideCaption && !imageSource && !bubble && !fillWindow;
    const defaultInset = style.history ? 0 : fillWindow ? width * .21
      : (width - Math.min(plainWideCaption ? width : 860, width * .92)) / 2;
    const leftInset = Math.max(frame ? frame.left / dpr : defaultInset, (insets?.[0] ?? 0) * width);
    const rightInset = Math.max(frame ? frame.right / dpr : defaultInset, (insets?.[1] ?? 0) * width);
    const bubbleUnit = Math.min(viewportScale, width / 360, height / 180);
    const bubblePadX = 52 * bubbleUnit;
    const bubblePadY = 22 * bubbleUnit;
    const bubbleTail = 40 * bubbleUnit;
    const bubbleStroke = 8 * bubbleUnit;
    const bubbleMaxWidth = width * .9;
    const limit = Math.max(1, style.history ? width : bubble ? bubbleMaxWidth - bubblePadX * 2
      : width - leftInset - rightInset - padding * 2);
    const family = [fontFace?.family, style.font && JSON.stringify(style.font), 'system-ui', 'sans-serif']
      .filter(Boolean).join(', ');
    const layout = scale => texts.map((text, index) => {
      const rowPercent = groupsSizeFor(index);
      let size = (style.history && Number.isFinite(rowPercent) ? defaultStyle.size * rowPercent / 100 : style.size)
        * viewportScale * scale * (style.history || index === 0 ? 1 : .72);
      let font = `${bubble ? 900 : 700} ${size}px ${family}`;
      let spacing = Math.round((style.letterSpacing - 1) * size * 1000) / 1000;
      context.font = font;
      if ('letterSpacing' in context) context.letterSpacing = `${spacing}px`;
      if (style.history) {
        context.textAlign = 'center';
        const rowLimit = Math.max(1, width - style.outline);
        const lines = wrapCaption(text, rowLimit, value => {
          const ink = context.measureText(value);
          return Math.max(measureSpaced(context, value, spacing), ink.actualBoundingBoxLeft + ink.actualBoundingBoxRight);
        }, 1);
        return { font, lines, reference: lines, rows: 1, size, spacing,
          align: isHistoryRow(index) ? style.historyAlign || 'center' : style.currentAlign || 'center',
          position: isHistoryRow(index) ? style.historyPosition || 0 : style.currentPosition || 0,
          offsetPx: isHistoryRow(index) ? style.historyOffsetPx || 0 : style.currentOffsetPx || 0 };
      }
      const measure = value => measureSpaced(context, value, spacing);
      const wrap = compact ? text => [fitCaptionTail(text, limit, measure)]
        : (text, rows) => wrapCaption(text, limit, measure, rows);
      // 用原文的行数和字形范围确定占位，替换译文时保持原位。
      const reference = wrap(texts[0]);
      const lines = index ? wrap(text, reference.length) : reference;
      return { font, lines, reference, rows: reference.length, size, spacing };
    });
    function groupsSizeFor(index) {
      return isHistoryRow(index) ? style.previousSize : style.currentSize;
    }
    function isHistoryRow(index) {
      return texts.length > 1 && index === (style.historyOrder === 'current-first' ? 1 : 0);
    }
    let scale = 1;
    let groups = layout(scale);
    const textHeight = () => groups.reduce(
      (total, group) => total + group.size * style.lineHeight * group.rows, gaps * scale);
    const totalHeight = textHeight() + (normalGap - gap) * (texts.length - 1);
    const availableHeight = Math.max(1, bubble ? height * .86 - bubbleTail - bubblePadY * 2 : frame
      ? frame.height / dpr * .90 - padding * 2
      : height * (fillWindow ? .74 : .90) - padding * 2 - (fillWindow ? 0 : Math.min(32, height * .08)));
    if (!style.history && totalHeight > availableHeight) {
      scale = availableHeight / totalHeight;
      groups = layout(scale);
    }
    const left = (width + leftInset - rightInset) / 2;
    let baseline = height * .93 - padding;
    let edgeRows;
    if (tightHistory) {
      // Keep both rows in one compact block. Empty window space must not become line spacing.
      const edge = Math.min(11, height / 8);
      const rowGap = groups.length > 1 ? (style.rowGap ?? 2) : 0;
        edgeRows = groups.map(group => {
          context.font = group.font;
          context.textBaseline = 'bottom';
          const ink = context.measureText(group.lines[0] || '国Ag');
          const ascent = ink.actualBoundingBoxAscent ?? group.size;
          const descent = ink.actualBoundingBoxDescent ?? 0;
          const stroke = style.history ? style.outline / 2 : style.outline * group.size / style.size / 2;
          return { ascent, descent, stroke, height: ascent + descent + stroke * 2 };
        });
      let bottom = height - edge;
      for (let index = edgeRows.length - 1; index >= 0; index--) {
        const row = edgeRows[index];
        row.baseline = bottom - row.stroke - row.descent;
        row.bottom = bottom;
        row.top = bottom - row.height;
        bottom = row.top - rowGap;
      }
    }
    let paintedBounds;
    if (bubble) {
      let longest = 0;
      for (const group of groups) {
        context.font = group.font;
        if ('letterSpacing' in context) context.letterSpacing = `${group.spacing}px`;
        for (const line of [...group.lines, ...group.reference]) {
          longest = Math.max(longest, measureSpaced(context, line, group.spacing));
        }
      }
      const bodyWidth = Math.min(bubbleMaxWidth, Math.max(220 * bubbleUnit, longest + bubblePadX * 2));
      const bodyHeight = Math.min(availableHeight, textHeight()) + bubblePadY * 2;
      const bottom = height * .92 - bubbleTail;
      paintBubble(context, left - bodyWidth / 2, bottom - bodyHeight, bodyWidth, bodyHeight,
        bubbleTail, bubbleStroke, dpr);
      paintedBounds = [(bottom - bodyHeight) * dpr, bottom * dpr];
    } else if (fillWindow) {
      paintedBounds = drawFillBackground(context, background, pixelsWide, pixelsHigh,
        backgroundBounds, style.backgroundSlices);
    } else if (frame) {
      drawCompactBackground(context, background, pixelsWide, pixelsHigh, frame);
      const panelHeight = Math.min(pixelsHigh, Math.round(frame.height));
      paintedBounds = backgroundBounds.map(y => pixelsHigh - panelHeight + y * panelHeight / background.naturalHeight);
    }
    publishBounds?.([
      insets?.[0] > (frame ? frame.left / dpr : defaultInset) / width ? leftInset / width : 0,
      edgeRows ? Math.max(0, Math.min(...edgeRows.filter((row, i) => groups[i].lines[0]).map(row => row.top)) - 3) / height
        : paintedBounds && !bubble ? paintedBounds[0] / pixelsHigh : 0,
      insets?.[1] > (frame ? frame.right / dpr : defaultInset) / width ? 1 - rightInset / width : 1,
      edgeRows ? Math.min(1, (Math.max(...edgeRows.filter((row, i) => groups[i].lines[0]).map(row => row.bottom)) + 3) / height)
        : paintedBounds && !bubble ? paintedBounds[1] / pixelsHigh : 1,
    ]);
    if (paintedBounds) {
      const backgroundCenter = (paintedBounds[0] + paintedBounds[1]) / (2 * dpr);
      let top = Infinity;
      let bottom = -Infinity;
      let offset = 0;
      context.textBaseline = 'bottom';
      for (const group of [...groups].reverse()) {
        context.font = group.font;
        const lineHeight = group.size * style.lineHeight;
        for (const [index, line] of group.reference.entries()) {
          if (!line.trim()) continue;
          const ink = context.measureText(line);
          const y = offset - (group.rows - 1 - index) * lineHeight;
          top = Math.min(top, y - (ink.actualBoundingBoxAscent ?? group.size));
          bottom = Math.max(bottom, y + (ink.actualBoundingBoxDescent ?? 0));
        }
        offset -= group.rows * lineHeight + gap * scale;
      }
      if (Number.isFinite(top + bottom)) {
        baseline = backgroundCenter - (top + bottom) / 2;
      }
    }
    const paint = (ctx, fill, outline) => {
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      ctx.textAlign = 'center';
      ctx.textBaseline = 'bottom';
      ctx.lineJoin = 'round';
      ctx.strokeStyle = outline;
      ctx.fillStyle = fill;
      let y = baseline;
      for (let groupIndex = groups.length - 1; groupIndex >= 0; groupIndex--) {
        const { font, lines, rows, size, spacing, align = 'center', position = 0, offsetPx = 0 } = groups[groupIndex];
        const lineHeight = size * style.lineHeight;
        ctx.font = font;
        ctx.textAlign = 'center';
        if ('letterSpacing' in ctx) ctx.letterSpacing = `${spacing}px`;
        ctx.lineWidth = style.history ? style.outline : style.outline * size / style.size;
        for (let i = lines.length - 1; i >= 0; i--) {
          const lineY = edgeRows ? edgeRows[groupIndex].baseline : y - (rows - 1 - i) * lineHeight;
          let textX = left;
          if (style.history) {
            const ink = ctx.measureText(lines[i]);
            const stroke = ctx.lineWidth / 2;
            const first = (ink.actualBoundingBoxLeft ?? ink.width / 2) + stroke;
            const last = width - (ink.actualBoundingBoxRight ?? ink.width / 2) - stroke;
            const anchor = align === 'left' ? first : align === 'right' ? last : (first + last) / 2;
            textX = anchor + captionHorizontalOffset(width, position, offsetPx);
          }
          paintLine(ctx, lines[i], textX, lineY, limit, style.outline > 0, spacing);
        }
        y -= rows * lineHeight + gap * scale;
      }
    };

    if (style.shadow > 0) {
      resize(shadowMask, pixelsWide, pixelsHigh);
      shadowContext.setTransform(1, 0, 0, 1, 0, 0);
      shadowContext.clearRect(0, 0, pixelsWide, pixelsHigh);
      paint(shadowContext, '#000', '#000');
      context.save();
      context.globalAlpha = style.shadow / 100;
      if (style.blur > 0) context.filter = `blur(${style.blur * dpr}px)`;
      context.drawImage(shadowMask, 0, style.distance * dpr);
      context.restore();
    }
    paint(context, style.textColor, style.outlineColor);
    present(true);
  }

  composite.addEventListener('webglcontextlost', event => {
    event.preventDefault();
    backend = null;
    raster.hidden = false;
    composite.hidden = true;
  });
  composite.addEventListener('webglcontextrestored', () => {
    try { backend = initializeGl(composite); } catch { backend = null; }
    if (previous) draw(...previous);
  });

  return draw;
}
