/** Only device scales above 100 require normalization. Preserve a real zero. */
export function brightnessPercent(value:number, min:number, max:number):number {
  if (max <= 100 || min >= max) return value;
  const floor = min > 0 ? 1 : 0;
  return Math.max(floor,Math.min(100,Math.round(floor + (value-min)/(max-min)*(100-floor))));
}
