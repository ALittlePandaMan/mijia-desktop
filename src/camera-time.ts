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
