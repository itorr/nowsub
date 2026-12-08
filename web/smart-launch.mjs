import {defaultStyle} from './protocol.mjs';
import {parseCaptionColor} from './window-controls.mjs';

export function effectiveSmartStyle(profile) {
  return {...defaultStyle, ...profile.style, fontFile: null};
}

export function mountSmartLaunch(host) {
  const button = document.createElement('button');
  button.type='button'; button.dataset.page='smart'; button.dataset.title='智能启动';
  button.setAttribute('aria-controls','page-smart');
  button.innerHTML='<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m13 2-9 12h7l-1 8 10-13h-7l1-7Z"/></svg><span data-i18n="smartLaunch">智能启动</span>';
  document.querySelector('[data-page="api"]').after(button);
  const page=document.createElement('section');
  page.className='component-page'; page.id='page-smart'; page.hidden=true;
  page.innerHTML=`<div class="smart-rule-toolbar"><div id="smart-rule-tabs" role="tablist" aria-label="智能启动规则"></div><button id="smart-add-rule" type="button" aria-label="添加新规则" title="添加新规则">＋</button></div>
    <section class="settings-group window-options smart-activation">
      <label class="setting-row setting-switch"><span>启用当前方案</span><input id="smart-enabled" type="checkbox" role="switch"><span class="switch-track" aria-hidden="true"></span></label>
      <label class="setting-row setting-pair"><span>退出延迟</span><span class="smart-delay-value"><input id="smart-exit-delay" type="number" min="-1" max="86400" step="0.1" value="0" aria-label="退出延迟" aria-describedby="smart-delay-help"><small>秒</small></span></label>
      <p class="settings-help" id="smart-delay-help">失焦后继续匹配，命中新方案立即切换。填 -1 则保留当前方案直到新的匹配；填 0 则在没有匹配时立即退出。</p>
    </section>
    <section class="layout-card smart-rule-editor"><h2>匹配条件</h2><label for="smart-rule-text">规则文本（JSON）</label>
    <textarea id="smart-rule-text" rows="8" spellcheck="false" aria-describedby="smart-rule-description"></textarea>
    <button id="smart-apply-rule" type="button" class="primary">应用规则</button><p id="smart-rule-description" role="status"></p>
    <details><summary>规则格式与匹配顺序</summary><p>已开启方案按页签从左到右匹配；聚焦本设置页时，预览当前已开启方案。“程序”填写进程文件名（例如 msedge.exe）；“满足任一”包含多个条件组，任意组满足即可。每组填写“网址匹配任一”或“标题包含全部”，内容均为字符串数组。网址忽略查询参数、片段和末尾斜杠；标题匹配不区分大小写。网址读取目前支持 Edge。手动关闭立即退出。</p></details></section>
    <p id="smart-status" role="status">正在读取配置…</p><div class="smart-geometry"></div>
    <section class="layout-card"><h2>窗体外观</h2><div class="sliders smart-appearance">
    <div class="smart-backdrop"></div>
    ${['text','background'].map(key=>`<label class="range-row" style="--range-value-width:12ch"><span>${key==='text'?'文字':'底色'}不透明度</span><input id="smart-${key}-opacity" type="range" min="0" max="100" step="1"><span style="grid-area:1/3;display:flex;align-items:center;gap:4px;min-width:0"><input id="smart-${key}-opacity-number" type="number" min="0" max="100" step="1" aria-label="${key==='text'?'文字':'底色'}不透明度" style="width:100%;min-width:0;box-sizing:border-box;text-align:right"><small>%</small></span></label>`).join('')}
    </div></section><div class="sliders layout-card-list smart-layout"></div>`;
  document.querySelector('#page-api').after(page);
  const backdrop=document.querySelector('#page-captions .backdrops').cloneNode(true);
  backdrop.setAttribute('aria-labelledby','smart-background-label');
  backdrop.querySelector('[id]').id='smart-background-label';
  for(const node of backdrop.querySelectorAll('[data-i18n]'))node.removeAttribute('data-i18n');
  for(const input of backdrop.querySelectorAll('input,select')){
    input.removeAttribute('data-window');
    if(input.type==='radio'){input.name='smart-window-background';input.id='smart-background-'+input.value;}
    else {input.id='smart-background';input.setAttribute('aria-labelledby','smart-background-label');}
  }
  page.querySelector('.smart-backdrop').replaceWith(backdrop);
  const reportPage=()=>void host.setSmartSettingsPage(!page.hidden).catch(()=>{});
  new MutationObserver(reportPage).observe(page,{attributes:true,attributeFilter:['hidden']});
  reportPage();
  let config, profile, timer, active=false, activeId=null, saving=Promise.resolve(), revision=0, pending=0;
  const drafts=new Map(), ruleFeedback=new Map(), geometryDrafts=new Map();
  const tabs=page.querySelector('#smart-rule-tabs'), add=page.querySelector('#smart-add-rule');
  const delay=page.querySelector('#smart-exit-delay'), ruleText=page.querySelector('#smart-rule-text');
  const ruleDescription=page.querySelector('#smart-rule-description');
  function selectProfile(id){
    if(!config)return;
    if(geometryDirty)geometryDrafts.set(profile.id,{monitor:monitor.value,values:fields.map(key=>page.querySelector('#smart-caption-window-'+key).value)});
    config.selected=id;profile=config.profiles.find(p=>p.id===id);geometryDirty=false;
    render();save();
  }
  function renderTabs(){
    if(!config)return;
    const focusedId=tabs.contains(document.activeElement)?document.activeElement.dataset.profileId:null;
    tabs.replaceChildren(...config.profiles.map(p=>{
      const tab=document.createElement('button');tab.type='button';tab.textContent=p.name;
      tab.dataset.profileId=p.id;
      tab.setAttribute('role','tab');tab.setAttribute('aria-selected',String(p.id===config.selected));
      tab.tabIndex=p.id===config.selected?0:-1;
      const indicator=document.createElement('span');indicator.className='smart-rule-indicator';indicator.textContent=p.enabled?'已启用':'已关闭';tab.append(indicator);
      tab.addEventListener('click',()=>selectProfile(p.id));return tab;
    }));
    if(focusedId)[...tabs.children].find(tab=>tab.dataset.profileId===focusedId)?.focus();
    add.disabled=config.profiles.length>=32;
  }
  add.addEventListener('click',()=>{
    if(!profile||config.profiles.length>=32)return;
    const next=structuredClone(profile);next.id=crypto.randomUUID();next.name=`规则 ${config.profiles.length+1}`;
    next.enabled=false;next.exitDelay=0;config.profiles.push(next);selectProfile(next.id);
  });
  delay.addEventListener('input',()=>{
    delay.setCustomValidity('');
    if(!profile||!delay.value.trim()||!delay.validity.valid)return;
    if(delay.valueAsNumber < 0 && delay.valueAsNumber !== -1){delay.setCustomValidity('退出延迟必须为 -1 或 0–86400 秒');return;}
    profile.exitDelay=delay.valueAsNumber;save();
  });
  delay.addEventListener('change',()=>{if(profile){delay.value=profile.exitDelay;delay.setCustomValidity('');}});
  ruleText.addEventListener('input',()=>{if(profile){drafts.set(profile.id,ruleText.value);ruleFeedback.delete(profile.id);ruleText.removeAttribute('aria-invalid');ruleDescription.textContent='尚未应用，当前仍使用上一次有效规则。';}});
  page.querySelector('#smart-apply-rule').addEventListener('click',async()=>{
    if(!profile)return;
    const id=profile.id,text=ruleText.value;
    const button=page.querySelector('#smart-apply-rule');button.disabled=true;
    try{
      const result=await host.validateSmartRule(text);
      const message=result.valid?result.description:result.error;
      ruleFeedback.set(id,message);
      if(result.valid){config.profiles.find(p=>p.id===id).ruleText=text;if(drafts.get(id)===text)drafts.delete(id);save();}
      if(profile.id===id&&ruleText.value===text){ruleDescription.textContent=message;ruleText.setAttribute('aria-invalid',String(!result.valid));}
    }catch(error){ruleDescription.textContent=error.message;}
    finally{button.disabled=false;}
  });
  const status=page.querySelector('#smart-status');
  const enabled=page.querySelector('#smart-enabled');
  const bindings=[];
  const mappings={
    'caption-row-count':['mode'], 'caption-row-gap':['layout','gap'],
    'caption-previous-size':['layout','previousSize'], 'caption-current-size':['layout','currentSize'],
    'caption-history-position':['layout','historyPosition'], 'caption-current-position':['layout','currentPosition'],
    'caption-history-offset-px':['layout','historyOffsetPx'], 'caption-current-offset-px':['layout','currentOffsetPx'],
    'font-override':['style','font'], 'caption-text-color':['style','textColor'], 'text-color':['style','textColor'],
    'caption-outline-color':['style','outlineColor'], 'outline-color':['style','outlineColor'], 'caption-outline-width':['style','outline'],
    'letter-spacing':['style','letterSpacing'], 'line-height':['style','lineHeight'], 'hold':['style','hold'],
    'smart-background':['window','background'], 'smart-text-opacity':['window','textOpacity'],
    'smart-background-opacity':['window','backgroundOpacity'],
  };
  const statusText=()=>{
    if(!profile){status.textContent='正在读取配置…';return;}
    const current=config.profiles.find(p=>p.id===activeId);
    status.textContent=current?`正在显示：${current.name}${current.id!==profile.id?'（其他规则）':''}`:
      profile.enabled?'等待匹配焦点':'当前规则已关闭';
  };
  function save() {
    clearTimeout(timer);
    const version=++revision;
    timer=setTimeout(()=>{
      timer=0;const value=structuredClone(config);pending++;
      saving=saving.catch(()=>{}).then(()=>host.setSmartLaunch(value))
        .catch(error=>{status.textContent=error.message;}).finally(()=>{pending--;if(version===revision)statusText();});
    },150);
  }
  for(const card of document.querySelectorAll('#page-layout .layout-card')) {
    const clone=card.cloneNode(true);
    for(const node of clone.querySelectorAll('*')) {
      if(node.id){node.dataset.originalId=node.id;node.id='smart-'+node.id;}
      if(node.hasAttribute('for'))node.setAttribute('for','smart-'+node.getAttribute('for'));
      if(node.name)node.name='smart-'+node.name;
      for(const name of [...node.attributes].map(a=>a.name))if(name.startsWith('data-i18n')||['data-style','data-window'].includes(name))node.removeAttribute(name);
    }
    page.querySelector('.smart-layout').append(clone);
  }
  function bind(input, path) {
    if(!path)return;
    const id=input.dataset.originalId||input.id;
    const number=page.querySelector(`#smart-${id}-number`)||page.querySelector(`#${input.id}-number`);
    bindings.push({input,number,path});
    const apply=()=>{
      if(!profile)return;
      if(input.type==='radio'&&!input.checked)return;
      let value=['range','number'].includes(input.type)?input.valueAsNumber:input.value;
      if(input.type==='number'&&(!input.value.trim()||!input.validity.valid))return;
      if(path[0]==='style'&&['textColor','outlineColor'].includes(path[1])) {
        value=parseCaptionColor(value);input.setCustomValidity(value?'':'请输入有效 HEX 或 RGB 颜色');if(!value)return;
      }
      if(path[0]==='mode'){profile.layout.rows=value==='single'?1:2;if(value!=='single')profile.layout.order=value;}
      else profile[path[0]][path[1]]=value;
      if(number)number.value=input.value;
      save();
    };
    input.addEventListener(input.type==='radio'||input.tagName==='SELECT'?'change':'input',apply);
    if(input.type==='number')input.addEventListener('change',()=>{if(!input.value.trim()||!input.validity.valid)input.value=profile?.[path[0]]?.[path[1]]??0;});
    if(number) {
      number.disabled=false;
      number.addEventListener('input',()=>{if(!number.value.trim()||!number.validity.valid)return;input.value=number.value;apply()});
      number.addEventListener('change',()=>{number.value=input.value});
    }
  }
  for(const input of page.querySelectorAll('input,select')) {
    const id=input.dataset.originalId||input.id;
    let path=mappings[id];
    if(input.type==='radio')path=input.name==='smart-window-background'?['window','background']:['layout',input.name.includes('history')?'historyAlign':'currentAlign'];
    bind(input,path);
  }
  for(const reset of page.querySelectorAll('[data-reset-style-color]'))reset.addEventListener('click',()=>{if(profile){profile.style[reset.dataset.resetStyleColor]=defaultStyle[reset.dataset.resetStyleColor];render();save();}});
  const font=page.querySelector('#smart-font-override');
  void host.getFonts().then(fonts=>{
    font.replaceChildren(new Option('默认字体',''),...fonts.map(name=>new Option(name,name)));
    font.disabled=false;render();
  }).catch(error=>{status.textContent=error.message});
  const geometrySource=document.querySelector('#caption-geometry-form').parentElement.cloneNode(true);
  geometrySource.classList.add('layout-card');

  for(const node of geometrySource.querySelectorAll('[id]'))node.id='smart-'+node.id;
  page.querySelector('.smart-geometry').append(geometrySource);
  const geometryForm=geometrySource.querySelector('form');
  const monitor=geometrySource.querySelector('select');
  const geometryStatus=geometrySource.querySelector('[role="status"]');
  let monitors=[], geometryDirty=false;
  geometryForm.addEventListener('input',()=>{geometryDirty=true});
  const fields=['x','y','width','height'];
  function renderGeometry(){
    if(!profile||geometryDirty)return;
    const draft=geometryDrafts.get(profile.id);
    if(draft){monitor.value=draft.monitor;fields.forEach((key,i)=>page.querySelector('#smart-caption-window-'+key).value=draft.values[i]);geometryDirty=true;geometryStatus.textContent='位置与尺寸尚未应用';return;}
    monitor.value=String(profile.geometry.monitor);
    for(const key of fields)page.querySelector('#smart-caption-window-'+key).value=profile.geometry[key];
    geometryStatus.textContent=`智能字幕配置：X ${profile.geometry.x}，Y ${profile.geometry.y}，${profile.geometry.width}×${profile.geometry.height} px`;
  }
  function render(){
    if(!profile)return;
    enabled.checked=profile.enabled;
    renderTabs();
    if(document.activeElement!==delay)delay.value=profile.exitDelay;
    if(document.activeElement!==ruleText)ruleText.value=drafts.get(profile.id)??profile.ruleText;
    ruleDescription.textContent=ruleFeedback.get(profile.id)||(drafts.has(profile.id)?'尚未应用，当前仍使用上一次有效规则。':'点击“应用规则”可校验并查看规则解读。');
    for(const {input,number,path} of bindings){
      let value=path[0]==='mode'?(profile.layout.rows===1?'single':profile.layout.order):profile[path[0]][path[1]];
      if(value===undefined&&path[0]==='layout'&&path[1].endsWith('OffsetPx'))value=0;
      if(value===undefined&&path[0]==='style')value=defaultStyle[path[1]]??'';
      if(document.activeElement===input||document.activeElement===number)continue;
      if(input.type==='radio')input.checked=input.value===value;
      else input.value=value??'';
      input.disabled=false;if(number){number.value=input.value;number.disabled=false;}
    }
    statusText();renderGeometry();
  }
  geometryForm.addEventListener('submit',event=>{
    event.preventDefault();if(!profile||!geometryForm.reportValidity())return;
    const geometry={monitor:Number(monitor.value)};
    for(const key of fields)geometry[key]=page.querySelector('#smart-caption-window-'+key).valueAsNumber;
    geometry.device=monitors.find(m=>m.id===geometry.monitor)?.device||'';
    profile.geometry=geometry;geometryDrafts.delete(profile.id);geometryDirty=false;renderGeometry();save();
  });
  geometrySource.querySelector('button[type="button"]').addEventListener('click',async()=>{
    try{const geometry=await host.getWindowGeometry();profile.geometry=geometry;geometryDrafts.delete(profile.id);geometryDirty=false;renderGeometry();save();}
    catch(error){geometryStatus.textContent=error.message;}
  });
  void host.getWindowGeometry().then(data=>{
    monitors=data.monitors;monitor.replaceChildren(...monitors.map(m=>new Option(`显示器 ${m.id+1}${m.primary?'（主显示器）':''} · ${m.width}×${m.height}`,String(m.id))));renderGeometry();
  }).catch(error=>{geometryStatus.textContent=error.message});
  enabled.addEventListener('change',()=>{if(profile){profile.enabled=enabled.checked;save()}});
  function receive(message){
    if(message.type!=='smartLaunch'||!message.config)return;
    active=message.active===true;activeId=message.activeId;
    if(!config||(!timer&&!pending)){
      config=structuredClone(message.config);
      profile=config.profiles.find(p=>p.id===config.selected)||config.profiles[0];
    }
    render();
  }
  host.subscribe(receive);
  void host.getState().then(items=>items.forEach(receive));
  page.addEventListener('keydown',event=>{if(event.key==='Enter'&&event.target.type!=='submit')event.stopPropagation()});
}
