"use strict";
const path=require("node:path");
const fs=require("node:fs");
const crypto=require("node:crypto");
const assert=require("node:assert/strict");
const {Client}=require("../editors/vscode/client");
const [binary,folder,home]=process.argv.slice(2);
const dest=path.join(folder,"from-sdk.txt");
(async()=>{
 let first;
 const client=new Client(binary,folder,{home});
 try{
  await assert.rejects(client.request("state"),e=>e.code===-32002);
  await assert.rejects(client.request("hello",{version:900}),e=>e.code===-32602);
  const meta=await client.hello();
  assert(meta.capabilities.includes("run.answer"));
  await assert.rejects(client.request("settings.save"),e=>e.code===-32601);
  const f=await client.request("preview",{path:"unicode.txt"});
  const ref={path:"unicode.txt",sha256:f.sha256,start:2,end:2,start_character:1,end_character:5,
    diagnostics:[{message:"DIAG_LOCAL_ONLY",severity:"warning",line:2,character:3}]};
  const invalid=await client.run({references:[{...ref,end_character:4}],prompt:"bad column"});
  assert.equal(invalid.status,"failed");assert.match(invalid.error.message,/surrogate pair/);
  const stale=await client.run({references:[{...ref,sha256:"a".repeat(64)}],prompt:"stale"});
  assert.equal(stale.status,"failed");assert.match(stale.error.message,/stale_reference/);
  console.log("PASS handshake, version, isolated methods, rejected stale hash and half-surrogate");
  const events=[];
  const result=await client.run({references:[ref],prompt:"editor selection check"},{
    onStart:r=>{first=r;},onEvent:e=>events.push(e),
    onInput:async p=>{
      assert.equal(p.kind,"approval");
      assert(!fs.existsSync(dest));
      assert.deepEqual(p.data.proposed[0].preview,{original:"",modified:"reversible\n"});
      await assert.rejects(client.answer(first.id,"invalid","yes"),/expired/);
      return "yes";
    }
  });
  assert.equal(result.status,"completed");assert.equal(result.message,"SDK_FINISHED");
  assert.equal(fs.readFileSync(dest,"utf8"),"reversible\n");
  assert(events.some(e=>e.kind==="tool.completed"&&e.data.success));
  const page=await client.request("run.events",{id:first.id,after:0});
  assert.equal(page.result.thread_id,result.thread_id);
  assert.deepEqual(page.events.map(e=>e.event_id),events.map(e=>e.event_id));
  let prior=events.at(-3).seq;
  const tail=[];
  for await (const p of client.pages(first.id,{after:prior}))tail.push(...p.events);
  assert.deepEqual(tail.map(e=>e.event_id),events.slice(-2).map(e=>e.event_id));
  first=result.thread_id;
  console.log("PASS approval request identity, original and modified snapshots, file and live replay");
  const cancel=new AbortController();
  const stopped=await client.run({prompt:"cancel while pending"},{signal:cancel.signal,onInput:()=>{cancel.abort();return "yes";}});
  assert.equal(stopped.status,"cancelled");
  assert(!fs.existsSync(path.join(folder,"cancelled.txt")));
  console.log("PASS abort signal interrupts a pending edit without writing");
 }finally{await client.close();}
 const next=new Client(binary,folder,{home});
 try{
   await next.hello();
   const trace=await next.request("trace",{id:first});
   assert(!JSON.stringify(trace).includes("DIAG_LOCAL_ONLY"));
   const start=trace.events.find(e=>e.kind==="tool.started");
   const end=trace.events.find(e=>e.kind==="tool.completed");
   assert.equal(end.causation_id,start.event_id);
   assert.equal(trace.events[0].data.references[0].diagnostics,1);
   const history=await next.request("session.history",{id:first});
   assert(history.messages.some(m=>m.text==="SDK_FINISHED"));
   const r=await next.run({session:first,prompt:"resume after process loss"});
   assert.equal(r.thread_id,first);assert.equal(r.message,"SDK_RESUMED");
   console.log("PASS causal trace, diagnostic minimization, durable history/resume in new process");
   console.log(JSON.stringify({thread:first,sha256:crypto.createHash("sha256").update(fs.readFileSync(dest)).digest("hex")}));
 }finally{await next.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
