/** Rebuild once when an immutable inventory/report array is replaced.
 * Keep first-match semantics and release the previous snapshot on replacement. */
export class IdentityIndex<T extends {did:string}> {
 private source?:readonly T[];private rows=new Map<string,T>();
 clear():void {this.source=undefined;this.rows.clear();}
 find(source:readonly T[]|undefined,did:string|undefined):T|undefined {
  if(source!==this.source){
   this.source=source;this.rows.clear();
   for(const row of source??[]){const {did}=row;if(!this.rows.has(did))this.rows.set(did,row);}
  }
  return did===undefined?undefined:this.rows.get(did);
 }
}
