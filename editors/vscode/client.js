"use strict";
// Dependency-free Node client for CodeAgent's versioned, newline-delimited local RPC.
// One process owns its live requests. A cursor can reattach while that owner is alive.
// On process loss use the durable thread ID for history/resume, never retry a write.
const {spawn} = require("node:child_process");
const fs=require("node:fs");
const path=require("node:path");
const {randomUUID}=require("node:crypto");
const readline = require("node:readline");
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
function localArgs(local,profile) {
  if(!local)return ["serve","rpc"];
  if(profile)throw new Error("Choose a profile or a managed local model.");
  const file=(field,gguf=false)=>{
    const name=local[field];
    const absolute=typeof name==="string"&&path.isAbsolute(name)&&
      (process.platform!=="win32"||/^[a-z]:[\\/]/i.test(name))&&!name.includes("\0");
    if(!absolute||(gguf&&!/\.gguf$/i.test(name))||
       (!gguf&&process.platform==="win32"&&!/\.exe$/i.test(name)))throw new Error("Set a trusted absolute path in codeagent.local."+field);
    const resolved=fs.realpathSync.native(name);
    if(!fs.statSync(resolved).isFile())throw new Error("Expected a file for codeagent.local."+field);
    return resolved;
  };
  const device=local.device??"auto",context=local.context??16384;
  if(typeof device!=="string"||!/^[a-zA-Z0-9][a-zA-Z0-9._:-]{0,63}$/.test(device))throw new Error("Invalid codeagent.local.device");
  if(!Number.isInteger(context)||context<4096||context>131072)throw new Error("Invalid codeagent.local.context");
  const args=["local","--server",file("server"),"--model",file("model",true),"--device",device,"--context",String(context)];
  const reasoning=local.reasoningBudget??0;
  if(!Number.isInteger(reasoning)||reasoning<0||reasoning>2048)throw new Error("Invalid codeagent.local.reasoningBudget");
  if(reasoning)args.push("--reasoning-budget",String(reasoning));
  if(local.projector)args.push("--projector",file("projector",true));
  if(local.edit===true)args.push("--edit");
  return [...args,"rpc"];
}
class Client {
  constructor(binary, cwd, {home, profile, env, local} = {}) {
    const args = ["-C",cwd];
    if (home) args.push("--home",home);
    if (profile) args.push("--profile",profile);
    args.push(...localArgs(local,profile));
    this.loading=!!local;
    this.child = spawn(binary,args,{cwd,env,shell:false,windowsHide:true,stdio:["pipe","pipe","pipe"]});
    this.closed = false;
    this.next = 0;
    this.outstanding = new Map();
    this.stderr = "";
    this.child.stderr.setEncoding("utf8");
    this.child.stderr.on("data",s=>{ this.stderr=(this.stderr+s).slice(-1024); });
    this.input=readline.createInterface({input:this.child.stdout,crlfDelay:Infinity});
    this.input.on("line",line=>{
      let frame;
      try { frame=JSON.parse(line); }
      catch { this.fail(new Error("Malformed CodeAgent RPC response"));return; }
      const item=this.outstanding.get(frame.id);
      if(!item||frame.jsonrpc!=="2.0")return;
      this.outstanding.delete(frame.id);
      clearTimeout(item.timeout);
      if(frame.error) item.reject(Object.assign(new Error(frame.error.message),{code:frame.error.code}));
      else item.resolve(frame.result);
    });
    this.child.stdin.on("error",e=>this.fail(e));
    this.child.on("error",e=>this.fail(e));
    this.exit=new Promise(resolve=>this.child.once("close",code=>{
      this.fail(new Error("CodeAgent exited ("+code+"). "+this.stderr));
      this.input.close();resolve(code);
    }));
  }
  fail(err) {
    if(this.closed)return;
    this.closed=true;
    for(const task of this.outstanding.values()){clearTimeout(task.timeout);task.reject(err);}
    this.outstanding.clear();
    this.child.stdin.end();
  }
  request(method,params={}) {
    if(this.closed||this.child.stdin.writableEnded)return Promise.reject(new Error("RPC connection closed"));
    const id=++this.next;
    const line=JSON.stringify({id,jsonrpc:"2.0",method,params})+"\n";
    if(Buffer.byteLength(line)>1048576)return Promise.reject(new Error("RPC input exceeds 1 MiB"));
    return new Promise((resolve,reject)=>{
      const timeout=setTimeout(()=>{this.outstanding.delete(id);reject(new Error("RPC timeout: "+method));},method==="hello"&&this.loading?300000:35000);
      this.outstanding.set(id,{resolve,reject,timeout});
      this.child.stdin.write(line,e=>{if(e)this.fail(e);});
    });
  }
  async hello(){
    const meta=await this.request("hello",{version:1});
    if(meta.version!==1||!meta.capabilities?.includes("run.events"))throw new Error("Unsupported CodeAgent protocol");
    this.loading=false;
    return meta;
  }
  cancel(id){return this.request("run.cancel",{id});}
  steer(id,prompt,turn_id){return this.request("run.steer",{id,prompt,turn_id});}
  queue(id,turn_id,prompt,request_id=randomUUID()){return this.request("run.queue",{id,turn_id,prompt,request_id});}
  withdraw(id,request_id){return this.request("run.dequeue",{id,request_id});}
  answer(id,request_id,answer){return this.request("run.answer",{id,request_id,answer});}
  async *pages(id,{after=0,signal,interval=120}={}){
    let stopped=false;
    const abort=()=>{if(!stopped){stopped=true;this.cancel(id).catch(()=>{});}};
    signal?.addEventListener("abort",abort,{once:true});
    if(signal?.aborted)abort();
    try {
      for(;;){
        const page=await this.request("run.events",{id,after});
        if(page.id!==id||page.cursor<after||page.cursor>page.latest)throw new Error("Invalid event cursor");
        after=page.cursor;
        yield page;
        if(page.result&&after===page.latest)return;
        if(after===page.latest)await delay(interval);
      }
    } finally {signal?.removeEventListener("abort",abort);}
  }
  async run(params,{onEvent,onInput,onStart,onGap,signal}={}){
    if(signal?.aborted)throw new Error("Cancelled before dispatch");
    const run=await this.request("run.start",params);
    try{
      onStart?.(run);
      for await (const p of this.pages(run.id,{signal})){
        if(p.gap)onGap?.(p.first);
        for(const event of p.events)await onEvent?.(event);
        if(p.result&&p.cursor===p.latest)return p.result;
        if(p.pending&&!signal?.aborted&&p.cursor===p.latest){
          if(!onInput)throw new Error("Interactive input required");
          const response=await onInput(p.pending);
          if(signal?.aborted)continue;
          if(response==null)await this.cancel(run.id);
          else await this.answer(run.id,p.pending.id,response);
        }
      }
    }catch(e){await this.cancel(run.id).catch(()=>{});throw e;}
    throw new Error("Missing terminal response");
  }
  async close(){
    if(!this.child.stdin.writableEnded)this.child.stdin.end();
    if(this.loading&&!this.closed)this.child.kill();
    return this.exit;
  }
}
module.exports={Client};
