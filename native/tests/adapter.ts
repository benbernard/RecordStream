// Adapt upstream JS test interfaces to stdin, stdout and the trace of the
// isolated executable. No legacy implementation is imported in this process.
export class Record {
  static fromJSON(s:string){return new Record(JSON.parse(s))}
  constructor(public data:any={}) {}
  get(key:string){return this.data[key]}
  toJSON(){return this.data}
}
function invoke(args:string[], input:Record[], raw?:string) {
  const run=Bun.spawnSync([process.env.RECS_BINARY!,"--ts",...args],{
    stdin:Buffer.from(raw ?? input.map(r=>JSON.stringify(r)+"\n").join("")),
    stdout:"pipe", stderr:"pipe", timeout:10000
  });
  const err=run.stderr.toString();
  if (!err.includes("recs-backend=rust\n") || /recs-backend=(ts|perl)/.test(err))
    throw Error("Missing native engine trace");
  const lines=run.stdout.toString().split("\n");
  if(lines.at(-1)==="")lines.pop();
  const diagnostic=err.replace(/^recs-(?:backend|snippet)=.*\n/gm,"");
  if(run.exitCode && !(args[0]==="grep" && run.exitCode===1 && !diagnostic))
    throw Error(diagnostic);
  return {lines,engine:/recs-snippet=(\w+)/.exec(err)?.[1]};
}

export class CollectorReceiver {
  records:Record[]=[];
  acceptRecord(r:Record){this.records.push(r)}
  finish(){}
}
class Operation {
  args:string[]=[];
  records:Record[]=[];
  constructor(public next:any,public command:string){}
  init(args:string[]){this.args=args}
  filenames:string[]=[];
  filenameKey="";
  setFilenameKey(key:string){this.filenameKey=key}
  updateCurrentFilename(path:string){this.filenames.push(path)}
  acceptRecord(r:Record){
    if(this.filenames.length>0){
      const name=this.filenames.at(-1)!;
      if(!name.startsWith("tests/fixtures/"))appendFileSync(name,JSON.stringify(r)+"\n");
    }else this.records.push(r);
  }
  finish(){
    const flags=this.filenameKey?["--filename-key",this.filenameKey]:[];
    const {lines}=invoke([this.command,...flags,...this.args,...this.filenames],this.records);
    for (const line of lines){
      if(this.command==="eval")this.next.acceptLine(line);
      else this.next.acceptRecord(new Record(JSON.parse(line)));
    }
    this.next.finish();
  }
}
export class EvalOperation extends Operation {constructor(next:any){super(next,"eval")}}
export class GrepOperation extends Operation {constructor(next:any){super(next,"grep")}}
export class XformOperation extends Operation {constructor(next:any){super(next,"xform")}}
export class AssertOperation extends Operation {constructor(next:any){super(next,"assert")}}
export class GenerateOperation extends Operation {constructor(next:any){super(next,"generate")}}

class Runner {
  code="";
  mode="";
  constructor(public name:string){}
  init(code:string,options:any){this.code=code;this.mode=options.mode}
  executeRecord(r:Record){return this.executeBatch([r])[0]}
  executeBatch(input:Record[]){
    // Runner.eval returns the modified object, whereas the JS eval command
    // prints the return value. JS xform exposes that modified object.
    const op=this.name==="javascript" && this.mode==="eval"?"xform":this.mode;
    try{
      const {lines}=invoke([op,"--lang",this.name,this.code],input);
      const rows=lines.map(l=>JSON.parse(l));
      if(this.mode==="eval") return rows.map(record=>({record}));
      if(this.mode==="grep") {
        let pos=0;
        return input.map(r=>{
          const passed=pos<rows.length && Bun.deepEquals(r.toJSON(),rows[pos]);
          if(passed)pos++;
          return {passed};
        });
      }
      if(input.length!==1)throw Error("Need boundaries between multiple output groups");
      return [{records:rows}];
    }catch(e){return [{error:String(e)}]}
  }
  finish(){}
  shutdown(){}
}
export class JsSnippetRunner extends Runner {constructor(){super("javascript")}}
export class PythonSnippetRunner extends Runner {constructor(){super("python")}}
export class PerlSnippetRunner extends Runner {constructor(){super("perl")}}
export function createSnippetRunner(lang:string) {
  const {engine}=invoke(["grep","--lang",lang,"1"],[new Record()]);
  switch (engine) {
    case "node":return new JsSnippetRunner();
    case "perl":return new PerlSnippetRunner();
    case "python3":return new PythonSnippetRunner();
    default:throw Error("Missing snippet trace");
  }
}
export function isJsLang(lang:string){return createSnippetRunner(lang).name==="javascript"}

