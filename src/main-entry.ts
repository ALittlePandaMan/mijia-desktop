import {invoke,isTauri} from '@tauri-apps/api/core';
import {App} from './main';
import {setupDesktopFrame} from './ui/desktop-frame';

const silentStartup=isTauri()?invoke<boolean>('desktop_silent_startup').catch(()=>false):Promise.resolve(false);
setupDesktopFrame(undefined,silentStartup);
void new App().start(silentStartup);
