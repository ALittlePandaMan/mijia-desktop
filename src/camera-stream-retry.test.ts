import {afterEach,describe,expect,it,vi} from 'vitest';
import {CameraStreamRetry,isCameraInterruption} from './camera-stream-retry';

afterEach(()=>vi.useRealTimers());

describe('scoped camera live retry',()=>{
 it('coalesces repeated interruptions and backs off after unsuccessful starts',()=>{
  vi.useFakeTimers();
  const retry=new CameraStreamRetry(),start=vi.fn();
  expect(retry.schedule(start)).toBe(true);
  expect(retry.schedule(start)).toBe(true);
  vi.advanceTimersByTime(1500);
  expect(start).toHaveBeenCalledTimes(1);
  retry.schedule(start);
  vi.advanceTimersByTime(3999);
  expect(start).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(1);
  retry.schedule(start);
  vi.advanceTimersByTime(10000);
  expect(start).toHaveBeenCalledTimes(3);
  expect(retry.schedule(start)).toBe(false);
 });
 it('cancels a pending attempt when the viewer closes and permits retry after recovery',()=>{
  vi.useFakeTimers();
  const retry=new CameraStreamRetry(),start=vi.fn();
  retry.schedule(start);
  retry.reset();
  vi.advanceTimersByTime(30000);
  expect(start).not.toHaveBeenCalled();
  retry.schedule(start);
  vi.advanceTimersByTime(1500);
  expect(start).toHaveBeenCalledOnce();
 });
 it('only retries classified live transport failures',()=>{
  expect(isCameraInterruption({kind:'videoLensDisconnected',message:'',retryable:true})).toBe(true);
  for(const kind of ['cameraOff','cameraInUse','cameraPreviewReleased','staleContext','authExpired','permissionDenied','cameraQualityUncertain'])
   expect(isCameraInterruption({kind,message:'',retryable:true})).toBe(false);
 });
});
