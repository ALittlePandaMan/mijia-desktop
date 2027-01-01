import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { connect, pages, until } from './perf/cdp.mjs';

const browser = await connect((await pages(9444))[0]);
const checks = [];
const check = (name, passed) => {
  checks.push({ name, passed: !!passed });
  assert.ok(passed, name);
};

try {
  await browser.call('Page.enable');
  await browser.call('Page.addScriptToEvaluateOnNewDocument', { source: `
    const params = new URLSearchParams(location.search);
    const loggedIn = params.has('signed-in'), noHomes = params.has('no-homes');
    const listeners = new Map(), callbacks = new Map();
    const snapshot = { homeId: 'fixture-home', generation: 1, devices: [] };
    if(params.has('usage'))snapshot.devices.push({
      did:'usage-fixture',name:'统计设备',model:'fixture.plug.test',roomId:'empty-room',roomName:'客厅',online:true,
    });
    const supplies=Array.from({length:Number(params.get('supplies'))},(_,i)=>{
      const [kind,label,name,value]=[
        ['mainBrush','主刷','扫地机器人 X20',0],['composite','1 号复合滤芯','净水器 1000G Pro',6],
        ['battery','电池','门窗传感器',9],['filter','净化滤芯','空气净化器 5',14],
        ['battery','电池','水浸传感器',27],['sideBrush','边刷','扫地机器人 X20',32],
      ][i%6];
      const did='supply-'+i;
      snapshot.devices.push({did,name,model:'fixture.supply.'+i,roomId:i%2?'unknown':'empty-room',roomName:'外部房间',online:false});
      const reading={value:i<6?value:33+i%67,unit:i===7?'days':'percent',status:null,
        source:i===2?'previous':'reported',updatedAt:1700000000};
      return {did,label,kind,reading:params.has('missing')?null:reading};
    });
    if (params.has('refresh-failure')) snapshot.devices.push({
      did:'light',name:'测试灯',model:'yeelink.light.wyra01',roomId:'empty-room',roomName:'客厅',online:true,
    });
    const mocks = {
      session: { loggedIn, region: 'cn', userId: loggedIn ? 'fixture-account' : null },
      list_homes: noHomes ? [] : [{ id: snapshot.homeId, name: '回归家庭', rooms: [{ id: 'empty-room', name: '客厅' }] }],
      select_home: snapshot, refresh_devices: snapshot,
      home_preferences: { cardSizes: {}, roomOrders: {}, hiddenDeviceIds: [], homeHiddenDeviceIds: [], monitor: { enabled: false, excludedDeviceIds: [] } },
      home_scenes: { ...snapshot, scenes: [] }, home_cards: { ...snapshot, cards: [], statuses: [] },
      home_card_presentations: { ...snapshot, presentations: [] },
      desktop_bootstrap: { reveal: true, startupMonitorTicket: null },
      desktop_resource_snapshot: { version: 1, revision: 1, visible: true },
      desktop_widget_support: { supported: false, enabledDisplays: 0, pins: [] },
      application_settings: { scope: loggedIn ? 'fixture-account' : null, autostart: false, mcpStatus: { state: 'stopped' },
        settings: { startupMonitor: false, startupHome: null, closeToTray: true, keepAwake: false, mcp: { enabled: false, localPort: 8765, excludedHomes: [] } },
        desktopOptions: { autoCheckUpdates: false, monitorSeparateWindow: false },
        update: { state: 'idle', revision: 0, currentVersion: 'fixture', supported: false } },
    };
    let next = 0;
    window.isTauri = true;
    window.checkReleaseCalls = [];
    window.openReleaseSettings = () => callbacks.get(listeners.get('desktop-action'))?.({ event: 'desktop-action', id: 1, payload: 'settings' });
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
      transformCallback(callback) { callbacks.set(++next, callback); return next; },
      unregisterCallback(id) { callbacks.delete(id); },
      async invoke(command, args = {}) {
        checkReleaseCalls.push(command);
        if(command==='home_scene_consumables'){
          if(args.homeId!==snapshot.homeId||args.generation!==snapshot.generation)throw Error('Wrong supply scope');
          return {...args,items:supplies,incomplete:params.has('missing')};
        }
        if(command==='home_scene_usage'){
          if(args.homeId!==snapshot.homeId||args.generation!==snapshot.generation)throw Error('Wrong scope');
          const now=new Date(),dates=Array.from({length:8},(_,i)=>{
            const d=new Date(now.getFullYear(),now.getMonth(),now.getDate()-7+i);
            return [d.getFullYear(),String(d.getMonth()+1).padStart(2,'0'),String(d.getDate()).padStart(2,'0')].join('-');
          });
          const mode=params.get('usage');
          const energy={source:'household',values:[.38,.63,.46,.72,.46,.37,.62,.005],average:.52,changeRate:-33};
          const water={source:'devices',values:[206,328,184,245,354,197,278,68],average:256,changeRate:-8};
          if(mode==='empty-history'){
            energy.values.fill(null);energy.average=energy.changeRate=null;
          }
          if(mode==='gaps'){
            energy.values=[0,null,null,null,null,null,null,null];energy.average=energy.changeRate=null;
            water.values=[0,5,null,15,30,null,45,0];water.average=water.changeRate=null;
          }
          return {...args,dates,energy:mode==='water'||mode==='none'?null:energy,
            water:mode==='energy'||mode==='empty-history'||mode==='none'?null:water,incomplete:false};
        }
        if (command === 'plugin:event|listen') { listeners.set(args.event, args.handler); return args.handler; }
        if (command === 'start_login' && params.has('qr-error')) {
          throw { kind:'clientWithdrawn', message:'模拟客户端拒绝', retryAfterSeconds:60, retryable:false };
        }
        if (command === 'start_login' && (params.has('qr-expired') || params.has('qr-exchange'))) {
          return { attemptId:'mock',qrDataUrl:'',expiresAt:Date.now()+(params.has('qr-expired')?500:60_000) };
        }
        if (command === 'poll_login' && params.has('qr-exchange')) {
          throw { kind:'clientWithdrawn', message:'模拟会话换取失败', retryAfterSeconds:60, retryable:false };
        }
        if (command === 'refresh_devices' && params.has('refresh-failure')) {
          if (!args.manual) throw Error('Expected explicit retry');
          if (checkReleaseCalls.filter(c=>c==='refresh_devices').length===1) {
            throw { kind:'clientWithdrawn', message:'模拟刷新失败',retryAfterSeconds:0,retryable:false };
          }
        }
        if (command === 'select_home' && params.has('recover-home')) {
          const attempts = checkReleaseCalls.filter(call => call === 'select_home').length;
          if (attempts <= 2) await new Promise((resolve,reject) => {
            window.rejectHome = () => reject({ kind: 'protocol', message: '模拟家庭读取失败', retryable: false });
            window.finishHome = resolve;
          });
        }
        if (command === 'plugin_v3_list') return [];
        if (command === 'plugin_v3_cards_sync') return { revision: 0, cards: [] };
        return Object.hasOwn(mocks, command) ? structuredClone(mocks[command]) : null;
      },
    };
  ` });
  const developerUi = `!!document.querySelector('.developer-mode,.account-developer-mode,[data-focus-key="developer-mode-entry"]') || /开发者模式|设备组件库/.test(document.querySelector('#app').innerText)`;
  for (const loggedIn of [false, true]) {
    const query = loggedIn ? '?signed-in' : '';
    await browser.evaluate('window.previousReleaseFixture=true');
    await browser.call('Page.navigate', { url: `http://127.0.0.1:1421/${query}` });
    await until(browser, `!window.previousReleaseFixture&&typeof window.openReleaseSettings==='function'&&!!document.querySelector('${loggedIn ? '.home-screen' : '.login-screen .login-action'}')`);
    check(loggedIn ? 'Signed-in home has no development UI' : 'QR login has no development UI', !await browser.evaluate(developerUi));
    if (loggedIn) {
      await until(browser, '!!document.querySelector(".home-devices-empty")');
      check('MEK01 requires confirmation and sends the current program once', await browser.evaluate(`(async()=>{
        const {waterHeatingPage}=await import('/src/ui/water-heating-page.ts');
        const {default:panel}=await import('/src/fixtures/kettle-mek01.json');
        const calls=[];
        const root=waterHeatingPage({device:{did:panel.did,model:panel.model,name:'MEK01',online:true},
          panel,category:'kettle',control:()=>document.createElement('div'),artwork:()=>document.createElement('div'),
          back:()=>{},heat:(action,inputs,water)=>calls.push([action.siid,action.aiid,inputs,water])});
        document.body.append(root);
        try{
          const heat=root.querySelector('[data-focus-key="kettle-heat"]');
          heat.click();
          if(calls.length||!root.querySelector('.ui-modal h3').textContent.includes('85℃'))return false;
          root.querySelector('.ui-modal button').click();
          if(calls.length||root.querySelector('.ui-modal'))return false;
          heat.click();
          const confirm=root.querySelector('.ui-modal button:last-child');
          confirm.click();confirm.click();
          return !root.querySelector('.ui-modal')&&JSON.stringify(calls)===
            JSON.stringify([[2,1,['sample-mode',85,true,60,false,true,45,60],2]]);
        }finally{root.remove();}
      })()`));
      await browser.evaluate('document.querySelector("[data-room-id=empty-room]").click()');
      const emptyRoomOffset = `(() => {
        const home = document.querySelector('.home-screen').getBoundingClientRect();
        const tabs = document.querySelector('.room-tabs').getBoundingClientRect();
        const title = document.querySelector('.home-devices-empty h3');
        if (title?.textContent !== '暂无设备') return null;
        const heading = title.getBoundingClientRect(), message = title.nextElementSibling.getBoundingClientRect();
        return {x:(heading.left+heading.right-home.left-home.right)/2,
          y:(heading.top+message.bottom-tabs.bottom-home.bottom)/2};
      })()`;
      for (const [width, height] of [[1280, 720], [640, 460]]) {
        await browser.call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
        await until(browser, `innerWidth===${width}&&innerHeight===${height}`);
        await browser.evaluate('Promise.all(document.querySelector(".home-content").getAnimations().map(animation=>animation.finished.catch(()=>{})))');
        const offset = await browser.evaluate(emptyRoomOffset);
        check(`The empty room message is centered at ${width}×${height} (offset ${JSON.stringify(offset)})`,
          !!offset && Math.abs(offset.x)<1 && Math.abs(offset.y)<1);
      }
      await browser.call('Emulation.clearDeviceMetricsOverride');
      await browser.evaluate('document.querySelector("[data-room-id=\\"@scenes\\"]").click()');
      await until(browser, '!!document.querySelector(".scene-dashboard .scene-empty")');
      check('The empty scene dashboard has the requested wording',
        await browser.evaluate('document.querySelector(".scene-dashboard .scene-empty").textContent==="暂无相关场景"'));
    }
    await browser.evaluate('openReleaseSettings()');
    await until(browser, '!!document.querySelector("[data-focus-key=app-autostart]")');
    check(loggedIn ? 'Signed-in settings have no development UI' : 'Signed-out settings have no development UI', !await browser.evaluate(developerUi));
    check('No development IPC is invoked by the production entry points', await browser.evaluate('checkReleaseCalls.every(command=>!command.startsWith("developer_"))'));
  }
  for(const [flag,message] of [['qr-error','模拟客户端拒绝'],['qr-expired','二维码已失效'],['qr-exchange','模拟会话换取失败']]){
    await browser.call('Page.navigate',{url:'http://127.0.0.1:1421/?'+flag});
    await until(browser,'location.search.includes("'+flag+'")&&!!document.querySelector(".login-action")');
    await browser.evaluate('document.querySelector(".login-action").click()');
    await until(browser,'document.querySelector(".camera-media-toast")?.textContent.includes("'+message+'")');
    check(flag+' appears only in the global toast',await browser.evaluate(
      '!document.querySelector(".account-error")&&!document.querySelector(".login-screen").textContent.includes("'+message+'")&&document.querySelectorAll(".camera-media-toast").length===1'));
    if(flag==='qr-error'){
      await browser.evaluate('document.querySelector(".login-action").click()');
      check('Retrying during cooldown makes no login request',await browser.evaluate('checkReleaseCalls.filter(c=>c==="start_login").length===1'));
    }else{
      await until(browser,'!document.querySelector(".camera-media-toast")');
      if(flag==='qr-exchange')check('Refused session exchange stops polling and cancels its QR once',await browser.evaluate(
        '["start_login","poll_login","cancel_login"].every(key=>checkReleaseCalls.filter(c=>c===key).length===1)'));
      check(flag+' toast disappears with no inline error',await browser.evaluate(
        '!document.body.textContent.includes("'+message+'")&&!!document.querySelector(".login-action:not(:disabled)")'));
    }
  }
  await browser.call('Page.navigate',{url:'http://127.0.0.1:1421/?signed-in&refresh-failure'});
  await until(browser,'!!document.querySelector(".home-content .device-card[data-device-id=light]")');
  await browser.evaluate('document.querySelector("[data-room-id=empty-room]").click();document.querySelector(".home-title").click()');
  await until(browser,'!!document.querySelector(".home-choice")');
  await browser.evaluate('document.querySelector(".home-choice").click()');
  await until(browser,'!!document.querySelector(".home-retry")');
  check('Same-home failure preserves the device and active room without an inline error',await browser.evaluate(
    'document.querySelector(".camera-media-toast")?.textContent.includes("模拟刷新失败")&&!document.querySelector("#app").textContent.includes("模拟刷新失败")&&!!document.querySelector(".device-card[data-device-id=light]")&&!!document.querySelector("[data-room-id=empty-room][aria-current=true]")&&checkReleaseCalls.filter(c=>c==="select_home").length===1'));
  await browser.evaluate('window.keptCard=document.querySelector(".device-card[data-device-id=light]");document.querySelector(".home-retry").click()');
  await until(browser,'!document.querySelector(".home-retry")&&checkReleaseCalls.filter(c=>c==="refresh_devices").length===2');
  check('Successful retry keeps unchanged cards mounted without reselecting the home',await browser.evaluate(
    'keptCard.isConnected&&checkReleaseCalls.filter(c=>c==="select_home").length===1'));
  await browser.call('Page.navigate', { url: 'http://127.0.0.1:1421/?signed-in&recover-home' });
  await until(browser, 'typeof rejectHome==="function"');
  await browser.evaluate('openReleaseSettings()');
  await until(browser, '!!document.querySelector("#settings-nav-display")');
  await browser.evaluate('document.querySelector("#settings-nav-display").click()');
  check('Family settings show a loading state while household selection is pending', await browser.evaluate(
    '!!document.querySelector("#settings-panel-display .device-loading")&&!document.querySelector("#settings-panel-display .settings-empty")'));
  await browser.evaluate('rejectHome()');
  await until(browser, '!!document.querySelector("#settings-panel-display [data-focus-key=settings-preferences-retry]")');
  check('A failed household selection can be retried before preferences exist', await browser.evaluate(
    'document.querySelector(".camera-media-toast")?.textContent.includes("模拟家庭读取失败")&&!document.querySelector("#app").textContent.includes("模拟家庭读取失败")&&!checkReleaseCalls.includes("home_preferences")'));
  await browser.evaluate('document.querySelector("#settings-panel-display [data-focus-key=settings-preferences-retry]").click()');
  await until(browser, 'checkReleaseCalls.filter(call=>call==="select_home").length===2&&!!document.querySelector("#settings-panel-display .device-loading")');
  await browser.evaluate('finishHome()');
  await until(browser, '!!document.querySelector("#settings-panel-display [data-focus-key=hide-offline]")');
  check('Retry restores the same settings category after selecting the home again', await browser.evaluate(
    'checkReleaseCalls.filter(call=>call==="select_home").length===2&&checkReleaseCalls.includes("home_preferences")&&!document.querySelector(".settings-error")'));
  await browser.call('Page.navigate', { url: 'http://127.0.0.1:1421/?signed-in&no-homes' });
  await until(browser, 'document.querySelector(".home-content .empty-state h3")?.textContent==="暂无可访问的家庭"');
  await browser.evaluate('openReleaseSettings()');
  await until(browser, '!!document.querySelector("[data-focus-key=app-autostart]")');
  check('Zero homes hide household categories and retain application settings', await browser.evaluate(
    '!document.querySelector("#settings-nav-display,#settings-nav-hidden")&&["application","desktop","monitor","plugins","mcp","about"].every(id=>document.querySelector("#settings-nav-"+id)?.matches(":enabled"))'));
  const readings = await browser.evaluate(`(async()=>{
    const {energyEntrance}=await import('/src/ui/energy-page.ts');
    const {HomeScenesView}=await import('/src/ui/home-scenes-page.ts');
    const {historyChart}=await import('/src/ui/history-chart.ts');
    const {sensorHistorySlots}=await import('/src/history.ts');
    const device={did:'test',online:true,name:'温湿度计',roomName:'客厅',model:'fixture',specType:'urn:miot-spec-v2:device:temperature-humidity-sensor:fixture'};
    const end=Math.floor(Date.now()/3600000)*3600;
    const points=[[-4,-2],[0,0],null,[3,4],[6,7]].flatMap((pair,i)=>pair?[{time:end-3600*(4-i),gateway:false,low:pair[0],high:pair[1]}]:[]);
    // A measured humidity range qualifies for the chart but has no scalar legend reading.
    const history={did:device.did,model:device.model,start:end-86400,end,channels:[
      {name:'temperature',unit:'℃',points},
      {name:'humidity',unit:'%',points:[{time:end-3600,gateway:false,low:40,high:52}]}
    ]};
    const environment=new Map([[device.did,{device,history,temperature:0,humidity:null}]]);
    const view=new HomeScenesView();
    const state={environment,environmentRevision:1,usage:{show(){},hide(){}},loadEnvironment(){},hideEnvironment(){}};
    const scene=view.render({devices:[device],cards:[],rooms:[],state});
    const chart=historyChart(sensorHistorySlots(history).temperature,'℃',1);
    chart.style.cssText='width:540px;height:240px';
    const root=document.createElement('div');
    root.style.cssText='position:fixed;inset:0;background:white';
    root.append(scene,chart);document.body.append(root);
    try {
      const {dateKey}=await import('/src/history.ts');
      const panel={did:'fixture',model:'test',services:[{siid:4,name:'power-consumption',properties:
        [['electric-power','watt',0],['power-consumption','W',55],['electric-current','mA',120]].map(([name,unit,value],i)=>
          ({siid:4,piid:i+1,format:'uint16',access:['read'],name,unit,value,code:0}))}]};
      const report={did:'fixture',model:'test',fetchedAt:0,selection:{period:'week',date:dateKey(new Date())},start:0,end:0,points:[],complete:true,error:null,warnings:[],
        summary:{today:0.001,yesterday:0,month:1.057,switches:null,switchesMore:false,complete:true}};
      const onlyPowerCard=energyEntrance(undefined,panel,false,false);
      const fullCard=energyEntrance(report,panel,true,false);
      const noPowerPanel={...panel,services:[{...panel.services[0],properties:panel.services[0].properties.slice(1)}]};
      const meters=[...(onlyPowerCard?.querySelectorAll('.energy-metric strong')??[])].map(el=>el.textContent);
      const fullMeters=[...(fullCard?.querySelectorAll('.energy-metric')??[])].map(el=>
        (el.querySelector('strong')?.textContent??'')+':'+(el.querySelector('span')?.textContent??''));
      const hiddenWithoutMetrics=energyEntrance(undefined,noPowerPanel,false,false)===null;
      await document.fonts.ready;
      const dashed=el=>!!el.querySelector('svg path[stroke-width="2"][stroke-dasharray]');
      const solidScene=el=>!!el.querySelector('.scene-environment-chart svg path[stroke-width="2"]:not([stroke-dasharray])')&&!dashed(el);
      for(let i=0;i<80 && (!dashed(chart)||!solidScene(scene));i++)await new Promise(r=>setTimeout(r,50));
      const results={meters,fullMeters,hiddenWithoutMetrics,detail:dashed(chart),scene:solidScene(scene),min:chart.dataset.minimum,max:chart.dataset.maximum,
        count:chart.dataset.points,legend:[...scene.querySelectorAll('.scene-legend-item strong')].map(el=>el.textContent)};
      const moved={...device,roomId:'r2',roomName:'卧室'};
      const current=view.render({devices:[moved],cards:[],rooms:[{id:'r2',name:'主卧'}],state});
      const labels=[...current.querySelectorAll('.scene-legend-item')];
      return {...results,roomMoved:labels.length===2&&labels.every(el=>el.textContent.startsWith('主卧'))};
    } finally {view.dispose();root.remove();}
  })()`);
  check('Energy card renders only today, month and power to two decimals and omits missing or extra fields',
    readings.meters.join('|')==='0.00' &&
    readings.fullMeters.join('|')==='0.00:今日用电(度)|1.06:近一月用电(度)|0.00:当前功率(W)' &&
    readings.hiddenWithoutMetrics);
  check('Detail sensor curve distinguishes carried hours while scene curve stays continuous and retains measured extrema',
    readings.scene && readings.detail && readings.min==='-4' && readings.max==='7' && readings.count==='4');
  check('Scene legend keeps zero separate from a missing humidity',readings.legend.join('|')==='0.0°|—');
  check('Both scene legends use the current room before another sensor read',readings.roomMoved);
  const resize=async width=>{
    await browser.call('Emulation.setDeviceMetricsOverride',{width,height:width<900?970:650,deviceScaleFactor:1,mobile:false});
    await browser.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
  };
  const capture=async name=>{
    const {data}=await browser.call('Page.captureScreenshot',{format:'png'});
    await writeFile(join(dirname(process.argv[2]),'usage-'+name+'.png'),Buffer.from(data,'base64'));
  };
  await browser.call('Emulation.setEmulatedMedia',{features:[{name:'prefers-reduced-motion',value:'reduce'}]});
  for(const [mode,count] of [['both',2],['energy',1],['water',1],['gaps',2],['empty-history',1],['none',0]]){
    await resize(1280);
    await browser.call('Page.navigate',{url:'http://127.0.0.1:1421/?signed-in&usage='+mode});
    await until(browser,`location.search.endsWith("=${mode}")&&!!document.querySelector('.room-tabs [data-room-id="@scenes"]')`);
    check('Usage is lazy '+mode,await browser.evaluate('!checkReleaseCalls.includes("home_scene_usage")'));
    const scenes='document.querySelector(\'[data-room-id="@scenes"]\').click()';
    await browser.evaluate(scenes);
    await until(browser,`checkReleaseCalls.includes("home_scene_usage")&&document.querySelectorAll('.scene-usage-plot :is(svg,.scene-chart-empty)').length===${count}`);
    check('Conditional layout '+mode,await browser.evaluate(`document.querySelectorAll('.scene-usage-card').length===${count} &&
      !!document.querySelector('.scene-dashboard.is-empty')===${!count} && !document.querySelector('.scene-usage .scene-section-heading button')`));
    if(count===1)check('Single card fills row '+mode,await browser.evaluate(
      'document.querySelector(".scene-usage-card").clientWidth===document.querySelector(".scene-dashboard").clientWidth'));
    if(mode==='empty-history')check('No invented readings or chart without history',await browser.evaluate(
      '[...document.querySelectorAll(".scene-usage-number")].map(e=>e.textContent).join() === "—,—" && !document.querySelector(".scene-usage-plot svg,.scene-usage-change")'));
    if(mode==='gaps')check('Zero, dash and unavailable comparisons',await browser.evaluate(
      '[...document.querySelectorAll(".scene-usage-number")].map(e=>e.textContent).join() === "—,—,—,0L" && !document.querySelector(".scene-usage-change")'));
    if(mode!=='both')continue;
    check('Usage headers only contain the average, today labels and detail chevron',await browser.evaluate(`
      [...document.querySelectorAll('.scene-usage-label')].map(el=>el.textContent).join('|')==='7 日平均用电|今日用电|7 日平均用水|今日用水'&&
      !document.querySelector('.scene-usage-overview button')&&document.querySelectorAll('.scene-usage-overview .scene-usage-more > svg').length===2&&
      !document.querySelector('.scene-usage').textContent.includes('设备合计')&&
      document.querySelector('.scene-usage').innerText.includes('<0.01')`));
    for(const width of [1280,1920,900,800,480]){
      await resize(width);
      check('Layout '+width,await browser.evaluate(`(()=>{
        const cards=[...document.querySelectorAll('.scene-usage-card')], [a,b]=cards.map(el=>el.getBoundingClientRect());
        const dashboardWidth=document.querySelector('.scene-dashboard').clientWidth;
        const arranged=${width}>=900
          ? Math.abs(a.top-b.top)<2&&a.right<b.left&&Math.abs(a.width+b.width+12-dashboardWidth)<=2
          : a.bottom<=b.top&&cards.every(card=>card.clientWidth===dashboardWidth);
        return arranged&&cards.every(card=>card.scrollWidth<=card.clientWidth+1)&&
          [...document.querySelectorAll('.scene-usage-plot')].every(el=>Math.abs(el.querySelector('svg').getBoundingClientRect().width-el.getBoundingClientRect().width)<2);
      })()`));
      if(width===1280||width===480)await capture(String(width));
    }
    await resize(1280);
    await browser.evaluate('document.documentElement.dataset.theme="dark";window.dispatchEvent(new Event("appearance-change"))');
    await capture('dark');
    const point=await browser.evaluate(`(()=>{
      const rect=document.querySelector('.scene-usage-plot').getBoundingClientRect();
      return {x:rect.left+rect.width*.05,y:rect.top+rect.height*.5};
    })()`);
    await browser.call('Input.dispatchMouseEvent',{type:'mouseMoved',...point});
    await until(browser,'document.querySelector(".scene-usage-plot svg").textContent.includes("kWh")');
    check('Chart shows the actual daily reading',await browser.evaluate(
      'document.querySelector(".scene-usage-plot svg").textContent.includes("0.38 kWh")'));
    await browser.call('Input.dispatchMouseEvent',{type:'mouseMoved',x:1,y:1});
    await browser.evaluate('document.querySelector(\'[data-room-id="*"]\').click()');
    await until(browser,'!document.querySelector(".scene-dashboard")');
    await browser.evaluate(scenes);
    await until(browser,'document.querySelectorAll(".scene-usage-plot svg").length===2');
    check('Scene return uses cached data',await browser.evaluate('checkReleaseCalls.filter(c=>c==="home_scene_usage").length===1'));
  }
  const showSupplies=async query=>{
    await browser.call('Page.navigate',{url:'http://127.0.0.1:1421/?signed-in&'+query});
    await until(browser,`location.search.endsWith("${query}") && !!document.querySelector('.room-tabs [data-room-id="@scenes"]')`);
    check('No background consumable reads '+query,await browser.evaluate('!checkReleaseCalls.includes("home_scene_consumables")'));
    await browser.evaluate(`document.querySelector('[data-room-id="@scenes"]').click()`);
    await until(browser,'!!document.querySelector(".supplies-row")');
  };
  await browser.call('Emulation.setDeviceMetricsOverride',{width:1280,height:920,deviceScaleFactor:1,mobile:false});
  await showSupplies('usage=both&supplies=100');
  await until(browser,'document.querySelectorAll(".scene-usage-plot svg").length===2');
  const supplyCheck=async(name,expr)=>check(name,await browser.evaluate(`(()=>{
    const find=s=>document.querySelector('.scene-supplies '+s),rows=()=>[...document.querySelectorAll('.supplies-row')];
    const dots=()=>[...document.querySelectorAll('.scene-supplies .supplies-dot')];
    const currentPage=()=>Number(find('.supplies-dot[aria-current="page"]')?.dataset.supplyPage??1);
    const totalPages=()=>find('.supplies-pager').hidden?1:dots().length;
    ${expr}
  })()`));
  await supplyCheck('Scoped labels, freshness and zero',`
    const text=document.querySelector('.scene-supplies').innerText;
    return rows().length===6 && currentPage()===1&&totalPages()===17&&find('.supplies-value').innerText==='0%'&&
      !text.includes('外部房间')&&!text.includes('云端上报')&&
      find('.supplies-context').textContent==='客厅 · 扫地机器人 X20'&&
      rows().filter(r=>r.querySelector('.supplies-source')).length===1&&text.includes('上次读取');`);
  await capture('supplies');
  await supplyCheck('Only categories and icon pager buttons in the toolbar with bottom dots',`
    const bar=find('.supplies-toolbar'),paging=find('.supplies-paging'),pager=find('.supplies-pager');
    return bar.children.length===2&&bar.firstElementChild===find('.supplies-tabs')&&
      bar.lastElementChild===paging&&paging.children.length===2&&!find('.supplies-page')&&
      !pager.hidden&&dots().length===17&&
      Math.abs(paging.getBoundingClientRect().right-bar.getBoundingClientRect().right)<1;`);
  await supplyCheck('Pagination in both directions and direct dot selection',`
    if(!find('.supplies-prev').disabled)return false;
    find('.supplies-next').click();
    if(currentPage()!==2||find('.supplies-value').innerText==='0%')return false;
    find('.supplies-dot[data-supply-page="3"]').click();
    if(currentPage()!==3)return false;
    find('.supplies-prev').click();
    find('.supplies-prev').click();
    return currentPage()===1&&find('.supplies-value').innerText==='0%';`);
  await supplyCheck('Changing category resets the page and shows unassigned items',`
    find('.supplies-next').click();
    find('[data-tab=attention]').click();
    const text=document.querySelector('.scene-supplies').innerText;
    return rows().length===4&&totalPages()===1&&find('.supplies-pager').hidden&&
      text.includes('未分配')&&!text.includes('外部房间')&&
      find('.supplies-prev').disabled&&find('.supplies-next').disabled;`);
  await supplyCheck('Original units have no progress bar',`
    find('[data-tab=filter]').click();
    for(let i=0;i<6&&!find('.supplies-next').disabled;i++)find('.supplies-next').click();
    const last=rows().at(-1);
    return last.innerText.includes('40天')&&!last.querySelector('.supplies-track');`);
  await supplyCheck('Category and page changes stay local',`
    find('[data-tab=all]').click();
    return find('.supplies-count').textContent==='100'&&currentPage()===1&&totalPages()===17&&
      checkReleaseCalls.filter(c=>c==='home_scene_consumables').length===1;`);
  await browser.evaluate('document.documentElement.dataset.theme="dark";window.dispatchEvent(new Event("appearance-change"))');
  await capture('supplies-dark');
  await showSupplies('usage=energy&supplies=7&missing');
  await until(browser,'!!document.querySelector(".scene-usage-plot svg")');
  for(const width of [1280,390]){
    await resize(width);
    const size=width===1280?6:3;
    await until(browser,`document.querySelectorAll('.supplies-row').length===${size}`);
    await supplyCheck('Consumables match energy on full, last and empty pages '+width,`
      const card=find('.supplies-card'),grid=find('.supplies-grid');
      const height=document.querySelector('[data-usage="energy"] .scene-usage-card').offsetHeight;
      const first=rows()[0].getBoundingClientRect();
      if(height!==296||card.offsetHeight!==height||grid.scrollHeight>grid.clientHeight+1)return false;
      if(Math.abs(first.height*3-(grid.clientHeight-3))>2)return false;
      for(let i=0;i<2&&!find('.supplies-next').disabled;i++)find('.supplies-next').click();
      if(rows().length!==1||card.offsetHeight!==height||Math.abs(rows()[0].getBoundingClientRect().top-first.top)>1)return false;
      find('[data-tab=attention]').click();
      const empty=find('.supplies-empty').getBoundingClientRect(),box=grid.getBoundingClientRect();
      const centered=Math.abs((empty.top+empty.bottom-box.top-box.bottom)/2)<2;
      const stable=centered&&rows().length===0&&card.offsetHeight===height;
      find('[data-tab=all]').click();
      return stable&&rows().length===${size}&&card.offsetHeight===height;`);
  }
  await browser.evaluate('document.querySelector(".supplies-next").click()');
  await resize(1280);
  await until(browser,'document.querySelector(".scene-supplies .supplies-dot[aria-current=page]")?.dataset.supplyPage==="1"&&document.querySelectorAll(".scene-supplies .supplies-dot").length===2');
  await browser.evaluate('document.querySelector(".supplies-next").click()');
  await resize(390);
  await until(browser,'document.querySelector(".scene-supplies .supplies-dot[aria-current=page]")?.dataset.supplyPage==="3"&&document.querySelectorAll(".scene-supplies .supplies-dot").length===3');
  await supplyCheck('Resizing keeps the last item on screen',`return rows().length===1&&find('.supplies-next').disabled;`);
  await showSupplies('usage=none&supplies=1&missing');
  await supplyCheck('Narrow toolbar keeps the pager beside scrollable categories',`
    const tabs=find('.supplies-tabs').getBoundingClientRect(),paging=find('.supplies-paging').getBoundingClientRect();
    return tabs.right<=paging.left&&paging.right<=innerWidth&&Math.abs(tabs.top+tabs.height/2-paging.top-paging.height/2)<1;`);
  await supplyCheck('Single missing reading without chart or link',`
    const card=find('.supplies-card');
    return !document.querySelector('.scene-dashboard.is-empty,.scene-usage')&&card.offsetHeight===296&&
      find('.supplies-value').textContent==='—'&&!find('.supplies-row :is(a,button,.supplies-track)')&&find('.supplies-pager').hidden&&
      card.scrollWidth<=card.clientWidth+1 && card.getBoundingClientRect().right<=innerWidth;`);
  await capture('supplies-single');
} finally {
  browser.close();
  await writeFile(process.argv[2], JSON.stringify({ checks, mockOnly: true }, null, 2));
}
