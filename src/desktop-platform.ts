/** Supplied by the macOS host before the first document loads, including detached monitors. */
export function isMacDesktop():boolean {
  return typeof window!=='undefined'&&(window as Window&{__MIJIA_MACOS__?:boolean}).__MIJIA_MACOS__===true;
}
