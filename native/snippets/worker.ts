// Build with bun build --target=node --outfile=native/snippets/worker.js native/snippets/worker.ts
import {Record} from "../../src/Record.ts";
import {autoReturn} from "../../src/Executor.ts";
import {createInterface} from "node:readline";
import {writeSync} from "node:fs";

const send = (data:unknown) => {
  const raw=Buffer.from(JSON.stringify(data)+"\n");
  for(let pos=0;pos<raw.length;)pos+=writeSync(1,raw,pos);
};
async function main() {
  const lines=createInterface({input:process.stdin,crlfDelay:Infinity});
  let fn:Function|undefined,mode="",paths:(string|[number])[][]=[];
  const state={};
  for await(const text of lines){
    const q=JSON.parse(text);
    if(!fn){
      mode=q.mode;
      const code=mode==="xform"||mode==="annotate"?q.code+"\n;return r;":autoReturn(q.code);
      fn=new Function("r","$line","$filename","state","__F","push_input","push_output","$B","$A",code);
      send({});continue;
    }
    paths=q.paths??paths;
    const r=new Record(q.r),output:any[]=[],input:any[]=[];
    let suppress=0;
    const access=(i:string|symbol,put:boolean,v?:unknown)=>{
      let o:any=r.dataRef();
      const parts=paths[Number(i)];
      for(let j=0;j<parts.length;j++){
        const part=parts[j], k=Array.isArray(part)?part[0]:part;
        if(!put){o=o?.[k];continue;}
        if(j===parts.length-1){o[k]=v;return true;}
        o=o[k]??=(Array.isArray(parts[j+1])?[]:{});
      }
      return o;
    };
    const accessor=new Proxy(Object.create(null),{
      get:(_,i)=>access(i,false),set:(_,i,v)=>access(i,true,v)
    });
    const value=fn(r,q.line,q.filename,state,accessor,(...a:any[])=>input.push(...a),
      (...a:any[])=>{suppress=1;output.push(...a)},q.before,q.after);
    send({r,value,truth:Number(!!value),output,input,suppress});
  }
}
main().catch(e=>{console.error(e.message);process.exitCode=1;});
