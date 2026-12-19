// Windows endpoint names often end with the adapter name in parentheses.
function splitDeviceName(name) {
  const pairs = { ')': '(', '）': '（' };
  const closings = [];
  for (let index = name.length - 1; index >= 0; index--) {
    const char = name[index];
    if (pairs[char]) closings.push(pairs[char]);
    else if (char === closings.at(-1)) {
      closings.pop();
      if (closings.length) continue;
      const title = name.slice(0, index).trimEnd();
      const detail = name.slice(index + 1, -1).trim();
      if (title && detail) return [title, detail];
    }
    if (!closings.length) break;
  }
  return [name, ''];
}

export function mountInputDevices(row, t, call) {
  const trigger = row.querySelector('#input-device');
  const currentName = row.querySelector('#input-device-name');
  const currentDetail = row.querySelector('#input-device-detail');
  const menu = row.querySelector('#input-device-menu');
  const options = menu.querySelector('.input-device-options');
  const lockedInput = row.querySelector('.input-device-locked');
  const lockedDetail = lockedInput.querySelector('small');
  const level = row.querySelector('#input-level');
  const track = row.querySelector('.input-meter-track');
  const db = row.querySelector('#input-db');
  const gate = row.querySelector('#input-gate');
  const gateValue = row.querySelector('#input-gate-value');
  const gain = row.querySelector('#input-gain');
  const knob = row.querySelector('.gain-knob');
  const gainValue = row.querySelector('#input-gain-value');
  const learn = row.querySelector('#input-learn');
  const status = row.querySelector('#input-dsp-status');
  const isOpen = () => menu.matches(':popover-open');
  let devices = [];
  let active;
  let visible = true;
  let metering = false;
  let meterSupported = false;
  let upstream = false;
  let effectReady = false;
  let locked = false;
  let placeholder = 'readingDevices';
  let dsp = {};
  let drag;
  const pending = {};
  let editId = Date.now();

  function edit(patch) {
    const id = ++editId;
    for (const key of ['gateDb', 'gainDb']) {
      if (key in patch) pending[key] = id;
    }
    void call('setInputDsp', { ...patch, editId: id });
  }

  function toDb(peak) {
    return Number.isFinite(peak) && peak > 0 ? 20 * Math.log10(Math.min(peak, 1)) : -Infinity;
  }

  function position(value) {
    return `${100 * (Math.max(gate.min, value) - gate.min) / (gate.max - gate.min)}%`;
  }

  function showLevel(peak, blockedPeak) {
    const decibels = toDb(peak);
    level.value = metering ? Math.max(level.min, decibels) : Number(level.min);
    // Only show the blocked input when the processed peak is below the meter floor.
    const blocked = metering && decibels < level.min ? toDb(blockedPeak) : -Infinity;
    track.style.setProperty('--blocked-width', position(blocked));
    const numberText = Number.isFinite(decibels) ? Math.round(decibels) : '−∞';
    db.textContent = metering ? `${numberText} dB` : '—';
    level.setAttribute('aria-valuetext', metering ? `${numberText} dBFS` : '—');
  }

  function renderGate() {
    level.low = Number(gate.value);
    gateValue.textContent = gate.value === gate.min ? t('inputGateOff', '关') : `${gate.value} dB`;
    gate.setAttribute('aria-valuetext', gateValue.textContent);
    track.style.setProperty('--gate-position', position(gate.value));
  }

  function renderGain() {
    const value = Number(gain.value);
    const arc = 270 * (value - gain.min) / (gain.max - gain.min);
    knob.style.setProperty('--gain-arc', `${arc}deg`);
    gainValue.textContent = `${value > 0 ? '+' : ''}${value} dB`;
    gain.setAttribute('aria-valuetext', gainValue.textContent);
  }

  function renderLearn() {
    learn.disabled = !metering || typeof dsp.denoise !== 'boolean';
    learn.setAttribute('aria-pressed', String(Boolean(dsp.denoise)));
    learn.setAttribute('aria-busy', String(Boolean(dsp.learning)));
    const hint = dsp.learning ? t('inputLearning', '正在学习，请保持安静。右键取消。')
      : dsp.denoise ? t('inputDenoiseOn', '降噪已开启。右键关闭，点击重新学习。')
      : dsp.hasNoiseProfile ? t('inputDenoiseOff', '降噪已关闭。右键开启，点击重新学习。')
      : t('inputLearn', '点击学习 2 秒环境噪声，请勿说话。右键关闭降噪。');
    const error = dsp.saveFailed ? t('inputSaveFailed', '无法保存输入设置。')
      : dsp.learnFailed ? t('inputLearnFailed', '未采集到有效噪声，请重试。') : '';
    learn.title = error ? `${error} ${hint}` : hint;
    learn.setAttribute('aria-label', learn.title);
    status.textContent = dsp.saveFailed ? t('inputUnsaved', '保存失败')
      : dsp.learning ? t('inputSampling', '学习中…') : dsp.learnFailed ? t('inputRetry', '请重试') : '';
    status.title = error || hint;
    status.hidden = !status.textContent;
  }

  learn.addEventListener('click', () => {
    if (!learn.disabled && !dsp.learning) edit({ learnNoise: true });
  });
  learn.addEventListener('contextmenu', event => {
    event.preventDefault();
    if (!learn.disabled && (dsp.learning || dsp.hasNoiseProfile)) {
      edit({ denoise: !dsp.learning && !dsp.denoise });
    }
  });

  function applyDsp(item) {
    dsp = item;
    for (const [key, control] of [['gateDb', gate], ['gainDb', gain]]) {
      if (!Number.isFinite(item[key])) continue;
      if (key in pending && !(item.ack >= pending[key])) continue;
      delete pending[key];
      control.value = String(item[key]);
    }
    renderGate();
    renderGain();
    renderLearn();
  }

  function wireControl(control, key, render) {
    let adjusted = false;
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture', 'keyup', 'blur']) {
      control.addEventListener(type, () => {
        if (adjusted) edit({ flush: true });
        adjusted = false;
      });
    }
    control.addEventListener('keydown', () => { control.dataset.keyboard = ''; });
    control.addEventListener('pointerenter', () => {
      const other = control === gain ? gate : gain;
      delete other.dataset.keyboard;
    });
    for (const type of ['pointerdown', 'blur']) {
      control.addEventListener(type, () => { delete control.dataset.keyboard; });
    }
    control.addEventListener('input', () => {
      if (control.disabled) return;
      const value = Number(control.value);
      if (!Number.isFinite(value)) return;
      render();
      adjusted = true;
      edit({ [key]: value });
    });
    control.addEventListener('wheel', event => {
      if (event.ctrlKey || event.deltaY === 0 || control.disabled) return;
      event.preventDefault();
      const previous = control.value;
      if (event.deltaY < 0) control.stepUp();
      else control.stepDown();
      if (control.value !== previous) control.dispatchEvent(new Event('input', { bubbles: true }));
    }, { passive: false });
  }

  wireControl(gate, 'gateDb', renderGate);
  wireControl(gain, 'gainDb', renderGain);

  function measureGainRoom() {
    const { left, width } = knob.getBoundingClientRect();
    knob.style.setProperty('--gain-room', `${innerWidth - left - width / 2 - 6}px`);
  }
  gain.addEventListener('pointerenter', measureGainRoom);
  gain.addEventListener('focus', measureGainRoom);
  window.addEventListener('resize', measureGainRoom);

  gain.addEventListener('pointerdown', event => {
    if (event.button !== 0 || gain.disabled || drag) return;
    event.preventDefault();
    gain.focus({ preventScroll: true });
    gain.setPointerCapture(event.pointerId);
    drag = { id: event.pointerId, y: event.clientY, value: Number(gain.value) };
  });
  gain.addEventListener('pointermove', event => {
    if (!drag || drag.id !== event.pointerId) return;
    const before = gain.value;
    gain.value = String(drag.value + Math.round((drag.y - event.clientY) / 3));
    if (before !== gain.value) gain.dispatchEvent(new Event('input', { bubbles: true }));
  });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    gain.addEventListener(type, event => {
      if (drag?.id === event.pointerId) drag = undefined;
    });
  }

  renderGate();
  renderGain();
  renderLearn();

  function syncMeter() {
    const shouldMeter = visible && (upstream || Boolean(active)) && meterSupported && (!locked || effectReady);
    if (metering === shouldMeter) return;
    metering = shouldMeter;
    if (!metering) showLevel(0);
    renderLearn();
    void call('setInputMeter', metering);
  }

  function labels(entry) {
    if (entry?.name == null) return [t('systemDefault', '系统默认'), ''];
    if (entry.id === 'loopback:default') return [t('systemDefaultOutput', '系统默认输出'), entry.name];
    const name = entry.name.trimEnd();
    if (entry.id.startsWith('aud-io:')) {
      const source = entry.id.slice('aud-io:'.length);
      const title = name.replace(/^Aud-IO · /, '');
      const suffix = ` (${source})`;
      const effect = effectLabel(entry.id);
      if (effect) return [title.endsWith(suffix) ? title.slice(0, -suffix.length) : t('effectInput', '效果器输入'), effect];
      return title.endsWith(suffix)
        ? [title.slice(0, -suffix.length), `Aud-IO · ${source}`]
        : [title, 'Aud-IO'];
    }
    const [title, detail] = splitDeviceName(name);
    if (!entry.id.startsWith('loopback:')) return [title, detail];
    const loopback = t('outputLoopback', '输出回环');
    return [title, detail ? `${loopback} · ${detail}` : loopback];
  }

  function effectLabel(id) {
    const version = /^aud-io:nowsub-(fx|vst3)-v(\d+)-(\d+)-(\d+)-\d+-\d+-\d+$/.exec(id ?? '');
    if (!version) return '';
    const label = version[1] === 'vst3' ? t('vst3Subtitle', 'VST3 · 实时字幕') : t('audcoreSubtitle', '声核 · 实时字幕');
    return `${label} v.${version.slice(2).join('.')}`;
  }

  function setText(name, detail, [title, subtitle]) {
    name.textContent = title;
    detail.textContent = subtitle;
    detail.hidden = !subtitle;
  }

  function renderOptions() {
    const focused = options.contains(document.activeElement);
    options.replaceChildren(...devices.map(entry => {
      const label = document.createElement('label');
      const input = document.createElement('input');
      const text = document.createElement('span');
      const name = document.createElement('span');
      const detail = document.createElement('small');
      input.type = 'radio';
      input.name = 'input-device-choice';
      input.value = entry.id;
      input.checked = entry.id === active?.id;
      text.className = 'input-device-text';
      text.append(name, detail);
      setText(name, detail, labels(entry));
      label.title = [name.textContent, detail.textContent].filter(Boolean).join(' · ');
      label.append(input, text);
      return label;
    }));
    if (focused) options.querySelector('input:checked')?.focus({ preventScroll: true });
  }

  function renderTrigger() {
    trigger.hidden = locked;
    lockedInput.hidden = !locked;
    lockedDetail.textContent = locked ? effectLabel(active?.id) : '';
    if (active) {
      currentName.removeAttribute('data-i18n');
      setText(currentName, currentDetail, labels(active));
    } else {
      currentName.dataset.i18n = placeholder;
      const fallbacks = {
        readingDevices: '读取设备中…',
        deviceError: '无法读取设备',
        upstreamAudio: '由上游提供音频',
        inputOffline: '识别服务未连接',
        noActiveInput: '未启用音频输入',
      };
      setText(currentName, currentDetail, [t(placeholder, fallbacks[placeholder]), '']);
    }
    trigger.title = [currentName.textContent, currentDetail.textContent].filter(Boolean).join(' · ');
  }

  function close() {
    if (isOpen()) menu.hidePopover();
  }

  trigger.addEventListener('click', () => {
    if (isOpen()) {
      close();
      return;
    }
    renderOptions();
    const anchor = trigger.getBoundingClientRect();
    const inset = 8;
    const width = Math.min(Math.max(anchor.width, 260), Math.max(0, innerWidth - inset * 2));
    menu.style.width = `${width}px`;
    menu.style.left = `${Math.max(inset, Math.min(anchor.left, innerWidth - width - inset))}px`;
    menu.style.maxHeight = `${Math.max(0, innerHeight - inset * 2)}px`;
    menu.style.top = `${anchor.top}px`;
    menu.showPopover({ source: trigger });
    menu.style.top = `${Math.max(inset, Math.min(anchor.top, innerHeight - inset - menu.offsetHeight))}px`;
    const choice = options.querySelector('input:checked') ?? options.querySelector('input');
    choice?.focus({ preventScroll: true });
    if (options.scrollHeight > options.clientHeight) choice?.parentElement.scrollIntoView({ block: 'nearest' });
  });
  menu.addEventListener('toggle', () => trigger.setAttribute('aria-expanded', String(isOpen())));
  document.addEventListener('pointerdown', event => {
    if (isOpen() && !menu.contains(event.target) && !trigger.contains(event.target)) close();
  }, { capture: true });
  row.closest('.settings-content').addEventListener('scroll', close, { passive: true });
  window.addEventListener('resize', close);

  function select(event) {
    if (!isOpen() || !event.target.matches('input[type="radio"]')) return;
    const selected = event.target.value;
    close();
    trigger.focus();
    if (selected !== active?.id) {
      showLevel(0);
      void call('setInput', selected);
    }
  }

  options.addEventListener('click', select);
  options.addEventListener('change', select);
  options.addEventListener('keydown', event => {
    if (event.key === 'Enter') select(event);
    if (event.key === 'Tab') close();
  });

  return {
    setVisible(next) {
      visible = Boolean(next);
      syncMeter();
    },
    updateLevel(peak, blockedPeak) { if (metering) showLevel(peak, blockedPeak); },
    updateDsp(item) { applyDsp(item); },
    update(item) {
      const next = Array.isArray(item.devices) ? item.devices.filter(entry => typeof entry?.id === 'string') : [];
      if (item.error && !next.length && devices.length) return;
      locked = item.locked === true;
      meterSupported = !item.offline && item.inputMeter === true;
      effectReady = item.effectReady === true;
      upstream = item.selectable === false && !locked;
      devices = upstream ? [] : next;
      const previous = active?.id;
      active = devices.find(entry => entry.id === item.active)
        ?? devices.find(entry => entry.name != null && !entry.id.startsWith('loopback:') && entry.name === item.active);
      if (previous !== active?.id) showLevel(0);
      gate.disabled = !meterSupported || !Number.isFinite(item.gateDb);
      gain.disabled = !meterSupported || !Number.isFinite(item.gainDb);
      if (item.offline) {
        delete pending.gateDb;
        delete pending.gainDb;
      }
      applyDsp(item);
      syncMeter();
      trigger.disabled = locked || !devices.length;
      placeholder = item.offline ? 'inputOffline'
        : item.error ? 'deviceError'
        : devices.length ? 'noActiveInput' : 'upstreamAudio';
      renderTrigger();
      if (trigger.disabled) close();
      else if (isOpen()) renderOptions();
    },
    updateNames() {
      renderTrigger();
      renderGate();
      renderLearn();
      if (isOpen()) renderOptions();
    }
  };
}
