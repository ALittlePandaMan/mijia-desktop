import {invoke,isTauri} from '@tauri-apps/api/core';
import {App} from './main';
import {setupDesktopFrame} from './ui/desktop-frame';

const bootstrap=isTauri()
 ?invoke<{reveal:boolean;maximize?:boolean;startupMonitorTicket:string|null}>('desktop_bootstrap').catch(()=>({reveal:true,maximize:false,startupMonitorTicket:null}))
 :Promise.resolve({reveal:true,maximize:false,startupMonitorTicket:null});
setupDesktopFrame(undefined,bootstrap.then(state=>({silent:!state.reveal,maximize:!!state.maximize})));
void new App().start(bootstrap.then(state=>state.startupMonitorTicket));
