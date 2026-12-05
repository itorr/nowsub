import {test} from 'node:test';
import assert from 'node:assert/strict';
import {createCaptionHistory,arrangeCaptionRows,parseCaptionColor,layoutCards,geometryForm} from '../web/smart-ui.mjs';

test('history keeps prior final sentence and late translations in their original slot',()=>{
 const history=createCaptionHistory();
 history.accept({text:'第一句',t0:1,dur:1},true);
 assert.deepEqual(history.accept({text:'第二句',t0:2},false).lines,['第一句','第二句']);
 assert.deepEqual(history.accept({text:'第一句',t0:1,translation:{text:'first'}},true).lines,['第一句 ｜ first','第二句']);
 history.reset();assert.deepEqual(history.accept({text:'新句',t0:3},true).lines,['','新句']);
});
test('single and reversed modes do not mutate history',()=>{
 const rows=['历史','当前'];
 assert.deepEqual(arrangeCaptionRows(rows,{rows:1}),['当前']);
 assert.deepEqual(arrangeCaptionRows(rows,{rows:2,order:'current-first'}),['当前','历史']);
 assert.deepEqual(rows,['历史','当前']);
});
test('independent smart form exposes all geometry and layout controls',()=>{
 const html=layoutCards()+geometryForm();
 for(const id of ['caption-row-count','caption-row-gap','caption-previous-size','caption-current-size','font-override','caption-text-color','caption-outline-color','caption-outline-width','letter-spacing','line-height','hold','caption-window-x','caption-window-y','caption-window-width','caption-window-height'])assert.ok(html.includes(`id="smart-${id}"`),id);
 assert.equal(parseCaptionColor('rgb(12,34,255)'),'#0c22ff');
 assert.equal(parseCaptionColor('rgb(999,0,0)'),null);
});
