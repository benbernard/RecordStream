// Test-only bridge from the original Bun API assertions to the Rust editor.
// Only the JS Record data class comes from the shipped snippet SDK.
import {Record} from "./sdk.js";
export {Record};
import {unit} from "./units.ts";
import {join} from "node:path";
const wire=(x:any)=>JSON.parse(JSON.stringify(x,(_k,v)=>v instanceof Map?Object.fromEntries(v):v instanceof Set?[...v]:v));
const call=(m:string,...a:any[])=>unit("explorer."+m,...wire(a));
function result(v:any){
  if(!v)return undefined;
  v.records=v.records.map((r:any)=>new Record(r));
  return v;
}
function hydrate(s:any){
  for(const k of ["stages","inputs","forks"])s[k]=new Map(Object.entries(s[k]));
  for(const input of s.inputs.values()){
    if(input.source?.records)input.source.records=input.source.records.map((v:any)=>new Record(v));
  }
  if(s.cache){
    s.cache=new Map(Object.entries(s.cache).map(([k,v])=>[k,result(v)]));
    s.cacheConfig.pinnedStageIds=new Set(s.cacheConfig.pinnedStageIds);
    for(const key of ["undoStack","redoStack"])for(const entry of s[key])hydrate(entry.snapshot);
  }
  return s;
}
const slim=(s:any)=>({...s,undoStack:[],redoStack:[]});
const model=(s:any)=>({...slim(s),inputs:new Map(),cache:new Map()});
export const [MAX_UNDO_ENTRIES,undoable]=call("constants");
export const UNDOABLE_ACTIONS=new Set(undoable);
export const createInitialState=(overrides?:any)=>({...hydrate(call("initial")),...overrides});
export const extractSnapshot=(s:any)=>hydrate(call("snapshot",slim(s)));
export const describeAction=(a:any)=>call("describe",a);
export function pipelineReducer(s:any,a:any){
  // Omit immutable prior entries from IPC. Only undo/redo consume them.
  const history=["UNDO","REDO"].includes(a.type);
  const state=call("reduce",history?s:slim(s),a);
  if(state===null)return s;
  const next=hydrate(state);
  if(!history){
    next.undoStack=[...s.undoStack,...next.undoStack].slice(-MAX_UNDO_ENTRIES);
    if(!UNDOABLE_ACTIONS.has(a.type))next.redoStack=s.redoStack;
  }
  return next;
}
export const getActivePath=(s:any)=>call("path",model(s)).map((id:string)=>s.stages.get(id)).filter(Boolean);
export const getEnabledStages=(s:any)=>getActivePath(s).filter((v:any)=>v.config.enabled);
export const getCursorStage=(s:any)=>s.stages.get(s.cursorStageId);
export const getStageOutput=(s:any,id:string)=>result(call("output",slim(s),id));
export const getCursorOutput=(s:any)=>getStageOutput(s,s.cursorStageId);
export const getDownstreamStages=(s:any,id:string)=>call("getDownstreamStages",model(s),id).map((k:string)=>s.stages.get(k));
export const isDownstreamOfError=(s:any,id:string)=>call("isDownstreamOfError",model(s),id);
export const getTotalCacheSize=(s:any)=>call("total",slim(s));
export const getStageDelta=(s:any,id:string)=>call("delta",slim(s),id)??undefined;
export const getStageKind=(n:string)=>call("kind",n);
export const shellEscape=(arg:string)=>call("escape",arg);
export const exportAsChainCommand=(s:any)=>call("export",slim(s),null,"chain");
export const exportAsPipeScript=(s:any,i:any)=>call("export",slim(s),i,"script");
export const exportAsOneLiner=(s:any,i:any)=>call("export",slim(s),i,"one");
export const isNativeFormat=(p:string)=>call("detect",p)===true;
export const detectInputOperation=(p:string)=>{const d=call("detect",p);return d===true?null:d;};
export const fuzzyMatch=(q:string,t:string)=>{const score=call("match",q,t);return {score,matches:score!==0};};
export function fuzzyFilter(items:any[],q:string,fn:Function,o?:any){
  if(!q)return items;
  return call("rank",q,items.map(v=>[o?.getName?.(v)??"",fn(v)]),o?.minScore??0).map((i:number)=>items[i]);
}
export class SessionManager{
  constructor(public baseDir:string){}
  sessionDir(id:string){return join(this.baseDir,id)}
  api(method:string,...args:any[]){
    const reply=call("session."+method,this.baseDir,...args);
    if(reply?.error)throw Error(reply.error);
    return reply;
  }
  hydrate(s:any){return hydrate(this.api("hydrate",s))}
  async save(s:any){this.api("save",s)}
  async saveAs(s:any,n:string){return this.api("saveAs",s,n)}
  async rename(id:string,n:string){this.api("rename",id,n)}
  async list(){return this.api("list")}
  async load(id:string){return this.api("load",id)}
  async clean(age?:number){return this.api("clean",age)}
  async delete(id:string){this.api("delete",id)}
  async findByInputPath(path:string){return this.api("findByInputPath",path)}
  async verifyInputFiles(s:any){return this.api("verifyInputFiles",s)}
}
export class SessionCacheStore extends SessionManager{
  get cacheDir(){return join(this.baseDir,"cache")}
  async init(){this.api("init")}
  async readCache(m:any){return result(this.api("readCache",m))}
  async writeCache(r:any){return this.api("writeCache",r)}
  async writeAllCaches(c:any){return this.api("writeAllCaches",c)}
  async removeCache(i:string,s:string){this.api("removeCache",i,s)}
  async clearAll(){this.api("clearAll")}
}
export const getStagePath=(s:any,id:string)=>call("ancestors",model(s),id);
export const loadInputRecords=async(input:any)=>call("loadInput",input).map((r:any)=>new Record(r));
function execute(s:any,id:string,cache=s.cache){
  const reply=call("execute",{...slim(s),cache},id);
  if(reply.error)throw Error(reply.error);
  for(const [key,item] of Object.entries(reply.cache))cache.set(key,result(item));
  return cache.get(s.activeInputId+":"+id);
}
export async function executeToStage(s:any,id:string,o?:any){
  const cache=o?.workingCache??s.cache;
  const k=s.activeInputId+":"+id;
  // Keep cached rows on the receiving side when looking up an existing entry.
  if(cache.has(k)){
    const header={...cache.get(k),records:[],lines:[]};
    const probe={...model(s),inputs:new Map([[s.activeInputId,{source:{kind:"stdin-capture",records:[]}}]]),cache:new Map([[k,header]])};
    if(execute(probe,id).computedAt===header.computedAt)return cache.get(k);
  }
  return execute(s,id,cache);
}
export class InterceptReceiver{
  records:Record[]=[]; lines:string[]=[];
  get fieldNames(){return new Set(call("intercept",this.records).fieldNames)}
  get recordCount(){return this.records.length}
  acceptRecord(row:Record){this.records.push(row.clone());return true}
  acceptLine(line:string){this.lines.push(line);return true}
  finish(){}
}
export function createOperation(name:string,args:string[],next:InterceptReceiver){
  const records:Record[]=[];
  return {acceptRecord(r:Record){records.push(r);return true},finish(){
    const s=createInitialState(),id="op";
    s.inputs.set(s.activeInputId,{source:{kind:"stdin-capture",records}});
    s.stages.set(id,{id,parentId:null,config:{operationName:name,args,enabled:true}});
    const r=execute(s,id);
    for(const row of r.records)next.acceptRecord(row);
    for(const line of r.lines)next.acceptLine(line);
    next.finish();
  }};
}
export const analyzeFields=(r:any)=>call("schema",r);
export const inferType=(v:any)=>call("inferType",v);
export const computeColumnWidths=(f:any,r:any)=>call("widths",f,r);
export const flattenRecord=(r:any,c:any)=>call("tree",r,c);
export function AddStageModal(props:any){
  return computeColumnWidths(props.fieldNames??[],props.records??[]);
}
export function createAutoSave(manager:SessionManager,options:any){
  let timer:any,latest:any,dirty=false;
  const saveNow=async(state:any)=>{
    clearTimeout(timer);dirty=false;
    await manager.save(state);
  };
  const flush=()=>{if(dirty)void saveNow(latest)};
  const interval=setInterval(flush,options.intervalMs);
  return {saveNow,onAction(a:any,s:any){
    latest=s;
    if(UNDOABLE_ACTIONS.has(a.type)){
      dirty=true;clearTimeout(timer);timer=setTimeout(flush,options.debounceMs);
    }
  },dispose(){clearTimeout(timer);clearInterval(interval)}};
}
export class CacheManager{
  items={};
  constructor(public config:any,public dir?:string){}
  static get SPILL_THRESHOLD_BYTES(){return call("cache.threshold",{},null,null,[])[1]}
  api(m:string,...args:any[]){
    const [items,value]=call("cache."+m,this.items,this.config,this.dir,args);
    this.items=items;
    return value;
  }
  updateConfig(config:any){this.config=config;this.api("updateConfig")}
  get size(){return this.api("size")}
  get memoryUsageBytes(){return this.api("memory")}
  put(r:any){this.api("put",r)}
  get(i:string,s:string){return this.api("get",i,s)??undefined}
  has(i:string,s:string){return this.api("has",i,s)}
  clear(){this.api("clear")}
  computeCacheKey(...args:any[]){return this.api("key",...args)}
  invalidateStage(id:string){this.api("invalidateStage",id)}
  invalidateCascade(...args:any[]){this.api("invalidateCascade",...args)}
  fromMap(m:any){this.api("fromMap",m)}
  toMap(){return new Map(Object.entries(this.items))}
}
const vim=(cmd:string)=>(...args:any[])=>call("vim."+cmd,...args);
export const initialState=vim("initial"),processInput=vim("input"),charClass=vim("class");
export const findNextWordStart=vim("w"),findPrevWordStart=vim("b"),findNextWORDStart=vim("W"),findPrevWORDStart=vim("B");
export const findCharForward=vim("f"),findCharBackward=vim("F"),findWordEnd=vim("e"),findPrevWordEnd=vim("ge");
