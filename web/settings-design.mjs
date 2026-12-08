import { defaultStyle } from './protocol.mjs';
import { mountUiAppearance } from './ui-appearance.mjs';

// Presentation only: configuration continues through the existing host bindings.
export function mountSettingsDesign(host) {
  mountUiAppearance();
  const nav = document.querySelector('.settings-nav');
  const descriptions = {
    general: ['designRecognitionHint', '选择声音来源，调整语言与断句，让字幕跟上说话的节奏。'],
    translation: ['designTranslationHint', '按需启用翻译方向。模型安装后可在本机使用。'],
    captions: ['designWindowHint', '设置字幕浮窗的显示方式、外观，以及在屏幕上的位置。'],
    layout: ['designLayoutHint', '分别调整历史句与当前句，保留上下文，也突出正在说的话。'],
    skins: ['designSkinsHint', '为字幕选择一种表达方式。排版与智能方案仍可独立设置。'],
    smart: ['designSmartHint', '让不同场景使用各自的字幕方案。每个方案均可独立启停。'],
    source: ['designSourceHint', '把字幕送到直播、录制或其他显示场景。'],
    api: ['designApiHint', '连接其他应用，使用 NowSub 的实时字幕。'],
    support: ['designSupportHint', '支持 NowSub 的持续开发。'],
    about: ['designAboutHint', '版本、更新与这款应用背后的开源项目。'],
  };
  const textNode = (tag, key, text, className) => {
    const node = document.createElement(tag);
    node.dataset.i18n = key;
    node.textContent = text;
    if (className) node.className = className;
    return node;
  };
  const groups = [
    ['designSoundGroup', '声音与语言', ['general', 'translation']],
    ['designCaptionGroup', '字幕与自动化', ['captions', 'layout', 'skins', 'smart']],
    ['designConnectionGroup', '连接', ['source', 'api']],
    ['designAppGroup', '应用', ['support', 'about']],
  ];
  for (const [key, label, pages] of groups) {
    nav.append(textNode('div', key, label, 'nav-section-label'));
    for (const page of pages) {
      const button = nav.querySelector(`[data-page="${page}"]`);
      if (button) nav.append(button);
    }
  }
  for (const [page, [key, description]] of Object.entries(descriptions)) {
    const section = document.querySelector(`#page-${page}`);
    section?.prepend(textNode('p', key, description, 'settings-page-description'));
    if (page === 'smart') continue;
    const button = nav.querySelector(`[data-page="${page}"]`);
    if (button) button.title = button.textContent.trim();
  }
  const inputGroup = document.createElement('section');
  inputGroup.className = 'settings-group';
  inputGroup.setAttribute('aria-labelledby', 'input-device-label');
  const inputRow = document.querySelector('#input-row');
  inputRow.before(inputGroup);
  inputGroup.append(inputRow, document.querySelector('#languages'));
  document.querySelector('#segmentation-settings').classList.add('settings-group');
  document.querySelector('#page-captions .window-options').classList.add('settings-group');
  document.querySelector('#caption-geometry-form').parentElement.classList.add('settings-group');

  for (const button of document.querySelectorAll('#apply-caption-geometry, #smart-apply-rule, #smart-caption-geometry-form button[type="submit"]')) button.classList.add('primary');
  for (const paragraph of document.querySelectorAll('#caption-geometry-form p, #smart-caption-geometry-form p')) {
    paragraph.removeAttribute('style');
    paragraph.classList.add('settings-help');
  }

  // Labels remain attached after controls are regrouped or cloned for smart profiles.
  for (const range of document.querySelectorAll('.settings input[type="range"]')) {
    if (!range.labels?.length) continue;
    const label = range.labels[0].querySelector('span');
    if (label) {
      if (!label.id) label.id = `${range.id}-label`;
      range.setAttribute('aria-labelledby', label.id);
    }
  }
  const smartTabs = document.querySelector('#smart-rule-tabs');
  smartTabs.addEventListener('keydown', event => {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    const tabs = [...smartTabs.querySelectorAll('[role="tab"]')];
    const index = tabs.indexOf(document.activeElement);
    if (index < 0) return;
    event.preventDefault();
    const next = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1
      : (index + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    tabs[next].click();
    smartTabs.querySelector('[aria-selected="true"]')?.focus();
  });

  function preview(page, prefix) {
    const figure = document.createElement('figure');
    figure.className = 'caption-preview';
    figure.setAttribute('aria-label', '字幕排版示意');
    figure.dataset.i18nLabel = 'designPreviewTitle';
    const caption = document.createElement('figcaption');
    caption.append(textNode('strong', 'designPreviewTitle', '字幕排版示意'), textNode('span', 'designPreviewSample', '示例文字'));
    const stage = document.createElement('div');
    stage.className = 'caption-preview-stage';
    const history = textNode('p', 'designPreviewHistory', '上一句，留住上下文。');
    history.dataset.previewRow = 'history';
    const current = textNode('p', 'designPreviewCurrent', '此刻，让每一句话清晰可见。');
    current.dataset.previewRow = 'current';
    stage.append(history, current);
    figure.append(caption, stage, textNode('p', 'designPreviewNote', '示意字号与对齐；实际位置、描边与皮肤效果以字幕浮窗为准。', 'caption-preview-note'));
    if (prefix) page.querySelector('.smart-geometry').before(figure);
    else page.querySelector('.layout-card-list').before(figure);
    const read = (id, fallback) => document.getElementById(prefix + id)?.value ?? fallback;
    const update = () => {
      const mode = read('caption-row-count', 'history-first');
      history.hidden = mode === 'single';
      stage.style.gap = `${Math.min(24, Number(read('caption-row-gap', 2)))}px`;
      for (const [node, role, size] of [[history, 'history', 'previous'], [current, 'current', 'current']]) {
        const align = document.querySelector(`input[name="${prefix}${role}-align"]:checked`)?.value || 'center';
        node.style.textAlign = align;
        node.style.fontSize = `${20 * Number(read(`caption-${size}-size`, 100)) / 100}px`;
        node.style.fontFamily = read('font-override', '') || 'inherit';
        node.style.transform = `translateX(calc(${Number(read(`caption-${role}-position`, 0))}% + ${Number(read(`caption-${role}-offset-px`, 0))}px))`;
        const color = read('caption-text-color', defaultStyle.textColor);
        if (CSS.supports('color', color)) node.style.color = color;
      }
      if (mode === 'current-first') stage.append(current, history);
      else stage.append(history, current);
    };
    page.addEventListener('input', update);
    page.addEventListener('change', update);
    page.addEventListener('click', () => queueMicrotask(update));
    // A tray toggle or a profile change can update values without a DOM input event.
    host.subscribe(message => {
      if (['smartLaunch', 'style', 'language'].includes(message?.type)) queueMicrotask(update);
    });
    update();
    return update;
  }
  const updateNormal = preview(document.querySelector('#page-layout'), '');
  const updateSmart = preview(document.querySelector('#page-smart'), 'smart-');
  nav.addEventListener('click', () => queueMicrotask(() => { updateNormal(); updateSmart(); }));
}
