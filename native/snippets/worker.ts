// Build with bun build --target=node --minify-syntax --outfile=native/snippets/worker.js native/snippets/worker.ts
import {Record,clearSortCache} from "../../src/Record.ts";
import {autoReturn,Executor,transformCode} from "../../src/Executor.ts";
import {KeyGroups} from "../../src/KeyGroups.ts";
import {KeySpec,findKey,setKey,NoSuchKeyError,clearKeySpecCaches} from "../../src/KeySpec.ts";
// Available to user JS only. CLI keys and {{...}} are resolved by Rust.
Object.defineProperty(Record,"sdk",{value:Object.freeze({
  Record,clearSortCache,Executor,transformCode,KeyGroups,KeySpec,findKey,setKey,NoSuchKeyError,clearKeySpecCaches
})});
import {createInterface} from "node:readline";
import {once} from "node:events";

// Keep user output separate from protocol frames. Respect pipe backpressure
// for large records, and stop reading on the first exception.
const write=process.stdout.write.bind(process.stdout);
async function send(data: unknown) {
  if (!write(JSON.stringify(data)+"\n")) await once(process.stdout,"drain");
}
async function main() {
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity});
  const methods=new Map<string,Function>();
  let paths:(string|[number])[][]=[];
  const states=new Map<number,object>();
  for await(const text of lines){
    const q=JSON.parse(text);
    if (!methods.size){
      for (const phase of ["pre","code","post"]) {
        const code=q.mode==="aggregate"?(q[phase]?autoReturn(q[phase]):""):phase!=="code"?q[phase]:
          q.mode==="xform"||q.mode==="annotate"?q.code+"\n;return r;":
          q.mode==="join"?q.code+"\n;return d;":autoReturn(q.code);
        methods.set(phase,new Function("r","$line","$filename","state","__F","push_input","push_output",
          "B","A","filename","d","i","Record","$a","$b",code));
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
