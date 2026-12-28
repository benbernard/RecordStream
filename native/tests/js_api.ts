// Transpile the original assertions as user JS, using the SDK inside the
// binary. No operation or helper module from the checkout is loaded at runtime.
import {readFileSync, writeFileSync, mkdtempSync, copyFileSync, rmSync} from "node:fs";
import {tmpdir} from "node:os";
import {resolve} from "node:path";
const transpiler=new Bun.Transpiler({loader:"ts",target:"node"});
const harness=String.raw`
const {Operation,CollectorReceiver,BaseRegistry,aggregatorRegistry,makeAggregators,mapInitial,mapCombine,mapSquish,Record,clearSortCache,Executor,transformCode,KeyGroups,KeySpec,findKey,setKey,NoSuchKeyError,clearKeySpecCaches}=sdk;
const assert=process.getBuiltinModule("node:assert/strict");
const names=[],results=[];
let setup=[];
function describe(label,fn){
  const length=setup.length;
  names.push(label);fn();names.pop();setup.length=length;
}
function beforeEach(fn){setup.push(fn)}
function test(label,fn){
  const result={case:[...names,label].join(" > "),error:""};
  try{
    for(const hook of setup)hook();
    if(fn()?.then)throw Error("async test requires an async harness");
  }catch(e){result.error=String(e.message||e)}
  results.push(result);
}
function expect(value){
  return {
    toBe:expected=>assert.strictEqual(value,expected),
    toEqual:expected=>assert.deepStrictEqual(value,expected),
    toBeInstanceOf:ctor=>assert(value instanceof ctor),
    toBeUndefined:()=>assert.strictEqual(value,undefined),
    toBeNull:()=>assert.strictEqual(value,null),
    toBeLessThan:other=>assert(value<other),
    toBeGreaterThan:other=>assert(value>other),
    toContain:item=>assert(value.includes(item)),
    toThrow:expected=>{if(typeof expected==="string")
        assert.throws(value,e=>e.message.includes(expected));
      else assert.throws(value,expected)},
    not:{toContain:item=>assert(!value.includes(item)),toBe:expected=>assert.notStrictEqual(value,expected)}
  };
}
`;
const tmp=mkdtempSync(tmpdir()+"/recs-api-");
try{
  const reports:any[]=[];
  copyFileSync(resolve(process.env.RECS_BINARY??"native/target/release/recs"),tmp+"/recs");
  const env={PATH:tmp,HOME:tmp,RECS_SNIPPET_NODE:Bun.which("node")!,RECS_TRACE_BACKEND:"1"};
  for(const suite of ["Record","KeySpec","KeyGroups","Executor","Operation","Aggregator"]){
    const source="tests/"+suite+".test.ts";
    const text=readFileSync(source,"utf8").replace(/^import [\s\S]*?;$/gm,"");
    const js=transpiler.transformSync(text);
    const program=Buffer.from(harness+js+"\nreturn results;").toString("base64");
    // Keep literal {{...}} inside the program opaque to CLI interpolation.
    const expr='return JSON.stringify(new Function("sdk", Buffer.from("'+program+'","base64").toString())(Record.sdk));';
    const p=Bun.spawnSync([tmp+"/recs","--ts","eval",expr],{env,cwd:tmp,stdin:Buffer.from("{}\n"),timeout:10000});
    if(p.exitCode || p.stderr.toString()!=="recs-backend=rust\nrecs-snippet=node\n")
      throw Error(source+" "+p.stderr.toString().slice(-430));
    const cases=JSON.parse(p.stdout.toString());
    if(cases.length!==[...text.matchAll(/^\s*test\(/gm)].length)throw Error("Missing tests in "+source);
    for(const item of cases){
      if(item.error)console.error(source,item.case,item.error);
      reports.push({source,...item,command:"eval"});
    }
  }
  if(process.argv[2])writeFileSync(process.argv[2],JSON.stringify(reports,null,2)+"\n");
  const passed=reports.filter(r=>!r.error).length;
  console.log(passed+"/"+reports.length+" JS SDK tests passed");
  if(passed!==reports.length)process.exitCode=1;
}finally{rmSync(tmp,{recursive:true,force:true})}
