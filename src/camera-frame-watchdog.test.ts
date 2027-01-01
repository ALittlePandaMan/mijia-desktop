import {afterEach,expect,it,vi} from 'vitest';
import {CameraFrameWatchdog} from './camera-frame-watchdog';
import {CameraFrameNoticeClock} from './camera-frame-clock';
it('tracks the last frame without scheduling a timer per frame',()=>{
 vi.useFakeTimers();
 const timers=vi.spyOn(globalThis,'setTimeout'),fail=vi.fn(),watch=new CameraFrameWatchdog(fail,1000);
 try{
  watch.data();
  for(let i=0;i<90;i++){vi.advanceTimersByTime(10);watch.frame();}
  expect(timers).toHaveBeenCalledTimes(1);
  vi.advanceTimersByTime(999);expect(fail).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);expect(fail).toHaveBeenCalledOnce();
 }finally{timers.mockRestore();watch.reset();}
});
it.each([30,60,144])('samples stable %i fps diagnostics while publishing changes immediately',fps=>{
 const clock=new CameraFrameNoticeClock();
 let notices=0;
 for(let i=0;i<fps*10;i++)if(clock.publish(i+1,false,i*1000/fps))notices++;
 expect(notices).toBeGreaterThanOrEqual(10);
 expect(notices).toBeLessThanOrEqual(11);
 expect(clock.publish(fps*10+1,true,10000)).toBe(true);
 expect(clock.publish(1,false,10001)).toBe(true);
});
afterEach(()=>vi.useRealTimers());
it('waits for actual media before starting a decoder deadline',async()=>{vi.useFakeTimers();const fail=vi.fn(),watch=new CameraFrameWatchdog(fail);await vi.advanceTimersByTimeAsync(120000);expect(fail).not.toHaveBeenCalled();watch.data();await vi.advanceTimersByTimeAsync(25000);expect(fail).toHaveBeenCalledTimes(1);watch.reset();});
it('incoming packets without decoded frames cannot extend the deadline',async()=>{vi.useFakeTimers();const fail=vi.fn(),watch=new CameraFrameWatchdog(fail);watch.data();for(let i=0;i<24;i++){await vi.advanceTimersByTimeAsync(1000);watch.data();}expect(fail).not.toHaveBeenCalled();await vi.advanceTimersByTimeAsync(1000);expect(fail).toHaveBeenCalledTimes(1);await vi.advanceTimersByTimeAsync(60000);expect(fail).toHaveBeenCalledTimes(1);});
it('healthy decoded frames refresh the deadline and teardown cancels it',async()=>{vi.useFakeTimers();const fail=vi.fn(),watch=new CameraFrameWatchdog(fail);watch.data();for(let i=0;i<8;i++){await vi.advanceTimersByTimeAsync(10000);watch.frame();}expect(fail).not.toHaveBeenCalled();watch.reset();await vi.advanceTimersByTimeAsync(60000);expect(fail).not.toHaveBeenCalled();watch.frame();await vi.advanceTimersByTimeAsync(60000);expect(fail).not.toHaveBeenCalled();});
it('a replacement stream gets its own deadline and does not inherit the old one',async()=>{vi.useFakeTimers();const fail=vi.fn(),watch=new CameraFrameWatchdog(fail);watch.data();await vi.advanceTimersByTimeAsync(24000);watch.reset();watch.data();await vi.advanceTimersByTimeAsync(24000);expect(fail).not.toHaveBeenCalled();await vi.advanceTimersByTimeAsync(1000);expect(fail).toHaveBeenCalledTimes(1);});
