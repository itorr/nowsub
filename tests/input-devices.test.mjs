import test from 'node:test';
import assert from 'node:assert/strict';
import { mountInputDevices } from '../web/input-devices.mjs';

test('input meter follows visibility, overlays a gate and controls gain and noise learning', t => {
  globalThis.document = new EventTarget();
  globalThis.window = new EventTarget();
  t.after(() => { delete globalThis.document; delete globalThis.window; });
  const nodes = new Map();
  function node(key) {
    if (!nodes.has(key)) {
      const attrs = new Map();
      const styles = new Map();
      nodes.set(key, Object.assign(new EventTarget(), {
        querySelector: node, closest: node, dataset: {}, matches: () => false,
        style: { setProperty: (name, val) => styles.set(name, val), getPropertyValue: name => styles.get(name) ?? '' },
        setAttribute: (name, val) => attrs.set(name, val), getAttribute: name => attrs.get(name),
        removeAttribute: name => attrs.delete(name),
      }));
    }
    return nodes.get(key);
  }
  const level = node('#input-level');
  const track = node('.input-meter-track');
  level.min = -60;
  const gate = node('#input-gate');
  gate.min = '-60';
  gate.max = '0';
  gate.value = '-60';
  const gain = node('#input-gain');
  gain.min = '-9';
  gain.max = '32';
  gain.value = '0';
  const learn = node('#input-learn');

  const calls = [];
  const inputs = mountInputDevices(node('row'), key => key, (...args) => calls.push(args));
  let lastId = 0;
  function expectEdit(patch) {
    const [method, { editId, ...values }] = calls.pop();
    assert.equal(method, 'setInputDsp');
    assert.ok(editId > lastId);
    assert.deepEqual(values, patch);
    lastId = editId;
    return editId;
  }
  const snapshot = {
    inputMeter: true,
    active: 'default',
    gateDb: -36,
    gainDb: 6,
    denoise: false,
    hasNoiseProfile: false,
    learning: false,
    devices: [{ id: 'default' }, { id: 'mic' }],
  };

  inputs.update(snapshot);
  assert.deepEqual(calls.pop(), ['setInputMeter', true]);
  assert.equal(gate.disabled, false);
  assert.equal(gain.disabled, false);
  assert.equal(gate.value, '-36');
  assert.equal(gain.value, '6');
  assert.equal(learn.disabled, false);
  assert.equal(learn.title, 'inputLearn');
  assert.equal(node('#input-gain-value').textContent, '+6 dB');

  const knob = node('.gain-knob');
  knob.getBoundingClientRect = () => ({ left: 728, width: 28 });
  globalThis.innerWidth = 860;
  t.after(() => { delete globalThis.innerWidth; });
  gate.dispatchEvent(new Event('keydown'));
  gain.dispatchEvent(new Event('pointerenter'));
  assert.equal(gate.dataset.keyboard, undefined);
  assert.equal(knob.style.getPropertyValue('--gain-room'), '112px');
  globalThis.innerWidth = 778;
  window.dispatchEvent(new Event('resize'));
  assert.equal(knob.style.getPropertyValue('--gain-room'), '30px');
  gain.dispatchEvent(new Event('keydown'));
  gate.dispatchEvent(new Event('pointerenter'));
  assert.equal(gain.dataset.keyboard, undefined);

  assert.equal(track.style.getPropertyValue('--gate-position'), '40%');
  assert.equal(level.low, -36);
  assert.equal(gate.getAttribute('aria-valuetext'), '-36 dB');
  assert.equal(gain.getAttribute('aria-valuetext'), '+6 dB');
  // The service already gated and denoised the signal.
  inputs.updateLevel(0.1);
  assert.equal(level.value, -20);
  assert.equal(node('#input-db').textContent, '-20 dB');
  inputs.updateLevel(0.01);
  assert.equal(Math.round(level.value), -40);
  assert.equal(node('#input-db').textContent, '-40 dB');

  // Adjusting gate and gain sends setInputDsp immediately.
  gate.value = '-30';
  gate.dispatchEvent(new Event('input'));
  const gateId = expectEdit({ gateDb: -30 });
  gate.dispatchEvent(new Event('pointerup'));
  expectEdit({ flush: true });
  assert.equal(track.style.getPropertyValue('--gate-position'), '50%');
  assert.equal(level.low, -30);
  assert.equal(node('#input-db').textContent, '-40 dB');
  inputs.updateLevel(0, 0.01);
  assert.equal(level.value, -60);
  assert.equal(node('#input-db').textContent, '−∞ dB');
  assert.equal(level.getAttribute('aria-valuetext'), '−∞ dBFS');
  assert.equal(track.style.getPropertyValue('--blocked-width'), `${100 * 20 / 60}%`);
  inputs.updateLevel(0);
  assert.equal(track.style.getPropertyValue('--blocked-width'), '0%');
  assert.equal(node('#input-db').textContent, '−∞ dB');
  gain.value = '32';
  gain.dispatchEvent(new Event('input'));
  const gainId = expectEdit({ gainDb: 32 });
  assert.equal(node('.gain-knob').style.getPropertyValue('--gain-arc'), '270deg');
  inputs.updateDsp({ ...snapshot, gateDb: -31, ack: gateId });
  assert.equal(gate.value, '-31', 'a competing gate edit won the same server pass');
  assert.equal(gain.value, '32', 'older gate acknowledgment must not overwrite a gain edit');
  inputs.updateDsp({ ...snapshot, gainDb: 8, ack: gainId });
  assert.equal(gain.value, '8', 'a competing gain edit won the same server pass');
  inputs.updateDsp({ ...snapshot, gainDb: -9 });
  assert.equal(node('.gain-knob').style.getPropertyValue('--gain-arc'), '0deg');

  gain.focus = () => {};
  gain.setPointerCapture = id => assert.equal(id, 1);
  const move = (type, clientY) => gain.dispatchEvent(Object.assign(new Event(type), {
    pointerId: 1, button: 0, clientY,
  }));
  gain.dispatchEvent(new Event('keydown'));
  assert.equal(gain.dataset.keyboard, '');
  move('pointerdown', 100);
  assert.equal(gain.dataset.keyboard, undefined);
  move('pointermove', 70);
  const dragId = expectEdit({ gainDb: 1 });
  move('pointercancel', 70);
  expectEdit({ flush: true });
  move('pointermove', 50);
  assert.equal(gain.value, '1');
  inputs.updateDsp({ ...snapshot, gainDb: 1, ack: dragId });

  learn.dispatchEvent(new Event('click'));
  expectEdit({ learnNoise: true });
  inputs.updateDsp({ ...snapshot, learning: true });
  assert.equal(learn.getAttribute('aria-busy'), 'true');
  assert.equal(node('#input-dsp-status').textContent, 'inputSampling');
  learn.dispatchEvent(new Event('click'));
  assert.equal(calls.length, 0);
  learn.dispatchEvent(new Event('contextmenu'));
  expectEdit({ denoise: false });
  inputs.updateDsp(snapshot);
  learn.dispatchEvent(new Event('contextmenu'));
  assert.equal(calls.length, 0, 'cannot enable denoising without a profile');
  inputs.updateDsp({ ...snapshot, hasNoiseProfile: true, denoise: true });
  assert.equal(learn.getAttribute('aria-pressed'), 'true');
  assert.equal(node('#input-dsp-status').hidden, true);
  assert.equal(learn.dispatchEvent(new Event('contextmenu', { cancelable: true })), false);
  expectEdit({ denoise: false });
  inputs.updateDsp({ ...snapshot, hasNoiseProfile: true });
  assert.equal(learn.title, 'inputDenoiseOff');
  assert.equal(learn.getAttribute('aria-pressed'), 'false');
  assert.equal(learn.getAttribute('aria-busy'), 'false');
  learn.dispatchEvent(new Event('contextmenu'));
  expectEdit({ denoise: true });
  inputs.updateDsp({ ...snapshot, learnFailed: true });
  assert.equal(node('#input-dsp-status').textContent, 'inputRetry');
  inputs.updateDsp({ ...snapshot, saveFailed: true });
  assert.equal(node('#input-dsp-status').textContent, 'inputUnsaved');

  // Switching devices resets the bar while staying subscribed.
  inputs.update({ ...snapshot, active: 'mic' });
  assert.equal(level.value, -60);
  assert.equal(calls.filter(([method]) => method === 'setInputMeter').length, 0);

  // Leaving the general tab pauses metering; returning resumes it.
  inputs.setVisible(false);
  assert.deepEqual(calls.pop(), ['setInputMeter', false]);
  inputs.updateLevel(1);
  assert.equal(level.value, -60);
  inputs.setVisible(true);
  assert.deepEqual(calls.pop(), ['setInputMeter', true]);

  // Going offline stops metering and disables DSP controls.
  inputs.update({ offline: true });
  assert.deepEqual(calls.pop(), ['setInputMeter', false]);
  assert.equal(gate.disabled, true);
  assert.equal(gain.disabled, true);
  assert.equal(learn.disabled, true);

  // Shared PCM has no selectable device. A saved gate must still be adjustable.
  inputs.update({ ...snapshot, devices: [], active: null, selectable: false, gateDb: -20 });
  assert.deepEqual(calls.pop(), ['setInputMeter', true]);
  assert.equal(node('#input-device').disabled, true);
  assert.equal(gain.disabled, false);
  assert.equal(learn.disabled, false);
  gate.value = '-60';
  gate.dispatchEvent(new Event('input'));
  expectEdit({ gateDb: -60 });
  assert.equal(level.low, -60);
  inputs.updateLevel(0.025);
  assert.equal(node('#input-db').textContent, '-32 dB');
});
