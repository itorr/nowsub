import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createCaptionHistory } from '../web/protocol.mjs';

test('interim revisions and final results stay in the same current slot', () => {
  const h = createCaptionHistory();
  assert.deepEqual(h.accept({text:'第一'},false).lines,['','第一']);
  assert.deepEqual(h.accept({text:'第一句'},false).lines,['','第一句']);
  assert.deepEqual(h.accept({text:'第一句',t0:1},true).lines,['','第一句']);
  assert.deepEqual(h.accept({text:'第二'},false).lines,['第一句','第二']);
  assert.deepEqual(h.accept({text:'第二句',t0:2},true).lines,['第一句','第二句']);
  assert.deepEqual(h.accept({text:'第三句',t0:3},true).lines,['第二句','第三句']);
});
test('late translations update previous without replacing the current draft', () => {
  const h = createCaptionHistory();
  h.accept({text:'第一句',t0:1},true);
  h.accept({text:'第二句'},false);
  const result=h.accept({text:'第一句',t0:1,translation:{text:'First'}},true);
  assert.equal(result.changed,false);
  assert.deepEqual(result.lines,['第一句 ｜ First','第二句']);
  h.accept({text:'第二句',t0:2},true);
  h.accept({text:'第三句',t0:3},true);
  assert.deepEqual(h.accept({text:'第一句',t0:1},true).lines,['第二句','第三句']);
});
test('distinct repeated utterances are retained, duplicate final replies do not advance', () => {
  const h=createCaptionHistory();
  h.accept({text:'好的',t0:1},true);
  assert.deepEqual(h.accept({text:'好的',t0:2},true).lines,['好的','好的']);
  assert.deepEqual(h.accept({text:'好的',t0:2},true).lines,['好的','好的']);
});
test('completed speech awaiting translation advances once and keeps the same identity', () => {
  const h=createCaptionHistory();
  h.accept({text:'第一句',t0:1,dur:500,translation:{pending:true}},false);
  h.accept({text:'第二句'},false);
  assert.deepEqual(h.accept({text:'第一句',t0:1,dur:500,translation:{text:'First'}},true).lines,['第一句 ｜ First','第二句']);
});
test('clear, expiration reset and preview boundaries cannot resurrect old subtitles', () => {
  const h=createCaptionHistory();
  h.accept({text:'旧句',t0:100},true);h.accept({text:''},true);
  assert.deepEqual(h.accept({text:'新句',t0:1},true).lines,['','新句']);
  h.reset();assert.deepEqual(h.accept({text:'另一句'},false).lines,['','另一句']);
});
