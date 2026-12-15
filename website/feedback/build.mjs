import {build} from 'vite';
import {mkdir,copyFile} from 'node:fs/promises';
await build({configFile:false,root:'feedback',base:'/feedback/',build:{emptyOutDir:true}});
await mkdir('feedback/dist/admin',{recursive:true});
await copyFile('feedback/dist/index.html','feedback/dist/admin/index.html');
