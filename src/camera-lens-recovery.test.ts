import {afterEach,expect,it,vi} from 'vitest';
import {CameraFrameWatchdog} from './camera-frame-watchdog';
import {CameraLensRecovery} from './camera-lens-recovery';

afterEach(()=>vi.useRealTimers());

it('locks late frames after a bounded manual wait and allows the next manual attempt',async()=>{
 vi.useFakeTimers();
 const lens=new CameraLensRecovery(),sibling=new CameraLensRecovery();
 const fail=vi.fn(()=>lens.interrupted(false));
 const deadline=new CameraFrameWatchdog(fail,15000);
 lens.retry();deadline.data();
 expect(lens.accept()).toBe(false);
 expect(lens.accept(false)).toBe(false);
 await vi.advanceTimersByTimeAsync(14999);
 expect(fail).not.toHaveBeenCalled();
 await vi.advanceTimersByTimeAsync(1);
 expect(fail).toHaveBeenCalledTimes(1);
 expect(lens.accept(true)).toBe(false);
 expect(sibling.accept(true)).toBe(true);
 lens.retry();deadline.data();
 expect(lens.accept(true)).toBe(true);
 deadline.reset();
 await vi.advanceTimersByTimeAsync(15000);
 expect(fail).toHaveBeenCalledTimes(1);
});

it('keeps independent software preferences and one auto repair after a manual start',()=>{
 const lens=new CameraLensRecovery(),sibling=new CameraLensRecovery();
 lens.preference.software=true;
 lens.retry();
 expect(lens.accept(true)).toBe(true);
 lens.interrupted(true);
 expect(lens.accept(true)).toBe(true);
 lens.interrupted(true);
 expect(lens.accept(true)).toBe(false);
 expect(lens.preference.software).toBe(true);
 expect(sibling.preference.software).toBe(false);
});
