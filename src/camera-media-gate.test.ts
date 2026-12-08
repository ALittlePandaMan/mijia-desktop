import {expect,it} from 'vitest';
import {CameraMediaGate} from './camera-media-gate';

it('ignores a stale lens failure without blocking its sibling or its next keyframe',()=>{
 const gate=new CameraMediaGate();
 expect(gate.accept({state:'media',lensId:10,streamRevision:2,mediaGeneration:1,keyframe:true})).toBe(true);
 expect(gate.accept({state:'lens-unavailable',lensId:10,streamRevision:1,mediaGeneration:1})).toBe(false);
 expect(gate.accept({state:'media',lensId:0,streamRevision:0,mediaGeneration:1,keyframe:true})).toBe(true);
 expect(gate.accept({state:'error',lensId:10,streamRevision:2,mediaGeneration:1})).toBe(true);
 expect(gate.accept({state:'media',lensId:10,streamRevision:3,mediaGeneration:1,keyframe:true})).toBe(true);
});
