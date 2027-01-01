// Camera event queries and playback calendars follow the local system timezone.
export function cameraDate(seconds:number):string{
 const d=new Date(seconds*1000);
 return `${d.getFullYear()}-${String(d.getMonth()+1).padStart(2,'0')}-${String(d.getDate()).padStart(2,'0')}`;
}
export function cameraHour(seconds:number):number{return new Date(seconds*1000).getHours();}
export function cameraDayStart(date:string):number{
 const [year,month,day]=date.split('-').map(Number);
 return new Date(year,month-1,day,0,0,0,0).getTime()/1000;
}

export function cameraShiftDate(date:string,days:number):string{
 const [y,m,d]=date.split('-').map(Number);
 return new Date(Date.UTC(y,m-1,d+days)).toISOString().slice(0,10);
}
export function cameraOldestDate(availableFrom?:number|null,now=Date.now()):string{
 const first=cameraShiftDate(cameraDate(now/1000),-30);
 const retained=availableFrom==null?first:cameraDate(availableFrom);
 return retained>first?retained:first;
}
