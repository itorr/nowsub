function captionText(text){return typeof text==='string'?text.trim().slice(0,4096):'';}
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


export function arrangeCaptionRows(lines, layout) {
  if (!lines.length) return [];
  if (layout.rows === 1) return lines.slice(-1);
  return layout.order === 'current-first' ? [...lines].reverse() : lines;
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

export function mountSmartAppearance(host,caption){
 const layer=document.createElement('div');layer.style.cssText='position:absolute;inset:0;pointer-events:none';caption.prepend(layer);
 const move=()=>{for(const node of caption.querySelectorAll('#raster,#composite,.web-skin'))if(node.parentElement!==layer)layer.append(node);};
 move();new MutationObserver(move).observe(caption,{childList:true});
 const receive=message=>{if(message.type!=='smartLaunch')return;const profile=message.active?message.data:null;
  const colors={green:'0,255,0',blue:'0,0,255',black:'0,0,0'};const color=colors[profile?.window.background];
  caption.style.backgroundColor=profile?(color?`rgba(${color},${profile.window.backgroundOpacity/100})`:'transparent'):'';
  layer.style.opacity=profile?String(profile.window.textOpacity/100):'';
 };
 host.subscribe(receive);void host.getState().then(items=>items.forEach(receive));
}

export const smartCss=`
#page-smart .layout-card{padding:16px;margin-bottom:14px;border:1px solid var(--edge);border-radius:8px;background:var(--card,var(--raised))}
#page-smart .layout-card h2{margin:0 0 14px;font-size:16px}
#page-smart .smart-layout{gap:14px}#page-smart .layout-card .sliders{gap:10px}
#page-smart .range-entry{min-width:0}#page-smart input[type=number]{min-width:0;box-sizing:border-box}
#page-smart [role=tablist] button[aria-selected=true]{outline:1px solid var(--mint)}
`;

function range(id,label,min,max,step,unit){
 return `<label class="range-row" style="--range-value-width:12ch"><span>${label}</span><input id="smart-${id}" type="range" min="${min}" max="${max}" step="${step}"><span class="range-entry" style="grid-area:1/3;display:flex;gap:4px;min-width:0"><input id="smart-${id}-number" type="number" min="${min}" max="${max}" step="${step}" aria-label="${label}" style="width:100%;min-width:0"><small>${unit}</small></span></label>`;
}
function align(name,label){
 return `<div class="setting-row setting-pair"><span>${label}</span><div class="languages">${[['left','左对齐'],['center','居中'],['right','右对齐']].map(([value,text])=>`<label><input type="radio" name="smart-${name}-align" value="${value}"><span>${text}</span></label>`).join('')}</div></div>`;
}
export function layoutCards(){
 return `<section class="layout-card"><h2>通用排版</h2><div class="sliders">
 <label class="setting-row setting-pair"><span>显示方式</span><select id="smart-caption-row-count"><option value="single">单行（当前句）</option><option value="history-first">上行历史句＋下行当前句</option><option value="current-first">上行当前句＋下行历史句</option></select></label>
 ${range('caption-row-gap','两行间距',0,100,1,'px')}
 <label class="setting-row setting-pair"><span>覆盖字体</span><select id="smart-font-override"><option value="">默认字体</option></select></label>
 ${[['caption-text-color','字体颜色','#FFFFFF'],['caption-outline-color','字体描边颜色','#000000']].map(([id,label,hint])=>`<label class="setting-row setting-pair"><span>${label}</span><input id="smart-${id}" type="text" placeholder="${hint} 或 rgb(255,255,255)" spellcheck="false" style="width:100%;min-width:0;box-sizing:border-box"></label>`).join('')}
 ${range('caption-outline-width','字体描边宽度',0,24,.1,'px')}${range('letter-spacing','字距',.8,1.5,.01,'×')}${range('line-height','行高',.8,2,.01,'×')}${range('hold','维持时间',.5,30,.1,'s')}
 </div></section>
 ${[['history','历史句','previous'],['current','当前句','current']].map(([key,label,size])=>`<section class="layout-card"><h2>${label}</h2><div class="sliders">${range(`caption-${size}-size`,`${label}字号`,1,150,1,'%')}${align(key,`${label}对齐`)}${range(`caption-${key}-position`,`${label}偏移`,-100,100,1,'%')}</div></section>`).join('')}`;
}
export function geometryForm(){
 return `<h2>窗体位置与尺寸</h2><form id="smart-caption-geometry-form">
 <label class="setting-row setting-pair"><span>显示器</span><select id="smart-caption-monitor"></select></label>
 <div style="display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:10px">
 ${[['x','左侧位置 X',-32768],['y','顶部位置 Y',-32768],['width','窗体宽度',1],['height','窗体高度',1]].map(([key,label,min])=>`<label style="display:grid;gap:4px"><span>${label}（px）</span><input id="smart-caption-window-${key}" type="number" min="${min}" max="32768" step="1" required style="width:100%;min-width:0;box-sizing:border-box"></label>`).join('')}
 </div><p>位置相对于所选显示器左上角；尺寸为实际窗体的物理像素。</p>
 <div style="display:flex;gap:8px"><button type="submit">应用位置与尺寸</button><button type="button">读取当前窗体</button></div><p role="status"></p></form>`;
}
