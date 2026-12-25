/// <reference types="vite/client" />
import {describe,expect,it} from 'vitest';
import ts from 'typescript';
import {deferDuringGesture} from './component';
import {readingText} from './layout/readings';

const sources=import.meta.glob<string>(['./**/*.{ts,css}','!./**/*.test.ts'],{eager:true,query:'?raw',import:'default'});

describe('shared device components',()=>{
  it('bundles adjustment surface styles with shared card controls for desktop widgets',()=>{
    const adjustmentSurfacesSource=sources['./controls/adjustment-surfaces.ts']??'';
    const cardControlsSource=sources['./cards/card-controls.ts']??'';
    expect(adjustmentSurfacesSource).toMatch(/import\s+['"]\.\/adjustment-surfaces\.css['"]/);
    expect(cardControlsSource).toMatch(/from\s+['"]\.\.\/controls\/adjustment-surfaces['"]/);
  });

  it('keeps a local draft during a gesture and paints only the latest pending update',()=>{
    const values:number[]=[];
    const state=deferDuringGesture<number>(value=>values.push(value));
    state.update(100);
    state.begin();
    state.update(120);
    state.update(130);
    expect(state.interacting).toBe(true);
    expect(values).toEqual([100]);
    state.end();
    state.end();
    expect(values).toEqual([100,130]);
  });

  it('renders zero and omits missing or non-finite numbers',()=>{
    expect(readingText(0)).toBe('0');
    for(const value of [null,undefined,NaN,Infinity])expect(readingText(value)).toBe('—');
  });

  it('keeps presentation files inside the shared kit dependency boundary',()=>{
    for(const [path,source] of Object.entries(sources)){
      const check=(reference:string)=>{
        expect(reference,path).toMatch(/^\./);
        const base=new URL(path,'https://fixture.invalid/ui-kit/');
        expect(new URL(reference,base).pathname,path).toMatch(/^\/ui-kit\//);
      };
      if(path.endsWith('.css')){
        for(const match of source.matchAll(/@import\s+(?:url\(\s*)?['"]([^'"]+)['"]/g))check(match[1]);
        continue;
      }
      const visit=(node:ts.Node)=>{
        if((ts.isImportDeclaration(node)||ts.isExportDeclaration(node))&&node.moduleSpecifier&&ts.isStringLiteral(node.moduleSpecifier))check(node.moduleSpecifier.text);
        if(ts.isImportTypeNode(node)&&ts.isLiteralTypeNode(node.argument)&&ts.isStringLiteral(node.argument.literal))check(node.argument.literal.text);
        if(ts.isCallExpression(node)&&node.expression.kind===ts.SyntaxKind.ImportKeyword){
          expect(node.arguments[0]&&ts.isStringLiteral(node.arguments[0]),path).toBe(true);
          check((node.arguments[0] as ts.StringLiteral).text);
        }
        ts.forEachChild(node,visit);
      };
      visit(ts.createSourceFile(path,source,ts.ScriptTarget.Latest,true));
    }
  });
});
