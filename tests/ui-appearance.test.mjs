import {test} from 'node:test';
import assert from 'node:assert/strict';
import {uiAppearanceKey,uiPalettes,normalizeUiAppearance,readUiAppearance,applyUiAppearance} from '../web/ui-appearance.mjs';

test('appearance preferences validate palette/mode and survive storage round trips',()=>{
 assert.deepEqual(normalizeUiAppearance({palette:'__proto__',mode:'unknown'}),{palette:'mint',mode:'system'});
 assert.deepEqual(readUiAppearance({getItem:()=>'{bad'}),{palette:'mint',mode:'system'});
 assert.deepEqual(readUiAppearance({getItem(){throw Error('unavailable');}}),{palette:'mint',mode:'system'});
 for(const palette of Object.keys(uiPalettes))for(const mode of ['system','light','dark']){
  const expected={palette,mode};
  assert.deepEqual(readUiAppearance({getItem:key=>{assert.equal(key,uiAppearanceKey);return JSON.stringify(expected);}}),expected);
 }
});

function luminance(hex){
 const channels=[1,3,5].map(i=>parseInt(hex.slice(i,i+2),16)/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);
 return channels.reduce((sum,v,i)=>sum+v*[.2126,.7152,.0722][i],0);
}
function contrast(a,b){const [lo,hi]=[luminance(a),luminance(b)].sort((a,b)=>a-b);return (hi+.05)/(lo+.05);}
test('all eight palettes keep body, secondary, selected and button text at AA contrast',()=>{
 for(const [palette,modes]of Object.entries(uiPalettes))for(const [mode,c]of Object.entries(modes)){
  for(const [ink,paper]of [['text','page'],['text','card'],['muted','page'],['muted','card'],['mint','selected'],['on-accent','mint']]){
   assert.ok(contrast(c[ink],c[paper])>=4.5,`${palette}/${mode} ${ink}/${paper}: ${contrast(c[ink],c[paper])}`);
  }
 }
});

test('explicit light/dark overrides system, system mode adapts, and accessibility takes precedence',()=>{
 const properties=new Map();let dark=true,forced=false,highContrast=false;
 const doc={body:{dataset:{},style:{setProperty:(k,v)=>properties.set(k,v),removeProperty:k=>properties.delete(k)}},
  defaultView:{matchMedia:q=>({matches:q.includes('color-scheme')?dark:q.includes('forced-colors')?forced:highContrast})}};
 assert.equal(applyUiAppearance({palette:'ocean',mode:'light'},doc),'light');
 assert.equal(properties.get('--page'),uiPalettes.ocean.light.page);
 assert.equal(applyUiAppearance({palette:'iris',mode:'system'},doc),'dark');
 dark=false;assert.equal(applyUiAppearance({palette:'iris',mode:'system'},doc),'light');
 assert.equal(applyUiAppearance({palette:'amber',mode:'dark'},doc),'dark');
 highContrast=true;applyUiAppearance({palette:'amber',mode:'light'},doc);
 assert.equal(properties.get('--muted'),properties.get('--text'));
 forced=true;applyUiAppearance({palette:'amber',mode:'light'},doc);
 assert.equal(properties.size,0);
});
