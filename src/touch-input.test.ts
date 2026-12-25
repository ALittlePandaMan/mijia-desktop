import {describe,it,expect,vi} from 'vitest';
import {monitorToolsActivity} from './ui/camera-control-view';
import {ContactPress,TapPair,directInput} from './ui/touch-input';
import {HorizontalSwipe} from './ui/touch-swipe';
import {WindowMoveQueue,type WindowMove} from './ui/touch-window';
import {TransformContacts,anchored} from './ui/touch-transform';
import {VacuumMapViewport} from './vacuum-map-view';

function sample(timeStamp:number,clientX=0,pointerType='touch',clientY=0){
  return {timeStamp,clientX,clientY,pointerType};
}
describe.each(['touch','pen'])('%s contact',kind=>{
  const point=(ms:number,x=0,y=0)=>sample(ms,x,kind,y);
  it('claims a single page only on intentional horizontal movement before holding',()=>{
    for(const [width,min] of [[320,48],[600,72],[1800,96]]){
      for(const sign of [1,-1]){
        const swipe=()=>new HorizontalSwipe(point(0),width);
        expect(swipe().release(point(100,sign*(min-1)))).toBeUndefined();
        expect(swipe().release(point(100,sign*min))).toBe(-sign);
        expect(swipe().release(point(100,sign*min,sign*min))).toBeUndefined();
        expect(swipe().release(point(280,sign*min))).toBeUndefined();
        const long=swipe();long.move(point(90,sign*12,2));
        expect(long.release(point(500,sign*350))).toBe(-sign);
        const scroll=swipe();scroll.move(point(80,3,19));
        expect(scroll.release(point(160,sign*300))).toBeUndefined();
        const reversed=swipe();reversed.move(point(50,-sign*20));
        expect(reversed.release(point(160,sign*200))).toBeUndefined();
      }
    }
  });
  it('keeps a pre-hold pan irreversible even if it moves back to the first tab',()=>{
    const press=new ContactPress(point(0));
    expect(press.move(point(50,10,6))).toBe('scroll');
    expect(press.move(point(410,0))).toBe('scroll');
    expect(press.release(point(600))).toBe('cancel');
  });
  it('opens on stationary release only, even locked',()=>{
    for(const locked of [true,false]){
      const press=new ContactPress(point(0),locked);
      expect(press.move(point(270,2,3))).toBe('pending');
      expect(press.release(point(279))).toBe('tap');
      expect(press.release(point(280))).toBe('hold');
      expect(press.move(point(305,12))).toBe(locked?'scroll':'drag');
      expect(press.release(point(400,12))).toBe('cancel');
    }
  });
  it('allows immediate drag only when already arranging and prevents release-only moves',()=>{
    expect(new ContactPress(point(0),false,true).move(point(10,9))).toBe('drag');
    expect(new ContactPress(point(0)).release(point(600,30))).toBe('cancel');
  });
  it('consumes double taps synchronously and cancels pending singles on teardown',()=>{
    vi.useFakeTimers();
    try{
      const single=vi.fn(),double=vi.fn(),pair=new TapPair(single,double);
      pair.down(point(0));pair.up(point(20));vi.advanceTimersByTime(240);
      expect(single).not.toHaveBeenCalled();
      pair.down(point(260,4));vi.advanceTimersByTime(100);pair.up(point(360,5));
      expect(double).toHaveBeenCalledOnce();
      pair.down(point(400));pair.up(point(450));pair.clear();
      vi.advanceTimersByTime(500);expect(single).not.toHaveBeenCalled();
      pair.down(point(1000));pair.up(point(1020));vi.advanceTimersByTime(300);
      expect(single).toHaveBeenCalledOnce();
    }finally{vi.useRealTimers();}
  });
});
it('only routes touch and pen to direct input',()=>{
  expect(['mouse','unknown','','pen','touch'].map(pointerType=>directInput({pointerType}))).toEqual([false,false,false,true,true]);
});
it('rebases two to one without a jump and drops stale contacts',()=>{
  const c=new TransformContacts();
  c.add(7,{x:10,y:20});c.add(3,{x:30,y:20});
  expect(c.add(1,{x:40,y:20})).toBe(false);
  const m=c.move(3,{x:50,y:20})!;
  expect(m).toEqual({factor:2,from:{x:20,y:20},to:{x:30,y:20}});
  expect(anchored({x:0,y:0},2,m)).toEqual({x:-10,y:-20});
  c.remove(3);
  expect(c.move(7,{x:11,y:21})).toEqual({from:{x:10,y:20},to:{x:11,y:21},factor:1});
  c.remove(7);expect(c.move(7,{x:40,y:50})).toBeUndefined();
});
it('handles coincident fingers, clamps map scale and resets',()=>{
  const c=new TransformContacts(),map=new VacuumMapViewport();
  for(const id of [1,2])c.add(id,{x:0,y:0});
  expect(c.move(2,{x:5,y:0})!.factor).toBe(1);
  map.transform({from:{x:.1,y:.2},to:{x:.2,y:.2},factor:2});
  expect(map.x).toBeCloseTo(0);expect(map.y).toBeCloseTo(-.2);
  map.zoom(100);expect(map.scale).toBe(6);
  map.zoom(.01);expect(map.scale).toBe(.85);
  map.reset();expect([map.scale,map.x,map.y]).toEqual([1,0,0]);
});

