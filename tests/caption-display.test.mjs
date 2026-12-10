import assert from 'node:assert/strict';
import test from 'node:test';
import { captionLines, captionPreview, defaultStyle, mergeStyle } from '../web/protocol.mjs';

test('caption display mode filters original and translation lines', () => {
  const data = { text: '你好', translation: { text: 'Hello' } };
  assert.deepEqual(captionLines(data, 'both'), ['你好', 'Hello']);
  assert.deepEqual(captionLines(data, 'source'), ['你好']);
  assert.deepEqual(captionLines(data, 'target'), ['Hello']);
});

test('target mode hides captions until a translation exists', () => {
  assert.deepEqual(captionLines({ text: '你好' }, 'target'), []);
  assert.deepEqual(captionLines({ text: '你好', translation: { pending: true } }, 'target'), []);
  assert.deepEqual(captionLines({ text: '你好', translation: { unavailable: true } }, 'target'), []);
});

test('additional translations show in both and target modes', () => {
  const data = {
    text: '你好',
    translation: { text: 'Hello', additional: [{ text: 'こんにちは' }] },
  };
  assert.deepEqual(captionLines(data, 'both'), ['你好', 'Hello', 'こんにちは']);
  assert.deepEqual(captionLines(data, 'target'), ['Hello', 'こんにちは']);
  assert.deepEqual(captionLines(data, 'source'), ['你好']);
});

test('preview follows the display mode', () => {
  const translation = { enabled: true, direction: 'zh-en' };
  assert.deepEqual(captionPreview('zh', translation, 'source'), ['实时字幕预览']);
  assert.deepEqual(captionPreview('zh', translation, 'target'), ['Live captions preview']);
  assert.deepEqual(captionPreview('zh', { enabled: false }, 'target'), []);
  assert.deepEqual(captionPreview('zh', { enabled: false }, 'both'), ['实时字幕预览', '']);
});

test('style accepts only known display modes', () => {
  assert.equal(defaultStyle.translationMode, 'both');
  assert.equal(mergeStyle(defaultStyle, { translationMode: 'source' }).translationMode, 'source');
  assert.equal(mergeStyle(defaultStyle, { translationMode: 'target' }).translationMode, 'target');
  assert.equal(mergeStyle(defaultStyle, { translationMode: 'nope' }).translationMode, 'both');
});

test('caption preview can be turned off in the style', () => {
  assert.equal(defaultStyle.showPreview, true);
  assert.equal(mergeStyle(defaultStyle, { showPreview: false }).showPreview, false);
  assert.equal(mergeStyle(defaultStyle, { showPreview: true }).showPreview, true);
  assert.equal(mergeStyle(defaultStyle, { showPreview: 'no' }).showPreview, true);
});
