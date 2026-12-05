import {test} from 'node:test';
import assert from 'node:assert/strict';
import {effectiveSmartStyle} from '../web/smart-launch.mjs';

test('smart profile uses independent defaults and never inherits a skin font file',()=>{
  const profile={style:{font:'Arial',outline:0,textColor:'#123456'}};
  const before=structuredClone(profile);
  const style=effectiveSmartStyle(profile);
  assert.equal(style.font,'Arial');assert.equal(style.fontFile,null);
  assert.equal(style.outline,0);assert.equal(style.textColor,'#123456');
  assert.equal(style.hold,4);assert.deepEqual(profile,before);
});
