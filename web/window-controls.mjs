const windowAppearanceKey = 'nowsub.local.window-appearance.v1';
export const captionTextStyleKey = 'nowsub.local.text-style.v1';
function windowRead(key, fallback) { try { return JSON.parse(localStorage.getItem(key)) || fallback; } catch { return fallback; } }
function windowAppearance() {
  const s = windowRead(windowAppearanceKey, {});
  const percent = v => Number.isFinite(v) ? Math.max(0, Math.min(100, v)) : 100;
  return { backgroundOpacity: percent(s.backgroundOpacity), textOpacity: percent(s.textOpacity) };
}
export function parseCaptionColor(input) {
  const text = String(input).trim();
  const hex = text.match(/^#?([0-9a-f]{6}|[0-9a-f]{3})$/iu);
  if (hex) return '#' + (hex[1].length === 3 ? [...hex[1]].map(c => c+c).join('') : hex[1]).toLowerCase();
  const rgb = text.match(/^(?:rgb\(\s*)?(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*\))?$/iu);
  if (!rgb || /^rgb/iu.test(text) !== /\)$/u.test(text)) return null;
  const values = rgb.slice(1).map(Number);
  return values.every(v => v <= 255) ? '#' + values.map(v => v.toString(16).padStart(2,'0')).join('') : null;
}
export function captionTextStyle(style) {
  const s=windowRead(captionTextStyleKey,{}),out={...style};
  for(const key of ['textColor','outlineColor']){const color=parseCaptionColor(s[key]??'');if(color)out[key]=color}
  if(Number.isFinite(s.outline))out.outline=Math.max(0,Math.min(24,s.outline));
  return out;
}
export function saveCaptionTextStyle(key,value) {
  const s=windowRead(captionTextStyleKey,{});s[key]=value;
  localStorage.setItem(captionTextStyleKey,JSON.stringify(s));
}
export function mountWindowControls(host) {
  const pane = document.querySelector('#page-captions');
  document.querySelector('#window-opacity').closest('label').hidden = true;
  const sliders = pane.querySelector('.window-options .sliders');
  sliders.insertAdjacentHTML('beforeend', `
    <label class="range-row"><span>底色不透明度</span><input id="background-opacity" type="range" min="0" max="100" step="1" value="100" data-unit="%"><output for="background-opacity"></output></label>
    <label class="range-row"><span>文字不透明度</span><input id="text-opacity" type="range" min="0" max="100" step="1" value="100" data-unit="%"><output for="text-opacity"></output></label>
  `);
  const bg = document.querySelector('#background-opacity'), text = document.querySelector('#text-opacity');
  const updateAppearance = () => {
    const s = windowAppearance();
    for (const [range, value] of [[bg,s.backgroundOpacity],[text,s.textOpacity]]) {
      range.value = String(value); range.parentElement.querySelector('output').value = value + '%';
      const number = document.getElementById(range.id + '-number');
      if (number && document.activeElement !== number) number.value = range.value;
    }
  };
  const saveAppearance = () => {
    localStorage.setItem(windowAppearanceKey, JSON.stringify({ backgroundOpacity: bg.valueAsNumber, textOpacity: text.valueAsNumber }));
    updateAppearance();
  };
  bg.addEventListener('input',saveAppearance);text.addEventListener('input',saveAppearance);updateAppearance();
  window.addEventListener('storage',e=>{if(e.key===windowAppearanceKey)updateAppearance()});
  const section = document.createElement('section');
  section.style.marginTop = '20px';
  section.innerHTML = `<h2>窗体位置与尺寸</h2>
    <form id="caption-geometry-form">
      <label class="setting-row setting-pair"><span>显示器</span><select id="caption-monitor"></select></label>
      <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:10px">
        <label style="display:grid;gap:4px"><span>左侧位置 X（px）</span><input id="caption-window-x" type="number" min="-32768" max="32768" step="1" required></label>
        <label style="display:grid;gap:4px"><span>顶部位置 Y（px）</span><input id="caption-window-y" type="number" min="-32768" max="32768" step="1" required></label>
        <label style="display:grid;gap:4px"><span>窗体宽度（px）</span><input id="caption-window-width" type="number" min="1" max="32768" step="1" required></label>
        <label style="display:grid;gap:4px"><span>窗体高度（px）</span><input id="caption-window-height" type="number" min="1" max="32768" step="1" required></label>
      </div>
      <p style="color:var(--muted);font-size:12px">位置相对于所选显示器左上角；尺寸为实际窗体的物理像素。</p>
      <div style="display:flex;gap:8px"><button type="submit" id="apply-caption-geometry">应用位置与尺寸</button><button type="button" id="refresh-caption-geometry">读取当前窗体</button></div>
      <p id="caption-geometry-status" role="status" style="color:var(--muted);font-size:12px"></p>
    </form>`;
  pane.querySelector('.component-controls').append(section);
  const form = section.querySelector('form'), monitor = section.querySelector('select'), status = section.querySelector('[role="status"]');
  const fields = ['x','y','width','height'].map(id=>section.querySelector('#caption-window-'+id));
  let dirty = false, waiting = false, lastData;
  for (const input of [monitor,...fields]) input.addEventListener('input',()=>{dirty=true});
  const receiveGeometry = (d, applied = false) => {
    lastData=d;
    const selected=dirty?monitor.value:String(d.monitor);
    const options=d.monitors.map(m=>({value:String(m.id),label:`显示器 ${m.id+1}${m.primary?'（主显示器）':''} · ${m.width}×${m.height}`}));
    if(JSON.stringify(options)!==monitor.dataset.options){monitor.replaceChildren(...options.map(m=>new Option(m.label,m.value)));monitor.dataset.options=JSON.stringify(options)}
    monitor.value=selected;
    if(applied)dirty=false;
    if(!dirty){monitor.value=String(d.monitor);fields.forEach((input,i)=>{input.value=String(d[['x','y','width','height'][i]])})}
    status.textContent=`实际窗体：X ${d.x}，Y ${d.y}，${d.width}×${d.height} px`;
  };
  const request = async value => {
    waiting = true;
    try {
      const result = value ? await host.setWindowGeometry(value) : await host.getWindowGeometry();
      receiveGeometry(result,Boolean(value));
    } catch(error) { status.textContent=error.message||'窗体设置未成功。'; }
    finally { waiting=false; }
  };
  host.subscribe(message=>{if(message?.type==='windowGeometry')receiveGeometry(message.data)});
  form.addEventListener('submit',e=>{
    e.preventDefault();if(!form.reportValidity())return;
    status.textContent='正在应用…';
    const value={monitor:Number(monitor.value)};
    fields.forEach((input,i)=>{value[['x','y','width','height'][i]]=input.valueAsNumber});
    value.device=lastData?.monitors.find(item=>item.id===value.monitor)?.device||'';
    void request(value);
  });
  section.querySelector('#refresh-caption-geometry').addEventListener('click',()=>{dirty=false;void request()});
  queueMicrotask(()=>void request());
  setInterval(()=>{if(!pane.hidden&&!document.hidden&&!dirty&&!waiting)void request()},1000);
}
export function mountCaptionWindowControls(host, caption) {
  const layer = document.createElement('div');
  layer.id='caption-text-layer';layer.style.cssText='position:absolute;inset:0;pointer-events:none';
  caption.prepend(layer);
  const moveText = () => {
    for(const node of caption.querySelectorAll('#raster,#composite,.web-skin'))if(node.parentElement!==layer)layer.append(node);
  };
  moveText();new MutationObserver(moveText).observe(caption,{childList:true});
  let background='transparent';
  let smartProfile=null;
  const applyAppearance = () => {
    const state=smartProfile?smartProfile.window:windowAppearance();
    const colors={green:'0,255,0',blue:'0,0,255',black:'0,0,0'};
    const color=smartProfile?smartProfile.window.background:background;
    caption.style.backgroundColor=colors[color]?`rgba(${colors[color]},${state.backgroundOpacity/100})`:'transparent';
    layer.style.opacity=String(state.textOpacity/100);
  };
  const receive = message => {
    if(message?.type==='smartLaunch'){
      smartProfile=message.active?message.data:null;
      applyAppearance();
    }
    if(message?.type==='window'){
      background=message.data.background||'transparent';
      if(message.data.opacity!==100){
        if(!localStorage.getItem(windowAppearanceKey))localStorage.setItem(windowAppearanceKey,JSON.stringify({backgroundOpacity:message.data.opacity,textOpacity:message.data.opacity}));
        void host.setWindow({opacity:100});
      }
      applyAppearance();
    }
  };
  host.subscribe(receive);
  window.addEventListener('storage',e=>{if(e.key===windowAppearanceKey)applyAppearance()});applyAppearance();
  queueMicrotask(()=>{
    void host.getState().then(items=>items.filter(x=>['window','smartLaunch'].includes(x.type)).forEach(receive));
  });
}
