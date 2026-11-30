import type {CameraCardSource,CameraPreviewDriver} from './ui/camera-card';
export function liveCameraDriver(source:CameraCardSource,allLenses=false):CameraPreviewDriver{
 let loading:Promise<CameraPreviewDriver>|undefined;
 return async view=>{
  view.signal.throwIfAborted();
  loading??=import('./camera-card-live').then(({cameraPreview})=>cameraPreview(source,allLenses));
  return (await loading)(view);
 };
}
