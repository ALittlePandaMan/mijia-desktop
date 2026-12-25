/** Shared by the home grid and the lightweight desktop entry. */
export type CardSize = 'small' | 'medium' | 'large';
export const CARD_GAP = 12;
export function cardSize(value:unknown):CardSize{return value==='small'||value==='large'?value:'medium';}
export function cardDimensions(width:number,height:number,size:CardSize,gap=CARD_GAP){return {width:size==='large'?2*width+gap:width,height:size==='small'?(height-gap)/2:height};}
export interface CardSlot{id:string;column:number;row:number;columns:number;rows:number}
/** First fit in full-height bands. Small cards fill vertically before advancing. */
export function packCards(ids:readonly string[],sizes:Readonly<Record<string,CardSize>>,columns:number):CardSlot[]{
 columns=Math.max(2,Math.floor(columns));
 // A slot holds the top and bottom halves of one column. Occupancy only
 // increases, so each size can resume at its own first possible gap.
 const cells:number[]=[],next={small:0,medium:0,large:0};
 return ids.map(id=>{
  const size=cardSize(sizes[id]),wide=size==='large',small=size==='small';
  let slot=next[size];
  while(small?cells[slot]===3:cells[slot]||wide&&(slot%columns===columns-1||cells[slot+1]))slot++;
  const lower=small&&cells[slot]===1;
  cells[slot]=small&&!lower?1:3;
  if(wide)cells[slot+1]=3;
  next[size]=small&&!lower?slot:slot+1;
  return {id,column:slot%columns,row:Math.floor(slot/columns)*2+Number(lower),columns:wide?2:1,rows:small?1:2};
 });
}
/** Nearest size anchor with an 8 DIP advantage before leaving the current snap. */
export function snapCardSize(width:number,height:number,w:number,h:number,current:CardSize):CardSize{
 const sizes:CardSize[]=['small','medium','large'];const distance=(s:CardSize)=>{const a=cardDimensions(w,h,s);return Math.hypot(width-a.width,height-a.height);};
 const next=sizes.reduce((a,b)=>distance(a)<distance(b)?a:b);return distance(next)+8<distance(current)?next:current;
}