it('renews the monitor timeout on control use and cancels it on fullscreen or disposal',()=>{
  class TestTile extends EventTarget {
    dataset:Record<string,string>={};
    isConnected=true;
    hasAttribute(name:string){return name==='data-touch-tools'?'touchTools' in this.dataset:name==='data-tools-active'&&'toolsActive' in this.dataset;}
    removeAttribute(name:string){delete this.dataset[name==='data-touch-tools'?'touchTools':'toolsActive'];}
    closest(selector:string){return selector.includes('button')?this:null;}
  }
  vi.stubGlobal('Element',TestTile);
  vi.stubGlobal('window',new EventTarget());
  vi.stubGlobal('document',new EventTarget());
  vi.useFakeTimers();
  try{
    const tile=new TestTile();
    const activity=monitorToolsActivity(tile as unknown as HTMLElement,{
      full:()=>false,fullscreen:vi.fn(),open:vi.fn(),split:vi.fn(),
    });
    tile.dataset.toolsActive=''; // A stationary mouse may have just entered the expanded tile.
    activity.toggle();
    expect(tile.dataset.touchTools).toBe('');
    vi.advanceTimersByTime(2950);
    tile.dispatchEvent(Object.assign(new Event('pointerup'),{pointerType:'pen'}));
    vi.advanceTimersByTime(2999);
    expect(tile.dataset.toolsActive).toBe('');
    vi.advanceTimersByTime(1);
    expect(tile.dataset).toEqual({});
    activity.toggle();activity.resetTouch();
    expect(tile.dataset).toEqual({});
    activity.toggle();activity.dispose();
    expect(tile.dataset).toEqual({});
    expect(vi.getTimerCount()).toBe(0);
  }finally{vi.useRealTimers();vi.unstubAllGlobals();}
});

it('serializes window drag IPC, coalesces motion, and flushes the last point before the next contact',async()=>{
  vi.useFakeTimers();
  vi.stubGlobal('window',{devicePixelRatio:1.5});
  vi.stubGlobal('requestAnimationFrame',(fn:()=>void)=>setTimeout(fn,16));
  vi.stubGlobal('cancelAnimationFrame',clearTimeout);
  try{
    const sent:WindowMove[]=[];
    let release!:()=>void;
    const queue=new WindowMoveQueue(async p=>{
      sent.push(p);
      if(p.phase==='move')await new Promise<void>(done=>{release=done;});
    },()=>{throw Error('unexpected IPC rejection');});
    const at=(x:number)=>({screenX:x,screenY:5,clientX:9,clientY:8});
    queue.start(at(0));queue.move(at(11));queue.move(at(34));
    await vi.advanceTimersByTimeAsync(25);
    queue.move(at(40));queue.move(at(60));
    await vi.advanceTimersByTimeAsync(25);
    expect(sent.map(p=>p.x)).toEqual([0,34]);
    queue.finish(at(83),false);
    queue.start(at(111));queue.move(at(112));queue.finish(at(114),true);
    release();await vi.advanceTimersByTimeAsync(40);
    expect(sent.map(p=>[p.phase,p.x,p.id])).toEqual([
      ['start',0,1],['move',34,1],['end',83,1],['start',111,2],['cancel',114,2]
    ]);
  }finally{vi.useRealTimers();vi.unstubAllGlobals();}
});
