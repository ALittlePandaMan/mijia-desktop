import {button,element} from './dom';
import {dismissOnBackdrop} from './dialog-dismiss';
import {bindDialogFocus} from './dialog-focus';
import './camera-diagnostic-dialog.css';

export function previewCameraReport(json:string,summary:string,cameraCard:HTMLElement):()=>boolean {
 const dialog=element('dialog','camera-diagnostic-dialog');
 const backdrop=element('div','camera-diagnostic-backdrop',dialog);
 dialog.setAttribute('aria-label','脱敏诊断');
 dialog.setAttribute('aria-modal','true');
 const close=button('关闭','camera-diagnostic-action',()=>dismiss());
 const status=element('span','camera-diagnostic-copy-status');
 status.setAttribute('role','status');
 let copying=false;
 const copy=button('复制 JSON','camera-diagnostic-action camera-diagnostic-copy',async()=>{
  if(copying)return;
  copying=true;
  status.textContent='';
  try{
   await navigator.clipboard.writeText(json);
   if(dialog.open)status.textContent='已复制';
  }catch{
   if(dialog.open)status.textContent='复制失败，请选中文本后手动复制。';
  }finally{copying=false;}
 });
 const report=element('pre','',json);
 report.tabIndex=0;
 report.setAttribute('aria-label','诊断 JSON');
 dialog.append(
  element('header','',element('h2','','脱敏诊断'),close),
  element('p','',summary),
  report,
  element('footer','',status,copy),
 );
 const dismiss=bindDialogFocus(dialog,()=>dialog.close(),{initial:()=>close});
 dismissOnBackdrop(backdrop,dismiss);
 backdrop.addEventListener('dblclick',event=>event.stopPropagation());
 dialog.addEventListener('close',()=>backdrop.remove(),{once:true});
 // Keep the dimming layer in the card's clipping and stacking context.
 cameraCard.append(backdrop);
 dialog.show();
 return ()=>{
  if(!dialog.open)return false;
  dismiss();
  return true;
 };
}
