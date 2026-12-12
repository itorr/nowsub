import test from 'node:test';
import assert from 'node:assert/strict';
import { mountInputDevices } from '../web/input-devices.mjs';

test('input test follows the active device and ignores levels after stopping', t => {
  globalThis.document = new EventTarget();
  globalThis.window = new EventTarget();
  t.after(() => { delete globalThis.document; delete globalThis.window; });
  const nodes = new Map();
  function node(key) {
    if (!nodes.has(key)) nodes.set(key, Object.assign(new EventTarget(), {
      querySelector: node, closest: node, dataset: {}, matches: () => false,
      setAttribute() {}, removeAttribute() {},
    }));
    return nodes.get(key);
  }
  const calls = [];
  const inputs = mountInputDevices(node('row'), key => key, (...args) => calls.push(args));
  const button = node('#test-input');
  const level = node('#input-level');
  level.min = -60;
  const snapshot = { inputMeter: true, active: 'default', devices: [{ id: 'default' }, { id: 'mic' }] };
  inputs.update(snapshot);
  assert.equal(button.disabled, false);
  button.dispatchEvent(new Event('click'));
  assert.deepEqual(calls.pop(), ['setInputMeter', true]);
  inputs.updateLevel(0.1);
  assert.equal(level.value, -20);
  inputs.updateLevel(0);
  assert.equal(level.value, -60);
  inputs.updateLevel(1);
  assert.equal(level.value, 0);

  inputs.update({ ...snapshot, active: 'mic' });
  assert.deepEqual(calls.pop(), ['setInputMeter', false]);
  inputs.updateLevel(1);
  assert.equal(level.value, -60);
  assert.equal(button.textContent, 'testInput');
  inputs.update({ offline: true });
  assert.equal(button.disabled, true);
});
