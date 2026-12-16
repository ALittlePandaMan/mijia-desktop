// Re-encode decoded pixels. No original file metadata, paths or names enter the request.
export function encodePicture(canvas:HTMLCanvasElement):string {
 const data=canvas.toDataURL('image/jpeg',.86).split(',')[1];
 if(!data||data.length>2_800_000)throw new Error('图片过大，请裁剪后重试。');
 return data;
}
export async function readPicture(file:File):Promise<string>{
 if(!['image/jpeg','image/webp','image/png'].includes(file.type)||file.size>10*1024*1024)
  throw new Error('请选择 10 MB 以内的 PNG、JPEG 或 WebP 图片。');
 const source=await createImageBitmap(file);
 try{
  if(!source.width||!source.height||source.width*source.height>32_000_000)throw new Error('图片尺寸过大。');
  const scale=Math.min(1,1920/Math.max(source.width,source.height));
  const canvas=document.createElement('canvas');
  canvas.width=Math.max(1,Math.round(source.width*scale));
  canvas.height=Math.max(1,Math.round(source.height*scale));
  const ctx=canvas.getContext('2d')!;
  ctx.fillStyle='#fff';
  ctx.fillRect(0,0,canvas.width,canvas.height);
  ctx.drawImage(source,0,0,canvas.width,canvas.height);
  return encodePicture(canvas);
 }finally{source.close();}
}
export function picture(data:string):HTMLImageElement{
 const image=document.createElement('img');
 image.alt='反馈截图';
 image.src='data:image/jpeg;base64,'+data;
 return image;
}
export async function redactCanvas(data:string){
 const source=picture(data);
 await source.decode();
 const canvas=document.createElement('canvas');
 canvas.width=source.naturalWidth;
 canvas.height=source.naturalHeight;
 const ctx=canvas.getContext('2d')!;
 ctx.drawImage(source,0,0);
 const point=(e:PointerEvent)=>{
  const rect=canvas.getBoundingClientRect();
  return [(e.clientX-rect.left)*canvas.width/rect.width,(e.clientY-rect.top)*canvas.height/rect.height];
 };
 let start:number[]|undefined,base:ImageData|undefined;
 let edited=false;
 canvas.onpointerdown=e=>{
  if(e.button!==0||start)return;
  canvas.setPointerCapture(e.pointerId);
  base=ctx.getImageData(0,0,canvas.width,canvas.height);
  start=point(e);
 };
 canvas.onpointermove=e=>{
  if(!start||!base||!canvas.hasPointerCapture(e.pointerId))return;
  ctx.putImageData(base,0,0);
  const [x,y]=point(e);
  ctx.fillStyle='#16181d';
  if(x!==start[0]&&y!==start[1])edited=true;
  ctx.fillRect(start[0],start[1],x-start[0],y-start[1]);
 };
 canvas.onlostpointercapture=()=>{start=base=undefined;};
 return {canvas,edited:()=>edited};
}
