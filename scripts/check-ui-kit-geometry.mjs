import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { access, mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, dirname, isAbsolute, join, relative } from 'node:path';
import { connect, delay, pages, until } from './perf/cdp.mjs';

const [operation, pathArgument, outputArgument] = process.argv.slice(2);
assert(['capture', 'compare'].includes(operation) && pathArgument,
  'Usage: node scripts/check-ui-kit-geometry.mjs capture <baseline.json> | compare <baseline.json> <report.json>');
const baselinePath = resolve(pathArgument);
const outputPath = operation === 'capture' ? baselinePath : resolve(outputArgument ?? 'geometry-report.json');
for (const path of [baselinePath, outputPath]) {
  const location = relative(process.cwd(), path);
  assert(location.startsWith('..') || isAbsolute(location), 'Keep measurements outside this worktree');
}
await mkdir(dirname(outputPath), { recursive: true });

const port = Number(process.env.MIJIA_GEOMETRY_PORT ?? 1451);
const cdp = Number(process.env.MIJIA_GEOMETRY_CDP ?? 9471);
const chromePath = process.env.MIJIA_TEST_BROWSER ?? 'C:/Program Files/Google/Chrome/Application/chrome.exe';
await access(chromePath);
const origin = `http://127.0.0.1:${port}`;
const profile = join(dirname(outputPath), `chrome-${process.pid}`);
const vite = spawn(process.execPath, ['node_modules/vite/bin/vite.js', '--host', '127.0.0.1', '--port', String(port), '--strictPort'], { windowsHide: true, stdio: 'ignore' });
const browser = spawn(chromePath, ['--headless=new', '--disable-extensions', '--disable-sync', '--disable-background-networking', '--no-first-run',
  '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1', '--remote-debugging-port=' + cdp, '--user-data-dir=' + profile, 'about:blank'],
{ windowsHide: true, stdio: 'ignore' });

const scenarios = [
  ['home', 'card-template-fixture.html?local&mixed', '.device-card'],
  ['desktop', 'card-template-fixture.html?desktop&local&mixed', '.device-card'],
  ...['climate', 'white', 'group', 'rgb'].map(name => [name, 'card-template-fixture.html?local', '#template-detail .native-card']),
  ...Object.entries({
    switch: '.switch-key-row', curtain: '.curtain-slider-track', 'fryer-home': '.fryer-modes', 'fryer-settings': '.fryer-fields',
    washer: '.washer-program-grid', dryer: '.washer-runtime-hero', cooker: '.fryer-modes', purifier: '.purifier-filter-card', softener: '.purifier-hero',
    dispenser: '.dispenser-backdrop', 'dispenser-cups': '.dispenser-sort-card', scale: '.scale-report', router: '.router-hero', vacuum: '.vacuum-settings',
    doorbell: '.doorbell-event', remote: '.ir-console', energy: '.outlet-energy-card',
    'mchose-mouse': '.peripheral-dpi', 'mchose-keyboard': '.peripheral-range',
    'flydigi-product': '.product-status-bar', 'flydigi-grouped': '.product-status-bar',
  }).map(([name, selector]) => [name, `ui-kit-fixture.html?case=${name}`, selector]),
];
if (process.env.MIJIA_UI_KIT_V2 === '1') {
  for(const name of ['switches','temperature','parameter'])scenarios.push([name,`ui-kit-v2-fixture.html?case=${name}`,'[data-measure]']);
}
const selectors = '.device-card,.device-card-open,.device-card-content,.device-shortcut,.card-control,.device-page,.device-page-header,.device-page-scroll,' +
  '.device-control-unit,.native-card,.control-heading,.native-slider,.air-temperature-track,.air-temperature-step,.air-choice,.device-toggle,' +
  '.device-list-row,.device-action-footer,.device-action-footer button,.reading-summary-value,.fryer-modes,.fryer-fields,.washer-program-grid,' +
  '.washer-home-status,.washer-runtime-hero,.purifier-hero,.purifier-filter-card,.dispenser-backdrop,.dispenser-sort-card,.scale-metric,' +
  '.router-hero,.vacuum-settings,.doorbell-live-entry,.doorbell-event,.ir-console,.product-temperatures,.product-status-bar,.plugin-curve,.plugin-color-swatch,[data-measure]';
