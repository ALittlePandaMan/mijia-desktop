import {invoke} from '@tauri-apps/api/core';
import {icon} from './icons';
import {dropdownMenu} from './ui/dropdown';
import {settingsNavigationIcon} from './ui/settings-navigation-icons';
import './theme.css';
import './ui/app-font.css';
import './ui/tray-menu.css';

const items=[
 {value:'open',label:'打开软件',symbol:()=>settingsNavigationIcon('desktop')},
 {value:'monitor',label:'进入监控',symbol:()=>settingsNavigationIcon('monitor')},
 {value:'settings',label:'设置',symbol:()=>icon('settings')},
 {value:'exit',label:'退出',symbol:()=>icon('logout')},
];
let submitting=false;
function choose(action:string){
 if(submitting)return;
 submitting=true;
 void invoke('tray_menu_action',{action}).catch(()=>{submitting=false;});
}
const dismiss=()=>choose('dismiss');
const menu=dropdownMenu({label:'米家 Desktop 托盘菜单',items,className:'tray-menu',choose,dismiss});
for(const [i,item] of items.entries())menu.children[i].prepend(item.symbol());
document.body.append(menu);
menu.querySelector<HTMLButtonElement>('button')?.focus({preventScroll:true});
document.addEventListener('pointerdown',event=>{
 if(event.target instanceof Node&&!menu.contains(event.target))dismiss();
});
document.addEventListener('contextmenu',event=>event.preventDefault());
