// Injected into an isolated copy of the upstream tests by collect_ts.py.
// Observe original operations without replacing any of their implementations.
import { appendFileSync, readFileSync } from "node:fs";
import { basename } from "node:path";

let current: any, inside = 0;
const cases = new Map<any, any>();
export function register(source: string, test: any) {
  return (name: string, fn: any, ...args: any[]) => test(name, async () => {
    current = {source, name, runs: []};
    cases.clear();
    await fn();
    for (const [op, item] of cases) {
      if (op.next?.records?.length) item.records = op.next.records.map((r: any) => r.toJSON());
      if (op.next?.lines?.length) item.text = op.next.lines.map((l: string) => l + "\n").join("");
      if (op.exitValue) item.status = op.exitValue;
    }
    appendFileSync(process.env.CAPTURE!, JSON.stringify(current) + "\n");
    current = undefined;
  }, ...args);
}

export function attach(op: any) {
  if (!current || inside) return;
  for (const method of ["init","acceptRecord","acceptLine","processLine","parseContent","parseXml","loadDbRecords","feedRecords","finish"]) {
    const original = op[method];
    if (!original) continue;
    op[method] = function (...args: any[]) {
      if (!current || inside) return original.apply(this,args);
      if (method === "init") {
        const argv = args[0].slice();
        const name = basename(current.source).split(/[.-]/)[0]!;
        const entry: any = {args:[name,...argv],input:""};
        if (name === "join") {
          const file = argv.find((s: string) => s.endsWith(".jsonl"));
          if (file) {
            entry.db=readFileSync(file,"utf8").trimStart();
            entry.args[entry.args.indexOf(file)]="join.jsonl";
          }
        }
        const secret = entry.args.indexOf("--password");
        if (secret >= 0) entry.args[secret+1]="REDACTED";
        cases.set(this,entry);
        current.runs.push(entry);
      }
      const entry=cases.get(this);
      if (entry) {
        switch(method) {
          case "loadDbRecords":for (const r of args[0]) entry.db+=JSON.stringify(r.toJSON())+"\n";break;
          case "acceptRecord":entry.input+=JSON.stringify(args[0].toJSON())+"\n";break;
          case "feedRecords":for (const r of args[0]) entry.input+=JSON.stringify(r.toJSON())+"\n";break;
          case "acceptLine":case "processLine":entry.input+=args[0]+"\n";break;
          case "parseContent":case "parseXml":entry.input+=args[0];break;
          case "finish":entry.finished=true;break;
        }
      }
      inside++;
      try {
        const result=original.apply(this,args);
        if (result instanceof Promise)
          return result.catch(e => { if (entry) entry.error=method; throw e; });
        return result;
      } catch(e) {
        if (entry) entry.error=method;
        throw e;
      } finally {inside--;}
    };
  }
}
export function recordAggregate(spec:string,records:any[],result:any) {
  current.runs.push({args:["collate","-a","result="+spec],input:records.map(r=>JSON.stringify(r.toJSON())+"\n").join(""),records:[{result}],finished:true});
  return result;
}
export function recordDeaggregate(spec:string,record:any,result:any[]) {
  current.runs.push({args:["decollate","-d",spec],input:JSON.stringify(record.toJSON())+"\n",records:result.map(r=>r.toJSON()),finished:true});
  return result;
}

// The original alias tests ask the registry if the spelling is supported.
// Require each alias to parse and run on a real stream in the native suite.
export function has(registry:any, name:string){
  const args: {[name:string]:string}={
    split:",x,;,y",unarray:",x,v",unhash:",x,k,v",
    count:"",ct:"",firstrecord:"",lastrecord:"",recs:"",concatenate:",/,x",uconcatenate:",/,x",
    percentile:",50,x",correlation:",x,y",correl:",x,y",covar:",x,y",covariance:",x,y",
    ord2bivariate:",x,y",linearregression:",x,y",valuestokeys:",x,y",
  };
  const deagg=["split","unarray","unhash"].includes(name);
  const input=deagg?[{x:name==="split"?"a;b":name==="unhash"?{a:1}:[1,2]}]:[{x:1,y:3},{x:3,y:4},{x:5,y:7}];
  const spec=name+(args[name]??",x");
  current.runs.push({args:deagg?["decollate","-d",spec]:["collate","-a","result="+spec],
    registered:true,input:input.map(r=>JSON.stringify(r)+"\n").join(""),finished:true});
  return registry.has(name);
}