const styles = ['backgroundColor', 'backgroundImage', 'borderRadius', 'padding', 'height', 'color', 'fontFamily', 'fontSize'];
const snapshots = {};
let client;
try {
  for (let attempt = 0; attempt < 120; attempt++) {
    let ready = false;
    try { ready = (await pages(cdp)).length > 0 && (await fetch(`${origin}/scripts/ui-kit-fixture.html`)).ok; } catch {}
    if (ready) break;
    assert(attempt < 119 && vite.exitCode === null && browser.exitCode === null, 'Offline fixture server failed to start');
    await delay(200);
  }
  client = await connect((await pages(cdp))[0]);
  const version = await client.call('Browser.getVersion');
  await client.call('Page.addScriptToEvaluateOnNewDocument', { source: "Date.now = () => 1796659200000; window.fixtureErrors = []; addEventListener('error', e => fixtureErrors.push(e.message)); addEventListener('unhandledrejection', e => fixtureErrors.push(String(e.reason)));" });
  await client.call('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
  for (const [width, height] of [[1280, 900], [480, 780]]) {
    await client.call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    for (const [name, page, required] of scenarios) {
      const url = `${origin}/scripts/${page}&measurement=${width}-${name}`;
      const fixtureUrl = page.includes('?') ? url : url.replace('&measurement=', '?measurement=');
      await client.call('Page.navigate', { url: fixtureUrl });
      const quoted = JSON.stringify(required);
      try {
        await until(client, `location.href===${JSON.stringify(fixtureUrl)}`, 40);
        if (page.startsWith('card-template')) {
          await until(client, '!!window.templateFixture', 40);
          if (!['home', 'desktop'].includes(name)) await client.evaluate(`templateFixture.detail(${JSON.stringify(name)})`);
          else {
            await client.evaluate("templateFixture.setSize('a','large'); templateFixture.setSize('b','small'); templateFixture.setSize('c','medium');");
            await until(client, `['large','small','medium'].every((size,i)=>templateFixture.snapshot().cards[i]?.size===size)`, 40);
            await delay(400);
          }
        } else await until(client, `document.body?.dataset.surfaceReady===${JSON.stringify(name)}`, 40);
        await until(client, `!!document.querySelector(${quoted})`, 15);
      } catch (error) {
        const pageErrors=await client.evaluate('window.fixtureErrors ?? []').catch(()=>[]);
        throw new Error(`Fixture ${name} at ${width}×${height}: ${error.message}. ${pageErrors.join(' | ')}`);
      }
      for (const theme of ['light', 'dark']) {
        const key = `${name}/${width}x${height}/${theme}`;
        snapshots[key] = await client.evaluate(`(async () => {
          document.documentElement.dataset.theme = ${JSON.stringify(theme)};
          await document.fonts.ready;
          await Promise.all([...document.images].filter(img => img.currentSrc || img.src).map(img=>img.decode().catch(()=>{})));
          await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
          const root=document.querySelector('#template-detail') ?? document;
          return [...root.querySelectorAll(${JSON.stringify(selectors)})].map(node=>{
            const rect=node.getBoundingClientRect(), css=getComputedStyle(node);
            return {tag:node.localName, id:node.getAttribute('data-measure')??node.getAttribute('data-focus-key')??node.getAttribute('data-control-id')??node.getAttribute('data-device-id'),
              rect:[rect.x,rect.y,rect.width,rect.height], styles:${JSON.stringify(styles)}.map(name=>css[name])};
          });
        })()`);
        assert(snapshots[key].length > 0, `Missing geometry in ${key}`);
      }
    }
  }
  if (operation === 'capture') {
    await writeFile(outputPath, JSON.stringify({ browser: version.product, styles, snapshots }));
    console.log(JSON.stringify({ scenarios: Object.keys(snapshots).length, elements: Object.values(snapshots).flat().length }));
  } else {
    const baseline = JSON.parse(await readFile(baselinePath, 'utf8'));
    assert.equal(version.product, baseline.browser);
    assert.deepEqual(styles, baseline.styles);
    assert.deepEqual(Object.keys(snapshots), Object.keys(baseline.snapshots));
    let maxError = 0;
    const differences = [], intentional = [];
    for (const [key, points] of Object.entries(snapshots)) {
      const before = baseline.snapshots[key];
      if (points.length !== before.length) differences.push({ key, counts: [before.length, points.length] });
      for (let index = 0; index < Math.min(points.length, before.length); index++) {
        const actual = points[index], expected = before[index];
        const delta = Math.max(...actual.rect.map((value, i) => Math.abs(value - expected.rect[i])));
        const styleChanges = styles.flatMap((property, i) => actual.styles[i] === expected.styles[i] ? [] :
          [{ property, before: expected.styles[i], after: actual.styles[i] }]);
        if (actual.id === 'phase2-fryer-track' && expected.id === actual.id && actual.tag === expected.tag &&
          Math.abs(parseFloat(expected.styles[styles.indexOf('height')])-22)<.1 &&
          Math.abs(parseFloat(actual.styles[styles.indexOf('height')])-24)<.1 &&
          Math.abs(actual.rect[2] / actual.rect[3] - 44 / 24) < .01 &&
          Math.abs((actual.rect[0] + actual.rect[2]) - (expected.rect[0] + expected.rect[2])) < .5 &&
          Math.abs((actual.rect[1] + actual.rect[3] / 2) - (expected.rect[1] + expected.rect[3] / 2)) < .5 &&
          styleChanges.every(({property}) => ['borderRadius', 'height', 'padding'].includes(property))) {
          intentional.push({key,id:actual.id,before:expected.rect,after:actual.rect,styleChanges});
          continue;
        }
        maxError = Math.max(maxError, delta);
        if (actual.tag !== expected.tag || actual.id !== expected.id || delta > .5 || styleChanges.length) {
          differences.push({ key, index, tag: actual.tag, id: actual.id, delta, styleChanges });
        }
      }
    }
    const componentChecks = await client.evaluate(`(async () => {
      const {mountRange,rangeInput} = await import('/src/ui-kit/controls/range-card.ts');
      const {inlineSwitch} = await import('/src/ui-kit/controls/inline-switch.ts');
      const {colorSwatchCard} = await import('/src/ui-kit/composites/color-swatch-card.ts');
      await import('/src/ui-kit/composites/controls.css');
      const {registerComponent,retainComponents,destroyComponents} = await import('/src/ui-kit/component-tree.ts');
      const here = document.createElement('div'), after = document.createElement('div');
      document.body.append(here,after);
      const calls = [];
      const switchState = {label:'开关',checked:false,change:value=>calls.push(value)};
      const preSwitch = registerComponent(inlineSwitch(switchState),'test',switchState);
      const nextState = {...switchState,pressed:true,checked:true,change:value=>calls.push('latest:'+value)};
      const nextSwitch = registerComponent(inlineSwitch(nextState),'test',nextState);
      here.append(preSwitch); after.append(nextSwitch);
      retainComponents(here,after);
      preSwitch.click();
      const retained = after.firstChild===preSwitch&&preSwitch.getAttribute('aria-checked')==='true'&&calls.pop()==='latest:false';

      const previousCard=document.createElement('section'),nextCard=document.createElement('section');
      let cleanupCount=0;
      registerComponent({root:previousCard,update:()=>{},destroy:()=>cleanupCount++},'container',null);
      registerComponent({root:nextCard,update:()=>{}},'container',null);
      previousCard.append(preSwitch); after.append(previousCard); here.append(nextCard);
      const nestedState={...nextState,checked:false,change:value=>calls.push('nested:'+value)};
      nextCard.append(registerComponent(inlineSwitch(nestedState),'test',nestedState));
      retainComponents(after,here);
      preSwitch.click();
      const nested=here.firstChild===nextCard&&nextCard.firstChild===preSwitch&&cleanupCount===1
        &&preSwitch.getAttribute('aria-checked')==='false'&&calls.pop()==='nested:true';

      const owner=document.createElement('section'), slider=rangeInput('', '测试档位');
      const caption=document.createElement('span'),writes=[];
      owner.append(caption,slider); after.append(owner);
      const base={bounds:[0,100,1],position:30,blocked:false,paint:input=>{caption.textContent=input.value;},commit:value=>writes.push(value)};
      const handle=mountRange(owner,slider,base);
      registerComponent(handle,'test-range',base);
      const pointer=(type,id)=>slider.dispatchEvent(new PointerEvent(type,{bubbles:true,pointerId:id,button:0}));
      pointer('pointerdown',24);
      slider.value='60'; slider.dispatchEvent(new Event('input'));
      handle.update({...base,position:40});
      const draftKept=caption.textContent==='60'&&slider.value==='60'&&owner.dataset.interacting==='true';
      pointer('pointercancel',24);slider.dispatchEvent(new Event('change'));
      const restored=caption.textContent==='40'&&slider.value==='40'&&!owner.dataset.interacting&&writes.length===0;
      pointer('pointerdown',25);
      slider.value='70';slider.dispatchEvent(new Event('input'));
      handle.update({...base,position:41});
      pointer('pointerup',25);slider.dispatchEvent(new Event('change'));
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
      const releasedTarget=writes.join() === '70'&&slider.value==='41';
      handle.update({...base,position:0,blocked:true});
      const disabled=slider.disabled&&caption.textContent==='0';
      destroyComponents(after);
      slider.disabled=false;slider.dispatchEvent(new Event('keydown'));slider.dispatchEvent(new Event('change'));
      const disposed=writes.length===1;

      const colors={colors:['#123456'],blocked:false,commit:()=>{}};
      const palette=colorSwatchCard({id:'test',label:'颜色',product:true,icon:()=>document.createTextNode('')},colors);
      palette.root.style.setProperty('--ui-swatch-size','24px');
      palette.root.style.setProperty('--ui-swatch-radius','6px');
      after.append(palette.root);
      const swatch=palette.root.querySelector('.plugin-color-swatch'), style=getComputedStyle(swatch);
      return {retained,nested,draftKept,restored,releasedTarget,disabled,disposed,swatch:style.width==='24px'&&style.height==='24px'&&style.borderRadius==='6px'};
    })()`);
    if(process.env.MIJIA_UI_KIT_V2==='1'){
      const overlayChecks=await client.evaluate(`(async()=>{
        const {mountModal}=await import('/src/ui-kit/overlays/modal.ts');
        const {dropdownSelect,hasOpenDropdown}=await import('/src/ui/dropdown.ts');
        const {inlineSwitch}=await import('/src/ui-kit/controls/inline-switch.ts');
        const demo=inlineSwitch({label:'样式变量',checked:true,change:()=>{}});
        for(const [name,value] of Object.entries({width:'52px',height:'28px','thumb-size':'20px',accent:'#13579b',track:'#456789','track-hover':'#6789ab'})){
          demo.root.style.setProperty('--ui-switch-'+name,value);
        }
        document.body.append(demo.root);
        const switchCss=getComputedStyle(demo.root);
        const switchSlots=switchCss.width==='52px'&&switchCss.height==='28px'&&switchCss.backgroundColor==='rgb(19, 87, 155)'&&getComputedStyle(demo.root,'::before').width==='20px';
        demo.update({label:'样式变量',checked:false,blocked:true,change:()=>{}});
        const disabledTrack=demo.root.disabled&&getComputedStyle(demo.root).backgroundColor==='rgb(69, 103, 137)';
        demo.root.remove();
        const trigger=document.createElement('button'),panel=document.createElement('section');
        trigger.textContent='触发器';document.body.append(trigger);trigger.focus();
        const first=document.createElement('button'),disabled=document.createElement('button'),last=document.createElement('button');
        first.textContent='第一项';disabled.disabled=true;last.textContent='最后一项';
        let selected='';
        const select=dropdownSelect({label:'测试下拉',options:[{value:'1',label:'原来'},{value:'2',label:'更换'}],value:'1',change:value=>{selected=value;}});
        panel.append(first,disabled,select,last);
        let closed=0;
        const modal=mountModal({label:'测试确认',dialog:panel,close:()=>{closed++;modal.root.remove();}});
        document.body.append(modal.root);
        await Promise.resolve();
        const initial=document.activeElement===panel;
        const send=(node,key,shiftKey=false)=>node.dispatchEvent(new KeyboardEvent('keydown',{key,shiftKey,bubbles:true,cancelable:true}));
        send(panel,'Tab',true);
        const backward=document.activeElement===last;
        send(last,'Tab');
        const forward=document.activeElement===first;
        select.focus();send(select,'Enter');send(select,'ArrowDown');send(select,'Enter');
        const chosen=selected==='2'&&!hasOpenDropdown()&&select.value==='2';
        send(select,'Enter');send(select,'Escape');
        const escapedDropdown=closed===0&&!hasOpenDropdown()&&document.activeElement===select;
        send(select,'Escape');
        await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
        const escapedModal=closed===1&&document.activeElement===trigger;
        trigger.remove();
        return {switchSlots,disabledTrack,initial,backward,forward,chosen,escapedDropdown,escapedModal};
      })()`);
      Object.assign(componentChecks,overlayChecks);
    }
    assert(Object.values(componentChecks).every(Boolean),JSON.stringify(componentChecks));
    const report = { scenarios: Object.keys(snapshots).length, elements: Object.values(snapshots).flat().length, maxError, differences, intentional, componentChecks };
    await writeFile(outputPath, JSON.stringify(report, null, 2));
    console.log(JSON.stringify({ ...report, differences: differences.length }));
    if (differences.length) process.exitCode = 1;
  }
} finally {
  if (client) { try { await client.call('Browser.close'); } catch {} client.close(); }
  for (const child of [vite, browser]) if (child.exitCode === null) child.kill();
}
