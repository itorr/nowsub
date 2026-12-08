import { defaultStyle, mergeStyle, captionLayoutKey, readCaptionLayout } from './protocol.mjs';
import { mountSkins } from './skins.mjs';
import { mountInputDevices } from './input-devices.mjs';
import { mountWindowControls, parseCaptionColor } from './window-controls.mjs';
import { mountSmartLaunch } from './smart-launch.mjs';
import { mountSettingsDesign } from './settings-design.mjs';
import { mountRangeWheel } from './range-wheel.mjs';

export function mountSettings(host) {
  document.body.append(document.querySelector('#settings').content.cloneNode(true));
  const localLayout = readCaptionLayout();
  const numberBindings = new Map();
  let localBaseSize = 100;
  const layoutPane = document.querySelector('#page-layout .sliders');
  mountWindowControls(host);
  const positionTicks = '<small style="grid-column:2;display:flex;justify-content:space-between;color:var(--muted)"><span>左100%</span><span>0</span><span>右100%</span></small>';
  layoutPane.insertAdjacentHTML('afterbegin', `
    <label class="setting-row setting-pair"><span>显示方式</span>
      <select id="caption-row-count"><option value="single">单行（当前句）</option><option value="history-first">上行历史句＋下行当前句</option><option value="current-first">上行当前句＋下行历史句</option></select>
    </label>
    <label class="range-row"><span>两行间距</span><input id="caption-row-gap" type="range" min="0" max="100" step="1"><output for="caption-row-gap"></output></label>
    <label class="range-row"><span>历史句字号</span><input id="caption-previous-size" type="range" min="1" max="150" step="1" value="100"><output for="caption-previous-size"></output></label>
    <div class="setting-row setting-pair"><span>历史句对齐</span><div class="languages" role="group" aria-label="历史句对齐">
      <label><input type="radio" name="history-align" value="left"><span>左对齐</span></label>
      <label><input type="radio" name="history-align" value="center"><span>居中</span></label>
      <label><input type="radio" name="history-align" value="right"><span>右对齐</span></label>
    </div></div>
    <label class="range-row" style="--range-value-width:8ch" title="偏移＝窗口宽度百分比＋像素；左为负，右为正。拖动调整百分比，滚轮调整像素"><span>历史句偏移</span><input id="caption-history-position" type="range" min="-100" max="100" step="1" value="0"><output for="caption-history-position" style="white-space:nowrap"></output>${positionTicks}</label>
    <label class="range-row"><span>当前句字号</span><input id="caption-current-size" type="range" min="1" max="150" step="1" value="100"><output for="caption-current-size"></output></label>
    <div class="setting-row setting-pair"><span>当前句对齐</span><div class="languages" role="group" aria-label="当前句对齐">
      <label><input type="radio" name="current-align" value="left"><span>左对齐</span></label>
      <label><input type="radio" name="current-align" value="center"><span>居中</span></label>
      <label><input type="radio" name="current-align" value="right"><span>右对齐</span></label>
    </div></div>
    <label class="range-row" style="--range-value-width:8ch" title="偏移＝窗口宽度百分比＋像素；左为负，右为正。拖动调整百分比，滚轮调整像素"><span>当前句偏移</span><input id="caption-current-position" type="range" min="-100" max="100" step="1" value="0"><output for="caption-current-position" style="white-space:nowrap"></output>${positionTicks}</label>
  `);
  const rowCount = document.querySelector('#caption-row-count');
  const rowGap = document.querySelector('#caption-row-gap');
  const gapOutput = layoutPane.querySelector('output[for="caption-row-gap"]');
  const previousSize = document.querySelector('#caption-previous-size');
  const currentSize = document.querySelector('#caption-current-size');
  const historyPosition = document.querySelector('#caption-history-position');
  const currentPosition = document.querySelector('#caption-current-position');
  const historyAlign = [...layoutPane.querySelectorAll('input[name="history-align"]')];
  const currentAlign = [...layoutPane.querySelectorAll('input[name="current-align"]')];
  document.querySelector('#size').closest('.range-row').hidden = true;
  function refreshLocalLayout() {
    rowCount.value = localLayout.rows === 1 ? 'single' : localLayout.order;
    rowGap.value = String(localLayout.gap);
    rowGap.disabled = localLayout.rows === 1;
    gapOutput.textContent = `${localLayout.gap} px`;
    previousSize.value = String(localLayout.previousSize ?? localBaseSize);
    currentSize.value = String(localLayout.currentSize ?? localBaseSize);
    previousSize.disabled = localLayout.rows === 1;
    for (const [input, value] of [[historyPosition, localLayout.historyPosition], [currentPosition, localLayout.currentPosition]]) {
      input.value = String(value);
      const label = value === 0 ? '0' : `${value < 0 ? '左' : '右'}${Math.abs(value)}%`;
      layoutPane.querySelector(`output[for="${input.id}"]`).textContent = label;
      input.setAttribute('aria-valuetext', label);
    }
    for (const role of ['history','current']) {
      const pixels = document.getElementById(`caption-${role}-offset-px`);
      if (pixels) {
        if (document.activeElement !== pixels) pixels.value = String(localLayout[`${role}OffsetPx`] ?? 0);
        pixels.disabled = role === 'history' && localLayout.rows === 1;
      }
    }
    historyPosition.disabled = localLayout.rows === 1;
    for (const input of historyAlign) {
      input.checked = input.value === localLayout.historyAlign;
      input.disabled = localLayout.rows === 1;
    }
    for (const input of currentAlign) input.checked = input.value === localLayout.currentAlign;
    layoutPane.querySelector('output[for="caption-previous-size"]').textContent = previousSize.value + '%';
    layoutPane.querySelector('output[for="caption-current-size"]').textContent = currentSize.value + '%';
    syncNumberInputs();
  }
  function saveLocalLayout() {
    localLayout.rows = rowCount.value === 'single' ? 1 : 2;
    if (localLayout.rows === 2) localLayout.order = rowCount.value;
    localLayout.gap = Number(rowGap.value);
    localLayout.previousSize = Number(previousSize.value);
    localLayout.currentSize = Number(currentSize.value);
    localLayout.historyPosition = Number(historyPosition.value);
    localLayout.currentPosition = Number(currentPosition.value);
    for (const role of ['history','current']) {
      const pixels = document.getElementById(`caption-${role}-offset-px`);
      if (pixels?.value.trim() && pixels.validity.valid) localLayout[`${role}OffsetPx`] = pixels.valueAsNumber;
    }
    localLayout.historyAlign = historyAlign.find(input => input.checked)?.value || 'center';
    localLayout.currentAlign = currentAlign.find(input => input.checked)?.value || 'center';
    localStorage.setItem(captionLayoutKey, JSON.stringify(localLayout));
    refreshLocalLayout();
  }
  rowCount.addEventListener('change', saveLocalLayout);
  rowGap.addEventListener('input', saveLocalLayout);
  previousSize.addEventListener('input', saveLocalLayout);
  currentSize.addEventListener('input', saveLocalLayout);
  for (const input of [historyPosition, currentPosition]) input.addEventListener('input', saveLocalLayout);
  for (const input of [...historyAlign, ...currentAlign]) input.addEventListener('change', saveLocalLayout);
  refreshLocalLayout();
  const settingsPane = document.querySelector('.settings');
  let messages = {};
  const t = (key, fallback) => messages[key] ?? fallback;
  const named = (key, fallback, name) => t(key, fallback).replace('{name}', () => name);
  const inputRow = document.querySelector('#input-row');
  const inputDevices = mountInputDevices(inputRow, t, call);
  const segmentation = document.querySelector('#segmentation-settings');
  const segmentationInputs = [...segmentation.querySelectorAll('[data-segmentation]')];
  let appliedSegmentation;
  let segmentationTimer;
  let segmentationPending = false;
  let lastSegmentationSend = -Infinity;
  const segmentationInterval = 120;

  function showSegmentation(options) {
    for (const input of segmentationInputs) {
      const value = options[input.dataset.segmentation];
      if (input.type === 'checkbox') input.checked = value;
      else {
        input.valueAsNumber = value;
        formatRange(input);
      }
    }
  }

  function readSegmentation() {
    return Object.fromEntries(segmentationInputs.map(input => [
      input.dataset.segmentation, input.type === 'checkbox' ? input.checked : input.valueAsNumber,
    ]));
  }

  function queueSegmentation(immediate = false) {
    clearTimeout(segmentationTimer);
    if (segmentationPending) return;
    const wait = immediate ? 0 : Math.max(0, segmentationInterval - (performance.now() - lastSegmentationSend));
    if (wait) segmentationTimer = setTimeout(sendSegmentation, wait);
    else void sendSegmentation();
  }

  async function sendSegmentation() {
    const options = readSegmentation();
    if (Object.keys(options).every(key => options[key] === appliedSegmentation[key])) return;
    segmentationPending = true;
    lastSegmentationSend = performance.now();
    const applied = await call('setSegmentation', options);
    segmentationPending = false;
    if (applied) appliedSegmentation = applied;
    const latest = readSegmentation();
    if (Object.keys(options).some(key => options[key] !== latest[key])) queueSegmentation();
    else if (!applied) showSegmentation(appliedSegmentation);
  }

  if (typeof host.getSegmentation === 'function') {
    void call('getSegmentation').then(options => {
      if (!options) return;
      appliedSegmentation = options;
      showSegmentation(options);
      segmentation.hidden = false;
    });
    for (const input of segmentationInputs) {
      if (input.type === 'checkbox') {
        input.addEventListener('change', () => queueSegmentation(true));
      } else {
        input.addEventListener('input', () => {
          formatRange(input);
          queueSegmentation();
        });
      }
    }
  }
  const hostEffects = document.querySelector('.host-effect-inputs');
  const effectFiles = [...hostEffects.querySelectorAll('[data-effect-file]')];
  const welcome = settingsPane.querySelector('.first-run');
  const welcomeStatus = welcome.querySelector('[role="status"]');
  const welcomeTiles = [...welcome.querySelectorAll('[data-welcome-input]')];
  const welcomeFx = welcome.querySelector('[data-welcome-input="fx"]');
  let welcomeState = { active: false };
  let welcomeInputs;
  let welcomeFxAvailable = false;

  function wireEffectFile(button, kind) {
    let press;
    let dragged = false;
    if (kind === 'fx') {
      button.addEventListener('pointerdown', event => {
        if (event.button !== 0 || event.pointerType !== 'mouse') return;
        press = { x: event.clientX, y: event.clientY };
        dragged = false;
        button.setPointerCapture(event.pointerId);
      });
      button.addEventListener('pointermove', event => {
        if (!press || !(event.buttons & 1) ||
            Math.hypot(event.clientX - press.x, event.clientY - press.y) < 5) return;
        press = undefined;
        dragged = true;
        void call('dragHostEffect');
      });
      for (const event of ['pointerup', 'pointercancel', 'lostpointercapture']) {
        button.addEventListener(event, () => { press = undefined; });
      }
    }
    button.addEventListener('click', event => {
      if (dragged && event.detail) return;
      void call('openHostEffect', kind);
    });
  }

  for (const button of effectFiles) wireEffectFile(button, button.dataset.effectFile);
  wireEffectFile(welcomeFx, 'fx');
  for (const button of welcomeTiles) {
    const choice = button.dataset.welcomeInput;
    if (choice === 'fx') continue;
    button.addEventListener('click', () => {
      if (!welcomeState.active || button.disabled) return;
      if (choice === 'custom') void call('finishWelcome');
      else void call('chooseWelcomeInput', choice);
    });
  }

  function renderWelcome() {
    welcome.hidden = !welcomeState.active;
    settingsPane.toggleAttribute('data-welcome', welcomeState.active);
    for (const button of welcomeTiles) {
      const choice = button.dataset.welcomeInput;
      button.disabled = choice === 'fx' ? !welcomeFxAvailable
        : choice !== 'custom' && Boolean(welcomeState.pending || welcomeInputs?.offline || welcomeInputs?.selectable === false);
    }
    const key = welcomeState.error || (welcomeInputs?.offline ? 'inputOffline'
      : welcomeState.pending ? 'welcomeConnecting' : 'welcomeHint');
    welcomeStatus.dataset.i18n = key;
    welcomeStatus.textContent = t(key, key === 'welcomeHint' ? '开始识别后，字幕会显示在屏幕上。' : '');
  }
  const languages = document.querySelector('#languages');
  const languageMenu = languages.querySelector('select');
  const languageTabs = [...languages.querySelectorAll('input[name="language"]')];
  const translation = document.querySelector('#page-translation');
  const downloads = translation.querySelector('.translation-downloads');
  const translationModules = new Map();
  for (const card of translation.querySelectorAll('[data-direction]')) {
    const { direction } = card.dataset;
    const download = downloads.querySelector(`[data-download="${direction}"]`);
    const input = card.querySelector('input');
    const button = card.querySelector('button');
    const status = card.querySelector('.translation-status');
    const progress = download.querySelector('progress');
    const percentage = download.querySelector('output');
    const label = card.querySelector('strong');
    const downloadLabel = download.querySelector('span');
    translationModules.set(direction, { input, button, status, download, progress, percentage, label, downloadLabel });
    button.addEventListener('click', () => void call(button.dataset.method, direction));
  }
  for (const [id, key] of [['text-color','textColor'], ['outline-color','outlineColor']]) {
    const picker=document.getElementById(id);
    const text=document.createElement('input');text.type='text';text.id='caption-'+id;
    text.placeholder='#FFFFFF 或 rgb(255,255,255)';text.spellcheck=false;
    text.setAttribute('aria-label',key==='textColor'?'字体颜色 HEX / RGB':'描边颜色 HEX / RGB');
    picker.after(text);
  }
  const colorFields = [['caption-text-color','textColor'],['caption-outline-color','outlineColor']].map(([id,key])=>({input:document.getElementById(id),key}));
  for (const {input,key} of colorFields) {
    const update = commit => {
      const value = parseCaptionColor(input.value);
      input.setCustomValidity(value ? '' : '请输入 HEX 颜色或 RGB，例如 #FFFFFF、rgb(255,255,255)。');
      input.setAttribute('aria-invalid', String(!value));
      if(value){changeStyle(key,value);if(commit)input.value=value}
    };
    input.addEventListener('input',()=>update(false));
    input.addEventListener('change',()=>update(true));
    input.addEventListener('keydown',event=>{if(event.key==='Enter'){event.preventDefault();update(true);input.reportValidity()}});
  }
  const controls = [...document.querySelectorAll('[data-style]')];
  const nativeColorFields = [...document.querySelectorAll('[data-style-color]')];
  const fontMenu = document.querySelector('#font-override');
  let fontOverride = '';
  let savedFontOption;

  function showFontOverride() {
    savedFontOption?.remove();
    savedFontOption = undefined;
    fontMenu.value = fontOverride;
    if (fontMenu.selectedIndex < 0) {
      savedFontOption = new Option(fontOverride, fontOverride, false, true);
      fontMenu.add(savedFontOption);
    }
  }

  void call('getFonts').then(fonts => {
    if (Array.isArray(fonts)) {
      for (const font of fonts) fontMenu.add(new Option(font, font));
    }
    showFontOverride();
    fontMenu.disabled = false;
  });
  fontMenu.addEventListener('change', async () => {
    fontMenu.disabled = true;
    await call('setStyle', { fontOverride: fontMenu.value || null });
    showFontOverride();
    fontMenu.disabled = false;
  });
  const setSkinAccent = hue => document.body.style.setProperty('--skin-hue', String(hue * 360 / 256));
  const navigation = document.querySelector('.settings-nav');
  const title = document.querySelector('#settings-title');
  const panel = document.querySelector('.settings-content');
  const scrollbar = document.querySelector('.settings-scrollbar');
  let scrollbarTimer;
  panel.addEventListener('scroll', () => {
    const travel = panel.scrollHeight - panel.clientHeight;
    if (travel <= 0) return;
    const rail = scrollbar.clientHeight;
    const height = Math.min(rail, Math.max(22, rail * panel.clientHeight / panel.scrollHeight));
    const top = (rail - height) * Math.max(0, Math.min(1, panel.scrollTop / travel));
    scrollbar.style.setProperty('--thumb-height', `${height}px`);
    scrollbar.style.setProperty('--thumb-top', `${top}px`);
    scrollbar.setAttribute('data-active', '');
    clearTimeout(scrollbarTimer);
    scrollbarTimer = setTimeout(() => scrollbar.removeAttribute('data-active'), 650);
  }, { passive: true });
  const apiAddress = document.querySelector('#settings-api-address');
  const sourceAddress = document.querySelector('#settings-source-address');
  const spoutSettings = document.querySelector('#spout-settings');
  const spoutEnabled = document.querySelector('#spout-enabled');
  const spoutSender = document.querySelector('#spout-sender');
  const spoutError = document.querySelector('#spout-error');
  const spoutSize = document.querySelector('#spout-size');
  const spoutWidth = spoutSize.elements.namedItem('width');
  const spoutHeight = spoutSize.elements.namedItem('height');
  const applySpoutSize = spoutSize.querySelector('button');
  let spoutOn = false;
  const version = document.querySelector('#settings-version');
  const recent = document.querySelector('#recent-updates');
  const checkUpdates = document.querySelector('#check-updates');
  const autoUpdateRow = document.querySelector('#auto-update-row');
  const autoUpdates = document.querySelector('#auto-updates');
  const installUpdate = document.querySelector('#install-update');
  const updateAvailable = document.querySelector('#update-available');
  const updateLink = document.querySelector('#about-update-link');
  let latestUpdate;
  function showUpdateLink() {
    updateAvailable.hidden = !latestUpdate || !updateLink.hasAttribute('href');
    if (!updateAvailable.hidden) updateLink.textContent = t('updateAvailable', '发现新版本 {version}').replace('{version}', latestUpdate);
  }
  checkUpdates.addEventListener('click', () => void call('checkUpdates'));
  autoUpdates.addEventListener('change', async () => {
    const enabled = autoUpdates.checked;
    const result = await call('setAutoUpdates', enabled);
    if (result === undefined) autoUpdates.checked = !enabled;
  });
  installUpdate.addEventListener('click', () => void call('installUpdate'));
  document.querySelector('#page-about').addEventListener('click', event => {
    const link = event.target.closest('a[href]');
    if (!link) return;
    event.preventDefault();
    void call('openAboutLink', link.href);
  });
  const windowInputs = document.querySelectorAll('[data-window]');
  const backgroundMenu = document.querySelector('select[data-window="background"]');
  const backgroundTabs = [...document.querySelectorAll('input[data-window="background"]')];

  function syncMenu(menu, tabs) {
    const options = tabs.map(tab => new Option(t(tab.value, tab.labels[0].textContent.trim()), tab.value,
      tab.defaultChecked, tab.checked));
    menu.replaceChildren(...options);
  }

  syncMenu(languageMenu, languageTabs);
  syncMenu(backgroundMenu, backgroundTabs);
  const updateSkins = mountSkins(host, (method, argument) => {
    if (method === 'selectSkin' && frame) {
      cancelAnimationFrame(frame);
      flush();
    }
    return call(method, argument);
  }, t, named);
  let style = {...defaultStyle};
  let patch = {};
  let frame = 0;
  let readInputs = false;
  const dragging = new Set();
  function updateTitle(option = navigation.querySelector('[aria-current="page"]')) {
    title.textContent = t(option.dataset.i18nPageTitle, option.dataset.title);
  }

  updateTitle();
  navigation.addEventListener('click', event => {
    const selected = event.target.closest('[data-page]');
    if (!selected || selected.hasAttribute('aria-current')) return;
    updateTitle(selected);
    panel.scrollTop = 0;
    for (const option of navigation.querySelectorAll('[data-page]')) {
      const current = option === selected;
      if (current) option.setAttribute('aria-current', 'page');
      else option.removeAttribute('aria-current');
      document.getElementById(option.getAttribute('aria-controls')).hidden = !current;
    }
  });
  for (const input of windowInputs) {
    const range = input.type === 'range';
    if (range) input.addEventListener('input', () => formatRange(input));
    input.addEventListener('change', () => {
      const key = input.dataset.window;
      const value = range ? input.valueAsNumber : input.type === 'checkbox' ? input.checked : input.value;
      if (typeof host.setWindow === 'function') void call('setWindow', { [key]: value });
    });
  }

  async function call(method, ...args) {
    try {
      return await host[method](...args);
    } catch {
      // 桌面宿主负责显示命令错误。
      return undefined;
    }
  }

  // 样式协议以参考窗体的字号传值，设置页显示相对百分比。
  const displayValue = (key, value) => key === 'size' ? value / defaultStyle.size * 100 : value;

  function formatRange(input) {
    const output = input.parentElement.querySelector('output');
    if (output) output.value = input.value + input.dataset.unit;
    syncNumberInput(input);
  }

  function syncNumberInput(range, force = false) {
    const number = numberBindings.get(range);
    if (!number) return;
    number.disabled = range.disabled;
    if ((force || document.activeElement !== number) && number.value !== range.value) number.value = range.value;
  }

  function syncNumberInputs() {
    for (const range of numberBindings.keys()) syncNumberInput(range);
  }

  function mountNumberInputs() {
    const units = { 'caption-row-gap': 'px', 'caption-previous-size': '%', 'caption-current-size': '%', 'caption-history-position': '%', 'caption-current-position': '%' };
    for (const range of document.querySelectorAll('.settings input[type="range"]')) {
      const row = range.closest('.range-row');
      if (row.hidden) continue;
      const output = row.querySelector('output');
      if (output) output.hidden = true;
      row.style.setProperty('--range-value-width', '12ch');
      const existingNumber = row.querySelector('[data-range-value]');
      const wrapper = existingNumber?.parentElement || document.createElement('span');
      wrapper.style.cssText = 'grid-area:1/3;display:flex;align-items:center;gap:4px;min-width:0';
      const number = existingNumber || document.createElement('input');
      number.type = 'number';
      number.id = range.id + '-number';
      number.min = range.min; number.max = range.max; number.step = range.step || '1';
      number.setAttribute('aria-label', row.querySelector(':scope > span, :scope > label')?.textContent || range.id);
      number.style.cssText = 'width:100%;min-width:0;box-sizing:border-box;text-align:right;padding:4px 6px;color:var(--mint)';
      const unit = document.createElement('small');
      wrapper.replaceChildren();
      unit.textContent = units[range.id] || range.dataset.unit || '';
      unit.style.cssText = 'color:var(--muted);white-space:nowrap';
      wrapper.append(number, unit); row.append(wrapper);
      const positionRole = range.id.match(/^caption-(history|current)-position$/)?.[1];
      if (positionRole) {
        row.classList.add('position-row');
        row.style.setProperty('--range-value-width', '25ch');
        wrapper.classList.add('position-values');
        number.setAttribute('aria-label', `${positionRole==='history'?'历史句':'当前句'}偏移百分比`);
        const plus = document.createElement('small');plus.textContent='+';plus.setAttribute('aria-hidden','true');
        const pixels = document.createElement('input');pixels.type='number';pixels.min='-32768';pixels.max='32768';pixels.step='1';
        pixels.id=`caption-${positionRole}-offset-px`;pixels.value=String(localLayout[`${positionRole}OffsetPx`]??0);
        pixels.setAttribute('aria-label',`${positionRole==='history'?'历史句':'当前句'}像素偏移（左负右正）`);
        pixels.title='左移填负数，右移填正数；与百分比偏移相加';
        const pxUnit=document.createElement('small');pxUnit.textContent='px';
        wrapper.append(plus,pixels,pxUnit);
        pixels.addEventListener('input',()=>{if(pixels.value.trim()&&pixels.validity.valid)saveLocalLayout();});
        pixels.addEventListener('change',()=>{if(!pixels.value.trim()||!pixels.validity.valid)pixels.value=String(localLayout[`${positionRole}OffsetPx`]??0);});
      }
      numberBindings.set(range, number);
      const apply = commit => {
        if (!number.value.trim() || !Number.isFinite(number.valueAsNumber)) {
          if (commit) syncNumberInput(range, true);
          return;
        }
        if (!commit && !number.validity.valid) return;
        const min = Number(range.min), max = Number(range.max), step = Number(range.step) || 1;
        const bounded = Math.max(min, Math.min(max, number.valueAsNumber));
        const precision = Math.min(12, (range.step.split('.')[1] || '').length);
        const value = Math.max(min, Math.min(max, Number((min + Math.round((bounded - min) / step + 1e-9) * step).toFixed(precision))));
        range.value = String(value);
        range.dispatchEvent(new Event('input', { bubbles: true }));
        if (commit) range.dispatchEvent(new Event('change', { bubbles: true }));
        if (commit) syncNumberInput(range, true);
      };
      range.addEventListener('input', () => syncNumberInput(range, true));
      number.addEventListener('input', () => apply(false));
      number.addEventListener('change', () => apply(true));
      number.addEventListener('blur', () => apply(true));
      number.addEventListener('keydown', event => {
        if (event.key === 'Enter') { event.preventDefault(); apply(true); number.blur(); }
        if (event.key === 'Escape') { event.preventDefault(); syncNumberInput(range, true); number.blur(); }
      });
      syncNumberInput(range, true);
    }
  }

  settingsPane.addEventListener('dblclick', event => {
    const input = event.target.closest('input[type="range"]');
    if (!input || input.disabled) return;
    const key = input.dataset.style;
    if (key === 'outline') {
      queueStyle(key, null);
      return;
    }
    const value = key ? displayValue(key, defaultStyle[key]) : Number(input.defaultValue);
    if (!Number.isFinite(value)) return;
    input.valueAsNumber = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
    input.dispatchEvent(new Event('change', { bubbles: true }));
  });

  function renderStyle() {
    for(const {input,key} of colorFields)if(document.activeElement!==input){input.value=style[key]||defaultStyle[key];input.setCustomValidity('');input.setAttribute('aria-invalid','false')}
    for (const control of controls) {
      const key = control.dataset.style;
      if (dragging.has(key) || Object.hasOwn(patch, key)) continue;
      const value = String(displayValue(key, style[key]) ?? '');
      if (control.value !== value) control.value = value;
      formatRange(control);
      const number = control.parentElement.querySelector('[data-range-value]');
      if (number && document.activeElement !== number) number.value = control.value;
    }
    for (const input of nativeColorFields) {
      const key = input.dataset.styleColor;
      if (!Object.hasOwn(patch, key) && input.value !== style[key]) input.value = style[key];
    }
  }

  function flush() {
    frame = 0;
    const update = patch;
    patch = {};
    void call('setStyle', update);
  }

  function changeStyle(key, value) {
    style = mergeStyle(style, { [key]: value });
    queueStyle(key, style[key]);
  }

  function queueStyle(key, value) {
    patch[key] = value;
    if (!frame) frame = requestAnimationFrame(flush);
  }

  for (const input of nativeColorFields) {
    const key = input.dataset.styleColor;
    input.addEventListener('change', () => changeStyle(key, input.value));
  }
  for (const button of document.querySelectorAll('[data-reset-style-color]')) {
    button.addEventListener('click', () => queueStyle(button.dataset.resetStyleColor, null));
  }

  for (const control of controls) {
    const key = control.dataset.style;
    const isRange = control.type === 'range';
    if (isRange) {
      control.addEventListener('pointerdown', () => dragging.add(key));
      for (const event of ['pointerup', 'pointercancel', 'change', 'blur']) {
        control.addEventListener(event, () => dragging.delete(key));
      }
    }
    control.addEventListener('input', () => {
      const value = isRange ? control.valueAsNumber : control.value;
      changeStyle(key, key === 'size' ? value * defaultStyle.size / 100 : value);
      formatRange(control);
    });

  }

  renderStyle();
  mountNumberInputs();
  groupCaptionLayout();
  refreshLocalLayout();
  mountSmartLaunch(host);
  mountRangeWheel(settingsPane);
  mountSettingsDesign(host);

  function groupCaptionLayout() {
    const make = (title,ids,role) => {
      const card=document.createElement('section');card.className='layout-card';card.dataset.layoutGroup=role;
      const heading=document.createElement('h2');heading.textContent=title;card.append(heading);
      const body=document.createElement('div');body.className='sliders';card.append(body);
      for(const id of ids){const node=document.getElementById(id);if(!node)continue;const row=node.closest('.setting-row,.range-row');if(row)body.append(row)}
      return card;
    };
    const common=make('通用排版',['caption-row-count','caption-row-gap','font-override','text-color','outline-color','caption-outline-width','letter-spacing','line-height','hold'],'general');
    const history=make('历史句',['caption-previous-size','caption-history-position'],'history');
    const current=make('当前句',['caption-current-size','caption-current-position'],'current');
    history.querySelector('.sliders').insertBefore(historyAlign[0].closest('.setting-row'),historyPosition.closest('.range-row'));
    current.querySelector('.sliders').insertBefore(currentAlign[0].closest('.setting-row'),currentPosition.closest('.range-row'));
    layoutPane.append(common,history,current);
    layoutPane.classList.add('layout-card-list');
  }

  function showLanguage(value) {
    const tab = languageTabs.find(tab => tab.value === value);
    if (!tab) return;
    tab.checked = true;
    languageMenu.value = value;
  }

  let confirmedLanguage = 'auto';
  let languageRequest = 0;
  languages.addEventListener('change', async event => {
    const { value } = event.target;
    const request = ++languageRequest;
    showLanguage(value);
    if (await call('setLanguage', value) === undefined && request === languageRequest) {
      showLanguage(confirmedLanguage);
    }
  });

  function renderModule(module) {
    const { input, button, status, download, progress, percentage, label, downloadLabel, info } = module;
    const name = t(input.value, label.textContent);
    label.textContent = name;
    downloadLabel.textContent = name;
    const installed = Boolean(info?.installed);
    button.textContent = installed ? t('uninstall', '卸载') : t('install', '安装');
    button.setAttribute('aria-label', installed
      ? named('removeDirection', '卸载{name}', name) : named('installDirection', '安装{name}', name));
    input.setAttribute('aria-label', named('enableDirection', '启用{name}', name));
    progress.setAttribute('aria-label', named('directionProgress', '{name}安装进度', name));
    if (!info) return;

    const installing = info.operation === 'install';
    input.checked = info.enabled;
    input.disabled = !info.available || !installed || Boolean(info.operation);
    button.disabled = !info.available || info.external || Boolean(info.operation);
    button.dataset.method = installed ? 'uninstallTranslation' : 'installTranslation';
    status.textContent = installing ? t('installing', '安装中') : info.operation === 'uninstall'
      ? t('uninstalling', '卸载中') : info.external ? t('externalModule', '外部模块')
      : installed ? t('installed', '已安装') : t('notInstalled', '未安装');
    download.hidden = !installing;
    if (installing) {
      progress.value = info.progress;
      percentage.value = `${info.progress}%`;
    }
  }

  function applyLanguage(item) {
    confirmedLanguage = item.lang ?? 'auto';
    if (item.messages && typeof item.locale === 'string') {
      messages = item.messages;
      document.documentElement.lang = item.locale;
      document.title = t('settingsTitle', 'NowSub！设置');
      for (const element of settingsPane.querySelectorAll('[data-i18n]')) {
        element.textContent = t(element.dataset.i18n, element.textContent);
      }
      for (const [marker, attribute] of [['label', 'aria-label'], ['title', 'title'], ['placeholder', 'placeholder']]) {
        for (const element of settingsPane.querySelectorAll(`[data-i18n-${marker}]`)) {
          const key = element.getAttribute(`data-i18n-${marker}`);
          element.setAttribute(attribute, t(key, element.getAttribute(attribute)));
        }
      }
      syncMenu(languageMenu, languageTabs);
      syncMenu(backgroundMenu, backgroundTabs);
      inputDevices.updateNames();
      updateTitle();
      renderStyle();
      for (const module of translationModules.values()) renderModule(module);
      updateSkins.updateNames();
      showUpdateLink();
    }
    showLanguage(confirmedLanguage);
  }
  translation.addEventListener('change', event => {
    const directions = [...translationModules.values()]
      .map(module => module.input).filter(input => input.checked).map(input => input.value);
    void call('selectTranslation', directions);
  });

  const copySource = document.querySelector('[data-action="copy"]');
  const addToEdo = document.querySelector('[data-action="add-to-edo"]');
  const apiDocs = document.querySelector('[data-action="docs"]');
  let sourceReady = false;
  copySource.disabled = addToEdo.disabled = apiDocs.disabled = true;
  copySource.addEventListener('click', () => void call('copySource'));
  addToEdo.hidden = typeof host.addSourceToEdo !== 'function';
  addToEdo.addEventListener('click', async () => {
    addToEdo.disabled = true;
    try {
      await call('addSourceToEdo');
    } finally {
      addToEdo.disabled = !sourceReady;
    }
  });
  spoutSettings.hidden = typeof host.setSpout !== 'function';
  spoutSize.hidden = typeof host.setSpoutSize !== 'function';
  spoutSize.addEventListener('submit', async event => {
    event.preventDefault();
    applySpoutSize.disabled = true;
    await call('setSpoutSize', { width: spoutWidth.valueAsNumber, height: spoutHeight.valueAsNumber });
    applySpoutSize.disabled = false;
  });
  spoutEnabled.addEventListener('change', async () => {
    spoutEnabled.disabled = true;
    const enabled = await call('setSpout', spoutEnabled.checked);
    if (typeof enabled === 'boolean') spoutOn = enabled;
    spoutEnabled.checked = spoutOn;
    spoutEnabled.disabled = false;
  });
  apiDocs.addEventListener('click', () => void call('openApiDocs'));
  document.querySelector('[data-action="hide"]').addEventListener('click', () => void call('hideWindow'));
  if (typeof host.moveWindow === 'function') {
    settingsPane.querySelector('.settings-resize').hidden = false;
    document.querySelector('.settings').addEventListener('pointerdown', event => {
      if (event.button !== 0 || event.target.closest('button, a, input, select, textarea, label, summary, .input-device-menu, .skin-card:not([data-active]), [contenteditable]:not([contenteditable="false"])')) return;
      if (event.target === panel && event.offsetX >= panel.clientWidth) return;
      event.preventDefault();
      void call('moveWindow', event.target.closest('.settings-resize [data-edge]')?.dataset.edge);
    });
  }
  return message => {
    const payload = message?.data;
    const item = payload && typeof payload === 'object' ? payload : message;
    switch (message?.type) {
      case 'style':
        style = mergeStyle(style, payload);
        localBaseSize = style.size / defaultStyle.size * 100;
        refreshLocalLayout();
        if (fontOverride !== (message.fontOverride ?? '')) {
          fontOverride = message.fontOverride ?? '';
          showFontOverride();
        }
        renderStyle();
        break;
      case 'window':
        for (const input of windowInputs) {
          const value = item[input.dataset.window];
          if (input.type === 'checkbox' && typeof value === 'boolean') input.checked = value;
          if (input.type === 'radio' && typeof value === 'string') input.checked = input.value === value;
          if (input === backgroundMenu && typeof value === 'string') input.value = value;
          if (input.type === 'range' && Number.isFinite(value)) {
            input.valueAsNumber = value;
            formatRange(input);
          }
        }
        break;
      case 'skins': {
        const active = item.items?.find(skin => skin.id === item.active);
        setSkinAccent(active?.style?.hue ?? defaultStyle.hue);
        updateSkins.render(item);
        break;
      }
      case 'desktop':
        apiAddress.textContent = item.api ?? '';
        apiAddress.hidden = !item.api;
        if (typeof item.version === 'string') version.textContent = `v${item.version}`;
        sourceAddress.textContent = item.source ?? '';
        sourceReady = Boolean(item.source);
        copySource.disabled = addToEdo.disabled = apiDocs.disabled = !sourceReady;
        for (const [id, url] of [['bilibili', item.bilibili], ['repo', item.repository], ['lab', item.lab]]) {
          if (typeof url !== 'string') continue;
          const link = document.getElementById(`about-${id}`);
          link.href = url;
          link.querySelector('.about-url').textContent = url;
        }
        if (typeof item.updateHistory === 'string') {
          updateLink.href = item.updateHistory;
          showUpdateLink();
        }
        if (Array.isArray(item.recentChanges)) {
          recent.replaceChildren(...item.recentChanges.map(change => {
            const row = document.createElement('li');
            row.textContent = change;
            return row;
          }));
        }
        inputRow.hidden = Boolean(item.hostInput);
        for (const button of effectFiles) button.disabled = !item.hostEffects?.[button.dataset.effectFile];
        welcomeFxAvailable = Boolean(item.hostEffects?.fx);
        renderWelcome();
        hostEffects.querySelector('p').hidden = effectFiles.every(button => !button.disabled);
        if (!item.hostInput && !item.demo && !readInputs) {
          readInputs = true;
          void call('getInputs');
        }
        break;
      case 'updateCheck':
        checkUpdates.disabled = Boolean(item.checking || item.downloading);
        checkUpdates.setAttribute('aria-busy', String(Boolean(item.checking)));
        autoUpdateRow.hidden = !item.installed;
        autoUpdates.checked = Boolean(item.auto);
        installUpdate.hidden = !item.canInstall;
        installUpdate.disabled = Boolean(item.checking || item.downloading);
        installUpdate.setAttribute('aria-busy', String(Boolean(item.downloading)));
        installUpdate.dataset.i18n = item.downloading ? 'downloadingUpdate' : 'installUpdate';
        installUpdate.textContent = t(installUpdate.dataset.i18n, item.downloading ? '下载中…' : '安装新版');
        latestUpdate = item.latest;
        showUpdateLink();
        break;
      case 'spout':
        spoutOn = Boolean(item.enabled);
        spoutEnabled.checked = spoutOn;
        spoutEnabled.disabled = false;
        spoutSender.textContent = item.name || '—';
        spoutError.hidden = !item.failed;
        break;
      case 'spoutSize':
        spoutWidth.value = item.width;
        spoutHeight.value = item.height;
        applySpoutSize.disabled = false;
        break;
      case 'language':
        applyLanguage(typeof payload === 'string' ? { lang: payload } : item);
        break;
      case 'inputs':
        inputDevices.update(item);
        welcomeInputs = item;
        renderWelcome();
        break;
      case 'welcome': {
        const wasActive = welcomeState.active;
        welcomeState = item;
        renderWelcome();
        if (wasActive && !item.active) {
          navigation.querySelector('[data-page="general"]').click();
          panel.scrollTop = 0;
          title.focus();
        } else if (!wasActive && item.active) {
          panel.scrollTop = 0;
          welcome.querySelector('h1').focus();
        }
        break;
      }
      case 'settingsPage':
        if (item.page === 'general') navigation.querySelector('[data-page="general"]').click();
        break;
      case 'translationModules':
        if (Array.isArray(payload)) {
          for (const info of payload) {
            const module = translationModules.get(info.id);
            if (!module) continue;
            module.info = info;
            renderModule(module);
          }
          downloads.hidden = ![...translationModules.values()].some(module => !module.download.hidden);
        }
        break;
    }
  };
}
