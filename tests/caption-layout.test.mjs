import {test} from 'node:test';
import assert from 'node:assert/strict';
import {arrangeCaptionRows,readCaptionLayout,captionPosition,captionPixelOffset,captionHorizontalOffset} from '../web/protocol.mjs';

test('three display modes keep history and current roles without mutating source',()=>{
 const rows=['历史句','当前句'];
 assert.deepEqual(arrangeCaptionRows(rows,{rows:1}),['当前句']);
 assert.deepEqual(arrangeCaptionRows(rows,{rows:2,order:'history-first'}),['历史句','当前句']);
 assert.deepEqual(arrangeCaptionRows(rows,{rows:2,order:'current-first'}),['当前句','历史句']);
 assert.deepEqual(rows,['历史句','当前句']);
 assert.deepEqual(arrangeCaptionRows([],{rows:1}),[]);
});
test('legacy alignments migrate to anchors with zero offset',()=>{
 const previous=globalThis.localStorage;
 try {
  globalThis.localStorage={getItem:()=>JSON.stringify({rows:2,order:'current-first',historyAlign:'left',currentAlign:'right',previousSize:1,currentSize:80,gap:12})};
  assert.deepEqual(readCaptionLayout(),{anchorOffsetVersion:2,rows:2,order:'current-first',historyAlign:'left',historyPosition:0,currentAlign:'right',currentPosition:0,historyOffsetPx:0,currentOffsetPx:0,previousSize:1,currentSize:80,gap:12});
  globalThis.localStorage={getItem:()=>JSON.stringify({previousSize:-10,currentSize:999,historyAlign:'invalid'})};
  const value=readCaptionLayout();assert.equal(value.previousSize,1);assert.equal(value.currentSize,150);assert.equal(value.historyPosition,0);
  globalThis.localStorage={getItem:()=>'{bad json'};
  assert.equal(readCaptionLayout().currentPosition,0);
 }finally{globalThis.localStorage=previous}
});

test('pixel offsets are additive, signed, persistent and independent of window width',()=>{
 const previous=globalThis.localStorage;
 try{
  globalThis.localStorage={getItem:()=>JSON.stringify({anchorOffsetVersion:2,historyPosition:10,historyOffsetPx:-4,currentOffsetPx:9})};
  const layout=readCaptionLayout();
  assert.equal(layout.historyOffsetPx,-4);assert.equal(layout.currentOffsetPx,9);
  assert.equal(captionHorizontalOffset(1000,layout.historyPosition,layout.historyOffsetPx),96);
  assert.equal(captionHorizontalOffset(500,layout.historyPosition,layout.historyOffsetPx),46);
  assert.equal(captionHorizontalOffset(500,0,-1),-1);
  assert.equal(captionHorizontalOffset(500,0,1),1);
  assert.equal(captionPixelOffset(Infinity),0);assert.equal(captionPixelOffset('5'),0);
  assert.equal(captionPixelOffset(99999),32768);assert.equal(captionPixelOffset(-99999),-32768);
 }finally{globalThis.localStorage=previous}
});
test('anchor alignment and offset remain independent in the new format',()=>{
 const previous=globalThis.localStorage;
 try{
  globalThis.localStorage={getItem:()=>JSON.stringify({anchorOffsetVersion:2,historyAlign:'left',historyPosition:17,currentAlign:'right',currentPosition:-24})};
  const v=readCaptionLayout();assert.equal(v.historyAlign,'left');assert.equal(v.historyPosition,17);assert.equal(v.currentAlign,'right');assert.equal(v.currentPosition,-24);
  globalThis.localStorage={getItem:()=>JSON.stringify({anchorOffsetVersion:2,historyAlign:'left'})};assert.equal(readCaptionLayout().historyPosition,0);
 }finally{globalThis.localStorage=previous}
});
test('continuous positions clamp at both edges and override legacy alignment',()=>{
 assert.equal(captionPosition(-999,'right'),-100);
 assert.equal(captionPosition(999,'left'),100);
 assert.equal(captionPosition(-37,'right'),-37);
 assert.equal(captionPosition(0,'right'),0);
 assert.equal(captionPosition(undefined,'left'),-100);
});
