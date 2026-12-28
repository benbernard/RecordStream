// Adapt upstream JS test interfaces to stdin, stdout and the trace of the
// isolated executable. No legacy implementation is imported in this process.
export class Record {
  constructor(public data:any={}) {}
  get(key:string){return this.data[key]}
  toJSON(){return this.data}
}
function invoke(args:string[], input:Record[]) {
  const run=Bun.spawnSync([process.env.RECS_BINARY!,"--ts",...args],{
    stdin:Buffer.from(input.map(r=>JSON.stringify(r)+"\n").join("")),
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
  acceptRecord(r:Record){this.records.push(r)}
  finish(){
    const {lines}=invoke([this.command,...this.args],this.records);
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
