// Build with bun build --target=node --minify-syntax --outfile=native/snippets/worker.js native/snippets/worker.ts
import {Record,clearSortCache} from "../../src/Record.ts";
import {autoReturn,Executor,transformCode} from "../../src/Executor.ts";
import {KeyGroups} from "../../src/KeyGroups.ts";
import {KeySpec,findKey,setKey,NoSuchKeyError,clearKeySpecCaches} from "../../src/KeySpec.ts";
import {Operation,CollectorReceiver} from "../../src/Operation.ts";
import {BaseRegistry} from "../../src/BaseRegistry.ts";
import {aggregatorRegistry,makeAggregators,mapInitial,mapCombine,mapSquish} from "../../src/Aggregator.ts";
import {pathToFileURL} from "node:url";
// Available to user JS only. CLI keys and {{...}} are resolved by Rust.
Object.defineProperty(Record,"sdk",{value:Object.freeze({
  Operation,CollectorReceiver,BaseRegistry,aggregatorRegistry,makeAggregators,mapInitial,mapCombine,mapSquish,
  Record,clearSortCache,Executor,transformCode,KeyGroups,KeySpec,findKey,setKey,NoSuchKeyError,clearKeySpecCaches
})});
import {Socket} from "node:net";
import {createInterface} from "node:readline";
import {once} from "node:events";

// Keep user output separate from protocol frames. Respect pipe backpressure
// for large records, and stop reading on the first exception.
const write=process.stdout.write.bind(process.stdout);
async function send(data: unknown) {
  if (!write("\x1eRECS\t"+JSON.stringify(data)+"\n")) await once(process.stdout,"drain");
}
// A plugin is explicitly supplied user code. Supply its imports from the
// bundled SDK so an installed recs does not need a TypeScript source tree.
async function plugin(path:string, args:string[], inspect:boolean) {
  const {registerHooks}=await import("node:module");
  if (!registerHooks) throw Error("TypeScript plugins require Node 22.15 or later");
  const sdk=(Record as any).sdk;
  (globalThis as any).__recsSDK=sdk;
  const source="export const {"+Object.keys(sdk).join(",")+"}=globalThis.__recsSDK";
  registerHooks({resolve(specifier,context,next){
    if (/(^|\/)src\/(Operation|Record|Aggregator|BaseRegistry|KeySpec|KeyGroups)\.[jt]s$/.test(specifier.replaceAll("\\","/")))
      return {url:"data:text/javascript,"+encodeURIComponent(source),shortCircuit:true};
    return next(specifier,context);
  }});
  const mod=await import(pathToFileURL(path).href);
  const factory=mod.factory??(mod.default?((next:any)=>new mod.default(next)):null);
  if (inspect) {
    await send({plugin:!!factory,documentation:mod.documentation});
    return;
  }
  if (!factory) throw Error("Module does not export a recs operation");
  const next=new CollectorReceiver();
  const op=factory(next);
  await op.init(args);
  await send({});
  return async (q:any)=>{
    if (q.phase==="post") await op.finish();
    else await op.acceptRecord(new Record(q.r));
    await send({output:next.records.splice(0)});
  };
}
async function main() {
  const fd=process.env.RECS_REQUEST_FD;
  delete process.env.RECS_REQUEST_FD;
  const input=fd ? new Socket({fd:Number(fd), readable:true, writable:false}) : process.stdin;
  const lines=createInterface({input,crlfDelay:Infinity});
  const methods=new Map<string,Function>();
  let paths:(string|[number])[][]=[];
  const states=new Map<number,object>();
  let operation;
  for await(const text of lines){
    const q=JSON.parse(text);
    if (operation) {await operation(q);continue;}
    if (q.mode==="plugin" || q.mode==="inspect"){
      operation=await plugin(q.imports,q.args,q.mode==="inspect");
      continue;
    }
    if (!methods.size){
      for (const phase of ["pre","code","post"]) {
        const code=q.mode==="aggregate"?(q[phase]?autoReturn(q[phase]):""):phase!=="code"?q[phase]:
          q.mode==="xform"||q.mode==="annotate"?q.code+"\n;return r;":
          q.mode==="join"?q.code+"\n;return d;":autoReturn(q.code);
        // The parameters serve every mode. A block lets a snippet declare
        // its own d, i, A, B, filename, $a or $b, as in TypeScript.
        methods.set(phase,new Function("r","$line","$filename","state","__F","push_input","push_output",
          "B","A","filename","d","i","Record","$a","$b",code?"{"+code+"\n}":code));
      }
      await send({});continue;
    }
    if(q.release){states.delete(q.release);await send({});continue;}
    const scope=q.scope??0;
    if(!states.has(scope))states.set(scope,{});
    paths=q.paths??paths;
    const r=new Record(q.r),output:any[]=[],input:any[]=[];
    let suppress=0,printed="";
    const access=(i:string|symbol,put:boolean,v?:unknown)=>{
      let o:any=r.dataRef();
      const parts=paths[Number(i)];
      for(let j=0;j<parts.length;j++){
        const part=parts[j], k=Array.isArray(part)?part[0]:part;
        if(!put){o=o?.[k];continue;}
        if(j===parts.length-1){
          Object.defineProperty(o,k,{value:v,writable:true,enumerable:true,configurable:true});return true;
        }
        if(!Object.hasOwn(o,k)||o[k]==null||typeof o[k]!=="object")
          Object.defineProperty(o,k,{value:Array.isArray(parts[j+1])?[]:{},writable:true,enumerable:true,configurable:true});
        o=o[k];
      }
      return o;
    };
    const accessor=new Proxy(Object.create(null),{
      get:(_,i)=>access(i,false),set:(_,i,v)=>access(i,true,v)
    });
    const asRecords=(rows:any[])=>rows?.map(v=>new Record(v))??[];
    process.stdout.write=((chunk:any)=>{printed+=String(chunk);return true;}) as any;
    const value=methods.get(q.phase)!(r,q.line,q.filename,states.get(scope),accessor,
      (...a:any[])=>{suppress=1;input.push(...a)},(...a:any[])=>{suppress=1;output.push(...a)},
      asRecords(q.before),asRecords(q.after),q.filename,r.dataRef(),q.other,Record,q.a,q.b);
    process.stdout.write=write as any;
    await send({r,value,truth:Number(!!value),output,input,suppress,printed});
  }
}
main().catch(e=>{console.error(e.message);process.exit(1);});
