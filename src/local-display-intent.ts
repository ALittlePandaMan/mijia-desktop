import type {Json} from './types';
let serial=0;
export const nextDisplayOrder=()=>++serial;
// Echo the original display order across the two local surfaces (panel and
// card). A different WebView has its own clock and uses native sequences.
const origin=crypto.randomUUID();
export const displayRequestId=(order:number)=>origin+':'+order;
export function localDisplayOrder(requestId?:string|null){
 if(!requestId?.startsWith(origin+':'))return;
 const order=Number(requestId.slice(origin.length+1));
 if(Number.isSafeInteger(order)&&order>0&&order<=serial)return order;
}
export interface DisplayIntent {fieldId:string;value:Json;order:number;effect?:boolean}
