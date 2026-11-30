import type {Property} from '../types';
import type {ControlNode} from './controls';

export function fanSwingControl(property:Property,direction:'horizontal'|'vertical',locked=false):ControlNode {
  const horizontal=direction==='horizontal';
  return {name:'Power',props:{
    property,label:horizontal?'左右摆风':'上下摆风',
    glyph:horizontal?'swing-horizontal':'swing-vertical',locked,
  }};
}
