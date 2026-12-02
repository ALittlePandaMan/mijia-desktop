import type {PluginControl} from '../plugins';
import type {Json} from '../types';

const values:Record<string,Json>={
 connection:'在线',dpi:1600,'dpi-reading':1600,'polling-rate-reading':1000,'dpi-stage':3,'dpi-stage-count':6,
 'dpi-stage-1':400,'dpi-stage-2':800,'dpi-stage-3':1600,
 'dpi-stage-4':3200,'dpi-stage-5':6400,'dpi-stage-6':26000,
 'polling-rate':1000,debounce:8,lod:1,'sensor-mode':1,'motion-sync':true,
 'angle-snapping':false,'ripple-control':false,'sensor-sleep-time':300,'sensor-sleep-enabled':true,
 'dpi-light-mode':1,'dpi-light-brightness':6,'dpi-light-speed':2,'long-range':false,
 battery:76,'backlight-brightness':75,'lighting-speed':2,'lighting-mode':2,'lighting-multicolor':false,
 'sleep-time':2,'os-mode':0,'win-lock':false,'top-speed':false,
};

export function mchoseSample(control:PluginControl):{value:Json;options:number[]|null}{
 const options=control.id==='polling-rate'?control.options?.filter(option=>option.value<=1000)
  :control.id==='dpi-stage'?control.options:undefined;
 const value=control.id==='backlight-brightness'&&control.ranges?.[0]?.max===9?6:values[control.id]??null;
 return {value,options:options?.map(option=>option.value)??null};
}
