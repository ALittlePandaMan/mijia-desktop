import {SHARED_DEVICES_HOME_ID,type MonitorHome,type SessionView} from './types';

function selectionKey(session?:SessionView):string|undefined {
  if(session?.loggedIn&&session.userId)return 'mijia.last-home.v1:'+JSON.stringify([session.region,session.userId]);
}
export function preferredHome(homes:readonly Pick<MonitorHome,'id'|'virtualShared'>[],session?:SessionView,current?:string,startup?:string):string|undefined {
  let remembered:string|null=null;
  const key=selectionKey(session);
  try{if(key)remembered=localStorage.getItem(key);}catch{/* Fall back when storage is unavailable. */}
  return [startup,current,remembered].find(id=>id&&homes.some(home=>home.id===id))
    ??homes.find(home=>!home.virtualShared&&home.id!==SHARED_DEVICES_HOME_ID)?.id??homes[0]?.id;
}

export function homeChoiceLabel(home:MonitorHome):string {
  return home.shared&&!home.virtualShared&&home.id!==SHARED_DEVICES_HOME_ID?home.name+' · 共享':home.name;
}
export function rememberHome(session:SessionView,homeId:string):void {
  const key=selectionKey(session);
  try{if(key)localStorage.setItem(key,homeId);}catch{/* Selection still works without persistence. */}
}
