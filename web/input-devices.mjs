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
  const test = row.querySelector('#test-input');
  const level = row.querySelector('#input-level');
  const db = row.querySelector('#input-db');
  const isOpen = () => menu.matches(':popover-open');
  let devices = [];
  let active;
  let testing = false;
  let locked = false;
  let placeholder = 'readingDevices';

  function showLevel(peak) {
    const decibels = Number.isFinite(peak) && peak > 0 ? 20 * Math.log10(Math.min(peak, 1)) : -Infinity;
    level.value = Math.max(level.min, decibels);
    db.textContent = testing ? `${Number.isFinite(decibels) ? Math.round(decibels) : '−∞'} dBFS` : '—';
    level.setAttribute('aria-valuetext', db.textContent);
  }

  function setTesting(enabled) {
    if (testing === enabled) return;
    testing = enabled;
    test.dataset.i18n = testing ? 'stopInputTest' : 'testInput';
    test.textContent = t(test.dataset.i18n, testing ? '停止测试' : '测试输入');
    showLevel(0);
    void call('setInputMeter', enabled);
  }

  test.addEventListener('click', () => setTesting(!testing));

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
    const width = Math.min(anchor.width, Math.max(0, innerWidth - inset * 2));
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
      setTesting(false);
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
    stopTest() { setTesting(false); },
    updateLevel(peak) { if (testing) showLevel(peak); },
    update(item) {
      const next = Array.isArray(item.devices) ? item.devices.filter(entry => typeof entry?.id === 'string') : [];
      if (item.error && !next.length && devices.length) return;
      locked = item.locked === true;
      devices = item.selectable === false && !locked ? [] : next;
      const previous = active?.id;
      active = devices.find(entry => entry.id === item.active)
        ?? devices.find(entry => entry.name != null && !entry.id.startsWith('loopback:') && entry.name === item.active);
      test.disabled = !active || item.inputMeter !== true || (locked && !item.effectReady);
      if (test.disabled || previous !== active?.id) setTesting(false);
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
      if (isOpen()) renderOptions();
    }
  };
}
