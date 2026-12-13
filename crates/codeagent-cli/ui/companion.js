"use strict";
// This page has no owner RPC client. Even a copied access key is bound
// to one thread, a fixed set of operations and a monotonic expiry.
const $=s=>document.getElementById(s), key="codeagent.device";
const loadTheme=()=>document.documentElement.dataset.theme=matchMedia("(prefers-color-scheme:dark)").matches?"dark":"light";
loadTheme();
matchMedia("(prefers-color-scheme:dark)").onchange=loadTheme;
let invite=location.hash.slice(1);
history.replaceState(null,"",location.pathname);
if(invite)sessionStorage.removeItem(key);
let expiry,access=sessionStorage.getItem(key),closed=false,after=0,scrollEnd=false,turn,latest="",polling=false,timer,busy=false,online=false,grant;
const outcomes=new Map();
let tracked;
function showReceipt(){
 const row=outcomes.get(tracked);
 if(!row)return;
 $("outcome").textContent=row.accepted?"电脑已接收指令。":"未接收，请检查电脑上的当前任务。";
}
const ops={start:"任务已启动",turn:"开始处理",compact:"已压缩对话",tool:"调用工具",result:"工具已返回",finish:"运行结束",check:"验证结果",control:"收到设备指令",approval:"已处理审批",retry:"正在重试",worker:"子任务结束"};
const tools={read_file:"读取文件",edit_file:"修改文件",edit_files:"批量编辑",search_files:"搜索代码",list_dir:"查看目录",run_program:"执行程序",run_command:"执行命令",web_search:"搜索网页",web_fetch:"读取网页",verify:"检查项目",call_mcp_tool:"调用扩展",inspect_mcp:"查看扩展",search_memory:"查找记忆",read_skill_resource:"读取技能"};
const labels={completed:"已完成",passed:"已通过",failed:"未通过",cancelled:"已停止",interrupted:"已中断",timeout:"已超时",timed_out:"已超时",budget_exceeded:"已达预算"};
function render(title,sub,status=""){
 $("runTitle").textContent=title;$("runTitle").dataset.status=status;$("deviceNote").textContent=sub;
}
function end(title,note){
 closed=true;clearTimeout(expiry);clearTimeout(timer);sessionStorage.removeItem(key);access=null;invite=null;
 $("stream").hidden=$("actions").hidden=$("retry").hidden=$("leave").hidden=true;
 $("feed").replaceChildren();$("guidance").value="";$("deviceName").textContent="会话进度";render(title,note);
}
async function call(method,params={}){
 const res=await fetch("/companion-api",{method:"POST",credentials:"omit",redirect:"error",cache:"no-store",signal:AbortSignal.timeout(12000),
  headers:{"Content-Type":"application/json","Authorization":"Bearer "+(method==="exchange"?invite:access)},body:JSON.stringify({version:1,method,params})});
 if(res.status===403){end("连接已失效","链接可能已经使用、到期或被撤销。请从电脑重新创建链接。");throw Error("closed")}
 if(!res.ok)throw Error(res.status===409?"conflict":"offline");
 return (await res.json()).result;
}
function time(value){
 const d=new Date(value);
 return Number.isFinite(d.getTime())?d.toLocaleTimeString("zh-CN",{hour12:false}):"";
}
function record(e){
 const el=document.createElement("li"),label=document.createElement("span"),when=document.createElement("time");
 const ok=e.success??e.accepted;
 const fail=ok===false||e.status&&!["completed","passed"].includes(e.status);
 let main=ops[e.kind];
 if(e.kind==="tool")main=tools[e.tool]||"调用工具";
 else if(e.kind==="result")main=(tools[e.tool]||"工具")+(ok===false?"失败":"完成");
 else if(e.kind==="finish")main="任务"+(labels[e.status]||"已结束");
 else if(e.status)main+=" · "+(labels[e.status]||"已结束");
 if(e.kind==="finish")latest=e.status;
 if(e.kind==="control"&&e.control_id){
   outcomes.set(e.control_id,e);
   if(outcomes.size>128)outcomes.delete(outcomes.keys().next().value);
   showReceipt();
 }
 if(e.kind==="start"){latest="";$("outcome").textContent=""}
 el.dataset.status=fail?"error":ok===true||e.status==="completed"?"ok":"";
 label.textContent=main;when.textContent=time(e.time);el.append(label,when);
 $("feed").prepend(el);
 if($("feed").children.length>80){$("feed").lastChild.remove();scrollEnd=true}
}
function controls(){
 const canCancel=!!turn&&grant?.cancel,canGuide=!!turn&&grant?.can_steer;
 $("actions").hidden=closed||!online||(!canCancel&&!canGuide);
 $("cancel").hidden=!canCancel;
 $("guidance").hidden=$("steer").hidden=!canGuide;
 $("steer").disabled=busy||!$("guidance").value.trim();
 $("cancel").disabled=busy;
}
async function poll(){
 if(polling||closed)return;
 polling=true;clearTimeout(timer);
 let next=2000;
 try{
  if(invite){
   const v=await call("exchange");
   if(closed)return;
   access=v.access;sessionStorage.setItem(key,access);invite=null;
  }
  if(!access)return end("需要一次性链接","在电脑上打开会话菜单，选择「连接设备」。");
  const data=await call("events",{after});
  if(closed)return;
  online=true;turn=data.turn;grant={...data.grant,can_steer:data.can_steer};
  clearTimeout(expiry);
  expiry=setTimeout(()=>end("授权已到期","如需继续，请从电脑重新创建链接。"),(grant.remaining+1)*1000);
  $("leave").hidden=$("stream").hidden=false;$("retry").hidden=true;
  if(after===0)$("feed").replaceChildren();
  data.events.forEach(record);after=data.cursor;scrollEnd||=data.earlier;
  $("earlier").hidden=!scrollEnd;
  $("deviceName").textContent=grant.name+" · 会话进度";
  const left=grant.remaining<60?grant.remaining+" 秒":Math.ceil(grant.remaining/60)+" 分钟";
  const scope=[grant.cancel?"可停止":"",grant.steer?"可追加指令":""].filter(Boolean).join(" · ")||"只读";
  render(turn?"正在执行":labels[latest]||"当前空闲",scope+" · 剩余 "+left,turn?"running":latest);
  $("fresh").textContent=time(Date.now())+" 更新";
  controls();
  next=after<data.latest?10:turn?1000:2000;
 }catch(e){
  if(closed)return;
  online=false;controls();$("retry").hidden=false;
  if(e.message==="conflict"&&after>0){after=0;latest="";scrollEnd=false;next=500;}
  render("电脑暂时离线","正在重连。下方保留上次同步的进度。"); 
 }finally{polling=false;if(!closed)timer=setTimeout(poll,next)}
}
async function command(op){
 if(busy||closed||!online||!turn)return;
 const target=turn;
 if(op==="cancel"&&!confirm("停止电脑上的当前任务？"))return;
 const args={turn:target,request_id:crypto.randomUUID()};
 if(op==="steer")args.prompt=$("guidance").value.trim();
 busy=true;controls();
 try{
   const ack=await call(op,args);tracked=ack.control_id;
   if(op==="steer"&&$("guidance").value.trim()===args.prompt)$("guidance").value="";
   $("outcome").textContent="指令已排队，请等待电脑确认。";showReceipt();
 }catch(e){
   $("outcome").textContent=e.message==="conflict"?"当前轮次或授权已改变，指令未执行。":"结果暂时未知，请先在电脑上核实。";
 }finally{busy=false;controls();poll()}
}
$("retry").onclick=poll;
$("guidance").oninput=controls;
$("cancel").onclick=()=>command("cancel");
$("steer").onclick=()=>command("steer");
$("leave").onclick=async()=>{
 if(!confirm("结束本次设备授权？"))return;
 try{await call("disconnect");end("已断开","本次授权已结束。")}catch{if(!closed)end("已清除此设备的连接","电脑未确认撤销，请在电脑上检查授权。")}
};
addEventListener("online",poll);
document.addEventListener("visibilitychange",()=>{if(!document.hidden)poll()});
poll();
