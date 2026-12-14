import {expect,it} from 'vitest';
import {CurtainMotion} from './curtain-motion';
it('animates 100 to 41 once while old position and an early target acknowledgement keep arriving',()=>{let now=0;const s=new CurtainMotion(()=>now),read={position:100,target:100,status:0,journey:15};s.update('same',read);s.update('same',{...read,target:41,pending:true,revision:1});const samples:number[]=[];for(now=0;now<=12000;now+=250){s.update('same',{...read,target:now>1000?41:100,pending:now<2000,revision:1});samples.push(s.position());}expect(samples.every((v,i)=>i===0||v<=samples[i-1])).toBe(true);expect(samples.at(-1)).toBe(41);s.update('same',{...read,position:41,target:41,pending:false,revision:1});expect(s.position()).toBe(41);now+=100;s.update('same',{...read,position:52,target:52,pending:false,revision:1});now+=400;expect(s.position()).toBe(52);});
it('continues a latest reversal from the drawn position and ignores an older rejection',()=>{let now=0;const s=new CurtainMotion(()=>now);s.update('same',{position:100});s.update('same',{position:100,target:41,journey:10,pending:true,revision:1});now=3000;expect(s.position()).toBe(70);s.update('same',{position:100,target:90,journey:10,pending:true,revision:2});now=4000;expect(s.position()).toBe(80);s.update('same',{position:100,target:41,journey:10,revision:1,outcome:'rejected'});now=5000;expect(s.position()).toBe(90);});
it('holds the drawn open position when animation finishes before the readback',()=>{
  let now=0;
  const motion=new CurtainMotion(()=>now),old={position:20,target:20,status:3};
  motion.update('curtain',old);
  motion.update('curtain',{...old,target:100,journey:5,pending:true,revision:1});
  now=4_001;
  motion.update('curtain',{...old,target:100,pending:true,revision:1});
  expect(motion.position()).toBe(100);
  motion.update('curtain',{...old,position:100,target:100,outcome:'confirmed',revision:1});
  expect(motion.position()).toBe(100);
  expect(motion.local).toBe(false);
});
it('freezes immediately on pause and resumes a newer intent from the frozen visual value',()=>{let now=0;const s=new CurtainMotion(()=>now);s.update('same',{position:100,target:41,journey:10,pending:true,revision:1});now=2500;s.pause();expect(s.position()).toBe(75);now=9000;s.update('same',{position:100,target:41,status:2,revision:1,pending:true});expect(s.position()).toBe(75);s.update('same',{position:100,target:41,journey:10,pending:true,revision:3});now=10000;expect(s.position()).toBe(65);});
it('interpolates the reported journey and survives repeated page renders without restarting',()=>{let now=0;const s=new CurtainMotion(()=>now);s.update('curtain',{position:100,target:100,status:0,journey:15});s.update('curtain',{position:100,target:0,status:0,journey:15,pending:true});now=3000;expect(s.position()).toBeCloseTo(80);s.update('curtain',{position:100,target:0,status:0,journey:15});now=6000;expect(s.position()).toBeCloseTo(60);s.update('curtain',{position:60,target:0,status:2,journey:15});now=9000;expect(s.position()).toBeCloseTo(40);});
it('pauses at the drawn position and smoothly reverses from that position',()=>{let now=0;const s=new CurtainMotion(()=>now);s.update('curtain',{position:100,target:0,status:2,journey:10});now=3000;s.pause();expect(s.position()).toBe(70);s.update('curtain',{position:100,target:0,status:2,journey:10});now=5000;expect(s.position()).toBe(70);s.update('curtain',{position:70,target:100,status:0,journey:10,pending:true});now=6500;expect(s.position()).toBeCloseTo(85);});
it('corrects a rejected target using actual position and isolates a newly opened curtain',()=>{let now=0;const s=new CurtainMotion(()=>now);s.update('first',{position:100,target:100,status:0});s.update('first',{position:100,target:0,status:0,pending:true,revision:1});now=2000;expect(s.position()).toBe(75);s.update('first',{position:100,target:100,status:0,revision:1,outcome:'rejected'});now=2400;expect(s.position()).toBe(100);s.update('second',{position:35,target:35,status:0});expect(s.position()).toBe(35);expect(s.moving).toBe(false);});

it('highlights the latest curtain command and restores the reported direction on rejection',()=>{
  const motion=new CurtainMotion();
  expect(motion.selectCommand({position:50,status:1,intent:'close',pending:true,revision:3})).toBe('close');
  expect(motion.selectCommand({position:50,status:1,intent:'pause',pending:true,revision:4})).toBe('pause');
  expect(motion.selectCommand({position:50,status:1,intent:'pause',outcome:'rejected',revision:4})).toBe('open');
  expect(motion.selectCommand({position:100,status:1})).toBeUndefined();
});

it('keeps a confirmed mid-travel pause through later idle reports and clears it at a limit',()=>{
  const motion=new CurtainMotion();
  motion.selectCommand({position:45,intent:'pause',pending:true,revision:2});
  expect(motion.selectCommand({position:45,status:3,intent:'pause',outcome:'confirmed',revision:2})).toBe('pause');
  expect(motion.selectCommand({position:45,status:3})).toBe('pause');
  expect(motion.selectCommand({position:100,status:3})).toBeUndefined();
  expect(motion.selectCommand({position:45,status:3})).toBeUndefined();
  expect(motion.selectCommand({position:45,status:3,explicitlyPaused:true})).toBe('pause');
  motion.reset();
  expect(motion.selectCommand({position:45,status:3})).toBeUndefined();
});
