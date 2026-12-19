import {invoke,isTauri} from '@tauri-apps/api/core';
import {App} from './main';
import {setupDesktopFrame} from './ui/desktop-frame';

const bootstrap=isTauri()
 ?invoke<{reveal:boolean;startupMonitorTicket:string|null}>('desktop_bootstrap').catch(()=>({reveal:true,startupMonitorTicket:null}))
 :Promise.resolve({reveal:true,startupMonitorTicket:null});
setupDesktopFrame(undefined,bootstrap.then(state=>!state.reveal));
void new App().start(bootstrap.then(state=>state.startupMonitorTicket),bootstrap.then(state=>state.reveal));
