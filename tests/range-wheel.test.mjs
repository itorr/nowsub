import {test} from 'node:test';
import assert from 'node:assert/strict';
import {wheelValue,mountRangeWheel} from '../web/range-wheel.mjs';

test('wheel increments preserve precision and clamp without changing the drag step',()=>{
 assert.equal(wheelValue(1.15,1,.1,.8,1.5),1.25);
 assert.equal(wheelValue(1.18,-1,.01,.8,2),1.17);
 assert.equal(wheelValue(.6,-1,.1,.5,30),.5);
 assert.equal(wheelValue(149,1,1,1,150),150);
 assert.equal(wheelValue(150,1,1,1,150),150);
 assert.equal(wheelValue(0,-1,1,0,100),0);
 assert.equal(wheelValue(-1,1,1,-32768,32768),0);
 let n=1.1;for(let i=0;i<100;i++)n=wheelValue(n,1,.01,0,10);
 assert.equal(n,2.1);
});

class Slider extends EventTarget {
 constructor(id,value,min,max){super();Object.assign(this,{id,valueAsNumber:value,min:String(min),max:String(max),disabled:false});}
}
const wheel=(target,deltaY,flags={})=>{
 const event=new Event('wheel',{cancelable:true});
 Object.assign(event,{deltaY,...flags});target.dispatchEvent(event);return event;
};

test('normal and smart sliders apply the specified steps exactly once and emit input/change',()=>{
 for(const prefix of ['', 'smart-']){
  const cases=[['caption-row-gap',3,1,0,100],['caption-outline-width',6.2,1,0,24],
   ['letter-spacing',1.15,.1,.8,1.5],['line-height',1.18,.01,.8,2],['hold',4,.1,.5,30],
   ['caption-previous-size',80,1,1,150],['caption-current-size',100,1,1,150],
   ['segmentation-chars',14,1,0,120],['segmentation-silence',250,5,50,2500],
   ['segmentation-limit',30,1,1,60],['segmentation-overlap',100,5,0,500],
   ['recognition-interim',500,5,0,5000],['recognition-min-speech',200,5,0,2000],
   ['recognition-vad',.5,.01,.01,.99],['recognition-rms',.012,.001,0,.2],
   ['background-opacity',80,1,0,100],['text-opacity',90,1,0,100]];
  for(const [id,start,step,min,max]of cases){
   const slider=new Slider(prefix+id,start,min,max);let inputs=0,changes=0;
   slider.addEventListener('input',()=>inputs++);slider.addEventListener('change',()=>changes++);
   mountRangeWheel({querySelectorAll:()=>[slider]});
   assert.equal(wheel(slider,-120).defaultPrevented,true);
   assert.equal(slider.valueAsNumber,Number((start+step).toFixed(6)),prefix+id);
   assert.equal(inputs,1);assert.equal(changes,1);
   wheel(slider,120);assert.equal(slider.valueAsNumber,start);
   const count=inputs;
   assert.equal(wheel(slider,-120,{ctrlKey:true}).defaultPrevented,false);
   assert.equal(wheel(slider,-120,{metaKey:true}).defaultPrevented,false);
   slider.disabled=true;assert.equal(wheel(slider,-120).defaultPrevented,false);
   assert.equal(inputs,count);assert.equal(slider.valueAsNumber,start);
  }
 }
});

test('offset wheels change only signed pixels while percentage drag values remain intact',()=>{
 for(const prefix of ['', 'smart-'])for(const role of ['history','current']){
  const slider=new Slider(`${prefix}caption-${role}-position`,12,-100,100);
  const pixels=new Slider(`${prefix}caption-${role}-offset-px`,-2,-32768,32768);
  let inputs=0;pixels.addEventListener('input',()=>inputs++);
  mountRangeWheel({querySelectorAll:()=>[slider],querySelector:selector=>{
   assert.equal(selector,`#${pixels.id}`);return pixels;
  }});
  wheel(slider,-120);assert.equal(pixels.valueAsNumber,-1);assert.equal(slider.valueAsNumber,12);
  wheel(slider,120);assert.equal(pixels.valueAsNumber,-2);assert.equal(inputs,2);
  pixels.valueAsNumber=32768;wheel(slider,-120);assert.equal(pixels.valueAsNumber,32768);assert.equal(inputs,2);
 }
});

test('fine millisecond wheels restore the original pointer drag grid',()=>{
 for(const [id,step]of [['segmentation-silence',25],['segmentation-overlap',10],['recognition-interim',50],['recognition-min-speech',25]]){
  const slider=new Slider(id,250,0,2500);slider.step=String(step);
  mountRangeWheel({querySelectorAll:()=>[slider],querySelector:()=>null});
  wheel(slider,-120);assert.equal(slider.valueAsNumber,255);assert.equal(slider.step,'5');
  slider.dispatchEvent(new Event('pointerdown'));assert.equal(slider.step,String(step));
 }
});

test('interim wheels preserve the backend off-or-at-least-50ms constraint',()=>{
 const slider=new Slider('recognition-interim',0,0,5000);slider.step='50';
 mountRangeWheel({querySelectorAll:()=>[slider],querySelector:()=>null});
 wheel(slider,-120);assert.equal(slider.valueAsNumber,50);
 wheel(slider,-120);assert.equal(slider.valueAsNumber,55);
 wheel(slider,120);assert.equal(slider.valueAsNumber,50);
 wheel(slider,120);assert.equal(slider.valueAsNumber,0);
});