import {appendFileSync} from "node:fs";
export class FromDb extends Operation {
  constructor(next:any){super(next,"fromdb")}
  init(args:string[]){
    // Upstream constructors validate before finishing.
    if(!args.includes("--table")&&!args.includes("--sql"))invoke(["fromdb",...args],[]);
    super.init(args);
  }
}
export class InputStream{
  constructor(public rows:Record[]){}
  static fromString(text:string,more?:InputStream){
    const {lines}=invoke(["grep","--lang","fast","1"],[],text);
    return new InputStream([...lines.map(Record.fromJSON),...more?.rows??[]]);
  }
  getFilename(){return "STRING_INPUT"}
  getRecord(){return this.rows.shift()??null}
  toArray(){return this.rows}
  async *[Symbol.asyncIterator](){yield* this.rows}
}
export class OutputStream{
  writer:WritableStreamDefaultWriter<string>;
  constructor(stream:WritableStream<string>){this.writer=stream.getWriter()}
  static recordToString(r:Record){return invoke(["grep","--lang","fast","1"],[r]).lines[0]!}
  write(r:Record){return this.writer.write(OutputStream.recordToString(r)+"\n")}
  writeLine(s:string){
    const result=invoke(["eval","return r.get('value').replace(/\\n$/, '')"],[new Record({value:s})]);
    return this.writer.write(result.lines.join("\n")+"\n");
  }
  close(){return this.writer.close()}
}

// Feed the same records into the native clumper. The records aggregator
// preserves every membership and its order, including overlapping windows.
class Clumper {
  rows:Record[]=[];
  constructor(public spec:string){}
  acceptRecord(row:Record){this.rows.push(row)}
  streamDone(cb:any){
    const {lines}=invoke(["collate","-c",this.spec,"-a","group=records"],this.rows);
    for(const line of lines){
      const id=cb.clumperCallbackBegin({});
      for(const row of JSON.parse(line).group)cb.clumperCallbackPushRecord(id,new Record(row));
      cb.clumperCallbackEnd(id);
    }
  }
}
export class KeyPerfectClumper extends Clumper{constructor(key:string){super("keyperfect,"+key)}}
export class CubeKeyPerfectClumper extends Clumper{constructor(key:string){super("cubekeyperfect,"+key)}}
export class KeyAdjacentClumper extends Clumper{constructor(key:string){super("key,"+key)}}
export class KeyLRUClumper extends Clumper{constructor(key:string,n:string){super("keylru,"+key+","+n)}}
export class WindowClumper extends Clumper{constructor(n:string){super("window,"+n)}}
export const makeKeyPerfectInitialState=()=>({});
export const makeKeyAdjacentInitialState=makeKeyPerfectInitialState;
export const makeKeyLRUInitialState=makeKeyPerfectInitialState;
export const makeWindowInitialState=makeKeyPerfectInitialState;
export const clumperRegistry={has(name:string) {
  const param=name==="window"?"1":name==="keylru"?"x,2":"x";
  return invoke(["collate","-c",name+","+param,"-a","count"],[new Record({x:1})]).lines.length>0;
}};
