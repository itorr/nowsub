export const uiAppearanceKey = 'nowsub.ui-appearance.v1';
const lightBase = {card:'#ffffff','on-accent':'#ffffff','preview-text':'#f5f7f6'};
export const uiPalettes = {
  mint: {
    light:{...lightBase,page:'#f3f7f5',rail:'#e9f0ec',raised:'#e5ede8',edge:'#d0dcd5','control-edge':'#71837a',text:'#1c2c24',muted:'#53665b',mint:'#126b5a',selected:'#dceee6','preview-surface':'#202725'},
    dark:{page:'#18211d',rail:'#1e2923',card:'#26332c',raised:'#304036',edge:'#485c50','control-edge':'#899f91',text:'#edf5f0',muted:'#b2c5b9',mint:'#8cdec6',selected:'#294d3e','on-accent':'#143528','preview-surface':'#202725','preview-text':'#f5f7f6'},
  },
  ocean: {
    light:{...lightBase,page:'#f3f6fb',rail:'#e8eef7',raised:'#e2eaf5',edge:'#ccd8e7','control-edge':'#73859c',text:'#1c2b40',muted:'#526780',mint:'#215eaa',selected:'#dce9fa','preview-surface':'#1d2939'},
    dark:{page:'#18212d',rail:'#1e2938',card:'#263346',raised:'#30415a',edge:'#475d7a','control-edge':'#8b9fb8',text:'#eff5fe',muted:'#b0c2db',mint:'#9bc7ff',selected:'#28496c','on-accent':'#16304f','preview-surface':'#1d2939','preview-text':'#f1f6fd'},
  },
  iris: {
    light:{...lightBase,page:'#f7f4fb',rail:'#eee8f5',raised:'#eae3f4',edge:'#dad0e8','control-edge':'#8a799e',text:'#30213e',muted:'#705a82',mint:'#76509c',selected:'#eadff7','preview-surface':'#2c2335'},
    dark:{page:'#231c2b',rail:'#2b2335',card:'#362d42',raised:'#433751',edge:'#62506f','control-edge':'#a390b4',text:'#f7f0fe',muted:'#cab7db',mint:'#d5b1f3',selected:'#513b65','on-accent':'#382048','preview-surface':'#2c2335','preview-text':'#f7f0fe'},
  },
  amber: {
    light:{...lightBase,page:'#fbf6ef',rail:'#f2eade',raised:'#efe4d5',edge:'#e0d1bc','control-edge':'#96816b',text:'#38291e',muted:'#796149',mint:'#995215',selected:'#f3e0c9','preview-surface':'#30261e'},
    dark:{page:'#261f18',rail:'#30271e',card:'#3b3025',raised:'#493b2e',edge:'#6a5542','control-edge':'#b19a80',text:'#fbf2e8',muted:'#d2bca4',mint:'#efbc7a',selected:'#624626','on-accent':'#3b270f','preview-surface':'#30261e','preview-text':'#fbf2e8'},
  },
};

export function normalizeUiAppearance(value) {
  return {palette:Object.hasOwn(uiPalettes,value?.palette)?value.palette:'mint',
    mode:['system','light','dark'].includes(value?.mode)?value.mode:'system'};
}
export function readUiAppearance(storage) {
  try{return normalizeUiAppearance(JSON.parse(storage.getItem(uiAppearanceKey)));}
  catch{return normalizeUiAppearance(null);}
}
export function applyUiAppearance(value, doc=document) {
  const preferences=normalizeUiAppearance(value);
  const media=query=>doc.defaultView?.matchMedia?.(query)?.matches||false;
  const resolved=preferences.mode==='system'?(media('(prefers-color-scheme: dark)')?'dark':'light'):preferences.mode;
  const colors={...uiPalettes[preferences.palette][resolved]};
  colors.focus=colors.mint;colors['switch-on']=colors.mint;
  if(media('(prefers-contrast: more)')){colors.muted=colors.text;colors.edge=colors['control-edge'];}
  for(const [key,color]of Object.entries(colors)) {
    if(media('(forced-colors: active)'))doc.body.style.removeProperty('--'+key);
    else doc.body.style.setProperty('--'+key,color);
  }
  doc.body.style.colorScheme=resolved;
  doc.body.dataset.uiPalette=preferences.palette;
  doc.body.dataset.uiMode=preferences.mode;
  doc.body.dataset.uiResolved=resolved;
  return resolved;
}

export function mountUiAppearance(doc=document) {
  const page=doc.querySelector('#page-about');
  if(!page||page.querySelector('#ui-appearance'))return;
  const card=doc.createElement('section');card.id='ui-appearance';card.className='about-card';
  card.setAttribute('aria-labelledby','ui-appearance-title');
  const names={mint:['appearanceMint','薄荷青'],ocean:['appearanceOcean','海盐蓝'],iris:['appearanceIris','鸢尾紫'],amber:['appearanceAmber','琥珀橙']};
  card.innerHTML=`<h2 id="ui-appearance-title" data-i18n="appearanceTitle">界面外观</h2>
    <fieldset class="appearance-palette-group"><legend data-i18n="appearancePalette">配色方案</legend><div class="appearance-palettes">
    ${Object.entries(names).map(([id,[key,name]])=>`<label><input type="radio" name="ui-palette" value="${id}"><span class="appearance-choice"><span class="appearance-swatches" aria-hidden="true"><i style="background:${uiPalettes[id].light.mint}"></i><i style="background:${uiPalettes[id].light.selected}"></i><i style="background:${uiPalettes[id].dark.card}"></i></span><span data-i18n="${key}">${name}</span></span></label>`).join('')}
    </div></fieldset>
    <fieldset class="appearance-mode-group"><legend data-i18n="appearanceMode">显示模式</legend><div class="languages">
    ${[['system','appearanceSystem','跟随系统'],['light','appearanceLight','明亮'],['dark','appearanceDark','暗色']].map(([id,key,name])=>`<label><input type="radio" name="ui-mode" value="${id}"><span data-i18n="${key}">${name}</span></label>`).join('')}
    </div></fieldset><p class="settings-help" data-i18n="appearanceHint">立即应用并自动保存，仅改变软件界面，不改变字幕样式。</p><p id="ui-appearance-status" role="status" hidden></p>`;
  page.append(card);
  let preferences;
  const refresh=()=>{
    let storage;try{storage=doc.defaultView.localStorage;}catch{}
    preferences=readUiAppearance(storage);applyUiAppearance(preferences,doc);
    for(const input of card.querySelectorAll('input'))input.checked=input.value===preferences[input.name==='ui-palette'?'palette':'mode'];
  };
  card.addEventListener('change',event=>{
    const input=event.target;
    if(!input.matches('input[name="ui-palette"],input[name="ui-mode"]')||!input.checked)return;
    preferences={...preferences,[input.name==='ui-palette'?'palette':'mode']:input.value};
    applyUiAppearance(preferences,doc);
    const status=card.querySelector('[role="status"]');
    try{doc.defaultView.localStorage.setItem(uiAppearanceKey,JSON.stringify(preferences));status.hidden=true;}
    catch{status.hidden=false;status.textContent='当前配色已应用，但无法保存；请检查应用存储权限。';}
  });
  for(const query of ['(prefers-color-scheme: dark)','(prefers-contrast: more)','(forced-colors: active)'])
    doc.defaultView.matchMedia?.(query)?.addEventListener?.('change',()=>applyUiAppearance(preferences,doc));
  doc.defaultView.addEventListener('storage',event=>{if(event.key===uiAppearanceKey||event.key===null)refresh();});
  refresh();
}
