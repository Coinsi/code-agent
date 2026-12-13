"use strict";
// Content in the host uses text nodes. An opt-in app runs only in a sandboxed, opaque child.
const $ = selector => document.querySelector(selector);
const $$ = selector => Array.from(document.querySelectorAll(selector));
const node = (name, cls = "", text) => {
  const e = document.createElement(name);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
const paths = {
  panel:"M4 3h16a1 1 0 0 1 1 1v16a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1ZM9 3v18",
  pen:"m14 5 5 5M4 20l5-1L21 7l-4-4L5 15ZM12 4H5a2 2 0 0 0-2 2v5m10 10h5a2 2 0 0 0 2-2v-6",
  search:"M17 10.5a6.5 6.5 0 1 1-13 0 6.5 6.5 0 1 1 13 0Zm-2 5 6 6",
  timer:"M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0ZM12 7v5l3 2",
  boxes:"M3 4h7v7H3zm0 11h7v6H3zm11 0h7v6h-7zM17 2l5 5-5 5-5-5z",
  archive:"M3 4h18v4H3zm2 4v12h14V8m-9 4h4",
  folder:"M3 5h6l2 2h10v12H3zM3 10h18",
  files:"M9 3h6l5 5v10H9zM15 3v5h5M5 7H4v14h11",
  brain:"M4 8c0-3 2-5 5-5h10v18H8a4 4 0 0 1-4-4ZM4 17q0-3 4-3h11M9 7h6m-6 3h4",
  gear:"M10 3h4l1 2.5 2 .9 2.5-1 2 3.4-2 2v2.5l2 2-2 3.4-2.5-1-2 .9L14 21h-4l-1-2.5-2-.9-2.5 1-2-3.4 2-2v-2.5l-2-2 2-3.4L7 6.4l2-.9ZM15.3 12a3.3 3.3 0 1 1-6.6 0 3.3 3.3 0 1 1 6.6 0",
  dots:"M5 12h.1M12 12h.1M19 12h.1",term:"M3 4h18v16H3ZM7 9l3 3-3 3m6 0h4",
  diff:"M3 4h18v16H3zM12 4v16M5.5 11h4m5 0h4m-2-2v4",
  branch:"M7 3v12m0 0a3 3 0 1 0 0 6 3 3 0 1 0 0-6Zm0 0q0-4 5-4t5-3m0-5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 1 1 0-5Z",
  plus:"M5 12h14M12 5v14",x:"M6 6l12 12M18 6 6 18",down:"m6 9 6 6 6-6",left:"m15 6-6 6 6 6",
  up:"M12 19V5m-7 7 7-7 7 7",enter:"M20 6v9H4m5-5-5 5 5 5",
  square:"M6 6h12v12H6Z",shield:"M12 3l8 3v5q0 6-8 10-8-4-8-10V6zM9 11l2 2 4-4",
  gauge:"M5 18a9 9 0 1 1 14 0ZM12 15l4-6",layers:"m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5",
  scan:"M9 4H4v5m11-5h5v5M4 15v5h5m6 0h5v-5M8 12l3 3 5-6",flask:"M9 3h6m-5 0v7L4 20h16l-6-10V3m-6 11h8",
  robot:"M6 7h12q3 0 3 3v7q0 2-2 2H5q-2 0-2-2v-7q0-3 3-3ZM12 7V3H9M8 12v2m8-2v2",
  list:"m3 6 2 2 4-5m3 3h9M3 13l2 2 4-5m3 3h9M3 20h5m4 0h9",
  copy:"M9 9h11v12H9zM5 16H3V3h12v2",check:"m5 12 5 5 9-10",undo:"M4 6v6h6M4 12q2-6 8-6 9 0 9 8 0 5-8 5",
  refresh:"M20 5v6h-6m6 0a8 8 0 1 0-1 6",book:"M12 6Q7 3 3 5v14q5-2 9 1 4-3 9-1V5q-4-2-9 1v14",
  clip:"m9 13 7-7a2 2 0 1 1 3 3L9 19a4 4 0 1 1-6-6L14 2M6 10l-2 2m3 9q4 2 7-1l7-7",
  message:"M4 4h16v13H9l-5 4z",image:"M3 4h18v16H3zM4 16l5-5 4 4 3-3 4 4M14 8h1",
  bolt:"M14 2 5 14h7l-2 8 9-12h-7z",trash:"M4 6h16m-14 0 1 15h10l1-15M9 6V3h6v3m-5 4v7m4-7v7"
};
function icon(name) {
  const ns="http://www.w3.org/2000/svg", svg=document.createElementNS(ns,"svg"), p=document.createElementNS(ns,"path");
  svg.setAttribute("viewBox","0 0 24 24"); svg.setAttribute("aria-hidden","true"); svg.classList.add("glyph");
  p.setAttribute("d",paths[name] || paths.message);
  if(name==="dots")p.setAttribute("stroke-width","3.5");
  if(name==="square")p.setAttribute("fill","currentColor");
  svg.append(p); return svg;
}
for(const e of $$("[data-icon]")) {
  e.prepend(icon(e.dataset.icon));
  if(e.title&&!e.hasAttribute("aria-label"))e.setAttribute("aria-label",e.title);
}
$("#expander").append(icon("down"));
const mobile=()=>matchMedia("(max-width:780px)").matches;
const dialog=$("#dialog"), body=$("#dialogBody"), popup=$("#popup"), pane=$("#pane"), promptBox=$("#prompt");
const state={cfg:null,threads:[],runs:[],archived:false,sel:null,run:null,mode:"work",fork:false,
 files:[],limits:{},transcript:[],extras:[],liveText:"",pending:null,panel:"",terminal:null,termSeq:0,
 status:"",result:null,cursor:0,drafts:new Map(),historyLimit:100};
const modes={work:["执行","robot"],plan:["计划","list"],review:["审查","scan"],investigate:["调研","search"]};
const statuses={running:"运行中",waiting:"等待确认",stopping:"正在停止",cancelled:"已取消",failed:"运行失败",completed:"已完成",budget_exceeded:"已达预算",approval_required:"需要审批",pending:"等待中",done:"已完成",unknown:"结果待核实",paused:"已暂停",blocked:"已阻塞",rescheduled:"等待下次运行",exhausted:"预算耗尽"};
const issueText={provider_not_configured:"尚未配置模型和服务地址",credential_missing:"找不到配置的凭据环境变量",sandbox_unavailable:"尚无可用的隔离环境",engine_disabled:"引擎已停用"};
const active = r=>r && ["running","waiting","stopping"].includes(r.status);
const current = ()=>state.threads.find(t=>t.id===state.sel)||(state.selectedHint?.id===state.sel?state.selectedHint:null);
const pretty = value=>typeof value==="string"?value:JSON.stringify(value,null,2);
const trimText = (text,n=100)=>text.length>n?text.slice(0,n)+"…":text;
const pathLabel = p=>p.split(/[\\/]/).pop();
const errMsg = e=>e instanceof Error ? e.message:String(e);
const money = v=>v==null?"费用未知":"$"+v.toFixed(5);
const age = ms=>{
 const seconds=Math.max(0,(Date.now()-ms)/1000);
 return seconds<60?"刚刚":seconds<3600?Math.floor(seconds/60)+" 分钟":seconds<86400?Math.floor(seconds/3600)+" 小时":new Date(ms).toLocaleDateString("zh-CN",{month:"short",day:"numeric"});
};
const [ticket,...link]=location.hash.slice(1).split("~");
const secret=ticket||sessionStorage.getItem("codeagent.access");
const nativeLink={};
for(let i=0;i+1<link.length;i+=2){
 if(["run","thread"].includes(link[i]) && /^[a-fA-F0-9-]{36}$/.test(link[i+1]))nativeLink[link[i]]=link[i+1];
}
if(ticket&&ticket!==sessionStorage.getItem("codeagent.access")){
 sessionStorage.removeItem("ca.tab");sessionStorage.removeItem("ca.active");sessionStorage.removeItem("ca.submitting");
}
if(location.hash){history.replaceState(null,"",location.pathname);sessionStorage.setItem("codeagent.access",secret);}
let refreshPaneList=null,toastTimer,revision=0,modalRevision=0,paneRevision=0,composing=false,busy=false,liveTimer,termTimer,libraryCache=[];
const pref=(key,value)=>value===undefined?localStorage.getItem("ca."+key):localStorage.setItem("ca."+key,value);
function theme(name){
  document.documentElement.dataset.theme=(name==="system"||!name)?(matchMedia("(prefers-color-scheme:dark)").matches?"dark":"light"):name;
}
theme(pref("theme"));
matchMedia("(prefers-color-scheme:dark)").onchange=()=>theme(pref("theme"));
async function api(method,params={}) {
 if(!secret)throw Error("访问链接无效，请从本机 CodeAgent 重新打开。");
 const res=await fetch("/api",{method:"POST",credentials:"omit",cache:"no-store",headers:{"Content-Type":"application/json",Authorization:"Bearer "+secret},body:JSON.stringify({version:1,method,params})});
 if(res.status===403)throw Error("访问令牌已失效，请用最新的启动链接打开。");
 if(res.status===413)throw Error("请求过大，请减少输入或附件。");
 const v=await res.json();
 if(!res.ok||v.error)throw Error(v.error||"请求失败");
 return v.result;
}
function inform(message){
 const t=$("#toast");clearTimeout(toastTimer);
 if(dialog.open){
   const old=$("#dialogBody .dialogNotice");if(old)old.remove();
   const n=node("div","feedback dialogNotice",message);n.setAttribute("role","alert");body.prepend(n);body.scrollTop=0;return;
 }
 t.textContent=message;t.hidden=false;toastTimer=setTimeout(()=>t.hidden=true,4300);
}
function error(e){inform(errMsg(e)==="Failed to fetch"?"工作台连接中断，请确认本机服务仍在运行。":errMsg(e));}
function run(fn,...args){return Promise.resolve().then(()=>fn(...args)).catch(error);}
function btn(label,fn,glyph,cls="nav"){
 const b=node("button",cls);b.type="button";
 if(glyph)b.append(icon(glyph));
 if(label)b.append(node("span","",label));
 b.onclick=ev=>{ev.stopPropagation();hidePopup();run(fn,ev)};
 return b;
}
function ib(label,fn,glyph){
 const b=btn("",fn,glyph,"icon");b.title=label;b.setAttribute("aria-label",label);return b;
}
function foot(...buttons){const e=node("div","formFoot");e.append(...buttons);return e;}
function field(title,value="",type="text",hint=""){
 const label=node("label","field",title),e=node(type==="area"?"textarea":"input");
 if(type!=="area")e.type=type;else e.rows=4;
 e.value=value??"";e.placeholder=hint;e.autocomplete="off";label.append(e);label.input=e;return label;
}
function select(title,options,current){
 const label=node("label","field",title),e=node("select");for(const [k,v] of Object.entries(options))e.add(new Option(v,k));
 e.value=current??"";label.append(e);label.input=e;return label;
}
function check(title,flag){
 const label=node("label","check"),e=node("input");e.type="checkbox";e.checked=!!flag;label.append(e,document.createTextNode(title));label.input=e;return label;
}
function openDialog(title,wide=false){
 disposeApp?.();hidePopup();modalRevision++;dialog.classList.toggle("wide",wide);$("#dialogTitle").textContent=title;body.replaceChildren();
 if(!dialog.open)dialog.showModal();body.scrollTop=0;return modalRevision;
}
function closeDialog(){dialog.close();}
dialog.addEventListener("close",()=>{if(!dialog.open){disposeApp?.();modalRevision++;body.replaceChildren();}});
function confirmAction(title,detail,ok,action){
 openDialog(title);body.append(node("pre","",detail),foot(btn("取消",closeDialog,null,"btn"),btn(ok,async ev=>{
   ev.target.closest("button").disabled=true;
   try{await action();if(dialog.open&&$("#dialogTitle").textContent===title)closeDialog();}
   catch(e){for(const b of $$("#dialogBody .primary"))b.disabled=false;throw e;}
 },null,"primary")));
}
function hidePopup(){popup.hidden=true;popup.replaceChildren();}
function menu(anchor,items){
 if(!popup.hidden && popup.anchor===anchor){hidePopup();return}
 popup.anchor=anchor;popup.replaceChildren();popup.hidden=false;
 for(const [label,fn,ic,suffix] of items){
   const b=btn(label,fn,ic);b.setAttribute("role","menuitem");if(suffix)b.append(node("small","end",suffix));popup.append(b);
 }
 const r=anchor.getBoundingClientRect();
 popup.style.left=Math.max(8,Math.min(r.left,innerWidth-popup.offsetWidth-10))+"px";
 popup.style.top=Math.max(8,Math.min(innerHeight-popup.offsetHeight-8,r.bottom+popup.offsetHeight+9>innerHeight?r.top-popup.offsetHeight-5:r.bottom+5))+"px";
 popup.querySelector("button")?.focus();
}
document.addEventListener("pointerdown",ev=>{if(!popup.contains(ev.target)&&!popup.anchor?.contains(ev.target))hidePopup();});
window.addEventListener("resize",()=>{hidePopup();if(!mobile())closeRail();resizeTerminal();});
function closeRail(){$("#app").classList.remove("open");$("#shade").hidden=true;}
function toggleRail(){
 if(!mobile()){$("#app").classList.toggle("collapsed");pref("collapsed",String($("#app").classList.contains("collapsed")));return}
 $("#app").classList.toggle("open");$("#shade").hidden=!$("#app").classList.contains("open");
}
$("#shade").onclick=closeRail;
function updateMode(mode){
 if(mode){
   state.mode=mode;flushDraft();
   if(mode!=="review"&&state.files.some(f=>f.review)){state.files=state.files.filter(f=>!f.review);renderChips();}
 }
 const [text,glyph]=modes[state.mode]||modes.work;
 $("#mode").replaceChildren(icon(glyph),node("span","",text),icon("down"));
 const c=state.cfg;if(!c)return;
 const model=c.roles[state.mode]||c.provider.model||"选择模型";
 $("#model").replaceChildren(node("span","",c.local_model?"本机 · "+model:model),icon("down"));
 $("#model").title=model+" · 模型与设置"+(c.provider.context_window?" · 窗口 "+c.provider.context_window.toLocaleString():"");
 const scope={disabled:"工具关闭",read_only:"只读",workspace_write:"可编辑"}[c.tools.execution];
 const warning=c.isolation==="unisolated"&&state.mode==="work"&&c.tools.execution==="workspace_write";
 $("#scope").toggleAttribute("data-warning",warning);
 $("#scope").replaceChildren(icon("shield"),node("span","",state.mode!=="work"?"只读":warning?(c.tools.approval==="never"?"主机 · 免审批":"主机 · 需审批"):c.isolation==="appcontainer"?"隔离 · "+scope:scope));
 $("#scope").title="权限 "+scope+" · "+c.isolation+" · "+c.tools.approval;
}
// Owner-only, in-memory follow-ups and receipts. A queued turn has its
// own budget. A steer asks to change the *current* one and can expire.
const steering=new Map();
let inputRevision=0;
function receipt(id,accepted,expired){
 const record=steering.get(id)||{};
 record.received=true;record.accepted=accepted;record.expired=expired;
 steering.set(id,record);
 const row=state.extras.find(a=>a.id===id);
 if(row){
   row.label=accepted?"本轮已接收补充指令":expired?"本轮已结束，补充指令未送达":"本轮未接收补充指令";
   row.success=accepted;
   row.recover=!accepted;
 }
 while(steering.size>256)steering.delete(steering.keys().next().value);
}
function putBack(text){
 promptBox.value=[promptBox.value.trimEnd(),text].filter(Boolean).join("\n");
 updateSend();promptBox.focus();
}
function queueBar(r){
 const bar=$("#nextTurns"),queue=r?.queue||[],held=r?.queue_held;
 const key=[r?.id,held,...queue.map(i=>i.id)].join("|");
 if(key===bar.dataset.key)return;
 bar.dataset.key=key;bar.hidden=!queue.length;bar.replaceChildren();
 if(!queue.length)return;
 const open=btn(held?"已暂停 · "+queue.length+" 条未发送":"排队中 · "+queue.length+" 条",()=>queueList(r.id),"list","queueOpen");
 const prompt=node("span","queuePreview",queue[0].prompt);
 bar.append(open,prompt,ib("查看排队内容",()=>queueList(r.id),"dots"));
 bar.classList.toggle("held",!!held);
}
async function queueList(id){
 const n=openDialog("排队的输入");
 const result=await api("run.events",{id,after:Number.MAX_SAFE_INTEGER});
 if(n!==modalRevision||!dialog.open)return;
 const queue=result.queue||[];
 if(!queue.length){
   body.append(node("p","muted",result.next_run?"下一轮已开始。":"队列已空。"));
   if(result.next_run)body.append(btn("查看下一轮",async()=>{closeDialog();await follow(result.next_run,revision)},"enter","btn"));
   return;
 }
 const stopped=result.queue_held;
 body.append(node("p",stopped?"feedback":"muted",stopped?
   (stopped==="cannot_start"?"启动条件已变化，请核对模型、配置和运行记录。":"上一轮未成功、被停止或有授权被拒绝。")+"后续输入已暂停，可取回编辑。":
   "本轮成功后依次开始。每轮沿用本轮模式、权限和单轮预算，退出服务后清空。"));
 queue.forEach((item,i)=>{
   const row=node("div","followUp"),preview=node("pre","",item.prompt),line=node("div","bar");
   const remove=async recover=>{
     if(recover&&promptBox.value.length+item.prompt.length+1>promptBox.maxLength)throw Error("输入框放不下，请先复制排队内容。");
     const res=await api("run.dequeue",{id,request_id:item.id});
     const related=state.run?.id===id||state.held?.id===id;
     if(related){
       const target=state.run?.id===id?state.run:state.held;
       target.queue=queue.filter(v=>v.id!==item.id);queueBar(state.run);
       if(recover)putBack(res.removed.prompt);
     }
     if(recover&&!related){
       openDialog("已取回的输入");
       body.append(node("p","muted","会话已切换，文字没有自动填入。"),node("pre","",res.removed.prompt),btn("复制文字",()=>copy(res.removed.prompt),"copy","btn"));
       run(refreshHistory);return;
     }
     if(!dialog.open||n!==modalRevision){run(refreshHistory);return;}
     if(recover||queue.length===1){closeDialog();promptBox.focus();}
     else await queueList(id);
     run(refreshHistory);
   };
   line.append(node("strong","",stopped?"未发送 "+(i+1):"第 "+(i+1)+" 条"),btn("取回编辑",()=>remove(true),"undo","btn end"),ib("复制第 "+(i+1)+" 条",()=>copy(item.prompt),"copy"),ib("移除第 "+(i+1)+" 条",()=>remove(false),"x"));
   row.append(line,preview);body.append(row);
 });
}
async function enqueue(){
 const r=state.run,raw=promptBox.value,text=raw.trim();
 if(busy||!text||!r?.can_queue)return;
 if(state.files.length)throw Error("排队只支持文字，请先移除附件。");
 if(new TextEncoder().encode(text).length>32768)throw Error("每条排队输入最多 32 KiB，请缩短内容。");
 busy=true;updateSend();
 const request_id=crypto.randomUUID(),n=revision,edit=inputRevision;
 try{
   const a=await api("run.queue",{id:r.id,turn_id:r.turn_id,request_id,prompt:text});
   if(n!==revision)return;
   if(inputRevision===edit&&promptBox.value===raw)promptBox.value="";
   inform("已排到第 "+a.position+" 位，上一轮成功后开始。");
 }catch(e){
   if(n!==revision)return;
   if(errMsg(e).includes("turn_changed"))throw Error("当前轮次已结束，文字仍在输入框。");
   if(errMsg(e)==="Failed to fetch")throw Error("未能确认是否排队，请先查看队列和会话记录。");
   throw e;
 }finally{busy=false;updateSend();}
}
async function follow(id,n){
 const next=await api("run.events",{id,after:Number.MAX_SAFE_INTEGER});
 if(n!==revision)return;
 const old=state.run;
 if(old)state.drafts.delete("run:"+old.id);
 const text=promptBox.value,files=state.files.slice();
 resetView();state.sel=next.thread_id||next.parent;state.run=next;state.mode=next.mode;
 sessionStorage.setItem("ca.active",JSON.stringify({run:id,thread:state.sel}));
 promptBox.value=text;state.files=files;renderChips();updateSessionHeader();markHistory();
 const generation=revision;
 const page=await api("session.history",{id:state.sel,timeline:true,include_turns:true,limit:64}).catch(()=>null);
 if(generation!==revision)return;
 state.transcript=page?.messages||[];state.historyPage=page;
 if(next.next_run)return follow(next.next_run,generation);
 if(!state.transcript.some(m=>m.turn_id&&m.turn_id===next.turn_id)){
   state.transcript.push({role:"user",text:next.prompt});
 }else{
   // The run may have finished before the first poll. Rebuild this turn once.
   const offset=state.transcript.findIndex(m=>m.turn_id===next.turn_id);
   state.transcript.splice(offset);
   state.transcript.push({role:"user",text:next.prompt});
 }
 renderFeed(true);pollRun(generation);run(refreshHistory);
}

function updateSend(){
 flushDraft();
 const live=active(state.run),empty=!promptBox.value.trim();
 $("#send").disabled=busy||empty||(live&&(!state.run.can_steer||!!state.pending||state.run.status==="stopping"));
 $("#enqueue").hidden=!live||!state.run.can_queue||state.run.status==="stopping";
 $("#enqueue").disabled=busy||empty;
 queueBar(state.run);
 $("#send").title=live?"补充指令":"发送";
 $("#send").setAttribute("aria-label",$("#send").title);
 $("#stop").hidden=!live;$("#stop").disabled=state.run?.status==="stopping";
 promptBox.placeholder=live?(state.run.can_queue?"发送可补充本轮，排队会另开一轮":state.run.can_steer?"补充当前任务的指令":"正在处理，先写下下一步"):"描述任务，输入 @ 引用文件，/ 查看命令";
 $("#limits").classList.toggle("active",Object.keys(state.limits).length>0);
 const scope=$("#editScope"),paths=live?state.run.only_edit:state.limits.only_edit;
 scope.hidden=!paths?.length;
 if(!scope.hidden){
   scope.textContent=(live?"本轮仅改":"下次执行仅改")+" · "+(paths.length===1?paths[0]:paths.length+" 个文件");
   scope.title=paths.join("\n");
   scope.setAttribute("aria-label",scope.textContent+"，查看范围");
 }
}
function updateSessionHeader(){
 const title=current()?.title||state.run?.prompt||state.historyPage?.title|| (state.sel?"继续对话":"新建对话");
 $("#heading").textContent=trimText(title,100);
 $("#heading").title=title;document.title=trimText(title,38)+" · CodeAgent";
 $("#sessionMenu").hidden=!state.sel;
 $('[data-act="new"]').classList.toggle("active",!state.sel&&!state.run);
 $("#conversation").classList.toggle("fresh",!state.sel&&!state.run&&!state.transcript.length);
 updateMode();updateSend();
}
async function config(){
 const c=state.cfg=await api("state");
 $("#version").textContent="v"+c.release;
 $("#project").textContent=c.project;$("#repo").textContent=c.project;
 $("#projectButton span").textContent=c.project;$("#projectButton").title=c.workspace;
 $("#notice").hidden=!c.issues.length;
 if(c.issues.length)$("#notice").replaceChildren(node("span","",c.issues.map(i=>issueText[i]||i).join("，")),btn("去设置",settings,"gear","end"));
 updateMode();updateSend();
 if(c.tools.execution!=="disabled"&&c.features.search){
  try{const ref=await api("git.summary");$("#branch").replaceChildren(icon("branch"),node("span","",ref||""));$("#branch").hidden=!ref;}
  catch{$("#branch").hidden=true;}
 }else $("#branch").hidden=true;
}
function markHistory(){
 const box=$("#history");box.replaceChildren();
 const activity=state.runs.filter(active);
 const makeRow=(name,selected,fn,run,ms)=>{
  const b=btn(name||"未命名会话",fn,null,"nav"+(selected?" active":""));b.title=name||"未命名会话";
  if(run){const dot=node("span","liveDot "+run.status);dot.title=statuses[run.status];b.append(dot)}
  else b.append(node("small","end",age(ms)));
  box.append(b);
 };
 for(const r of activity)makeRow(r.prompt||"压缩上下文",state.run?.id===r.id,()=>switchRun(r),r);
 for(const r of state.runs.filter(r=>r.queue_held&&r.queue_length)){
   const item=btn("已暂停 "+r.queue_length+" 条 · "+trimText(r.prompt,32),async()=>{
    await openSession(r.thread_id);
    if(state.sel!==r.thread_id)return;
    state.held=await api("run.events",{id:r.id,after:Number.MAX_SAFE_INTEGER});
    if(state.sel===r.thread_id)await queueList(r.id);
   },"timer","nav");
   box.append(item);
 }
 for(const s of state.threads){
    if(activity.some(r=>r.thread_id===s.id))continue;
    makeRow(s.title,state.sel===s.id,()=>openSession(s.id),null,s.modified_ms);
 }
 if(!box.children.length)box.append(node("p","empty",state.archived?"没有已归档会话":"还没有会话"));
 if(state.hasOlder)box.append(btn("加载更多",moreSessions,"down","nav more"));
}
let listEpoch=0;
async function refreshHistory(){
 const n=++listEpoch,marker=state.archived,limit=state.historyLimit;
 const batch=async()=>{
   const items=[];
   for(let offset=0;offset<limit;offset+=100){
     const rows=await api("session.list",{archived:marker,offset,limit:101});
     if(n!==listEpoch)return null;
     const more=rows.length>100;
     items.push(...rows.slice(0,100));
     if(!more||offset+100>=limit)return {items,more};
   }
 };
 const [sessions,runs]=await Promise.all([batch(),api("run.list")]);
 if(n!==listEpoch||!sessions)return;
 state.threads=[...new Map(sessions.items.map(s=>[s.id,s])).values()];
 state.hasOlder=sessions.more;state.runs=runs;markHistory();updateSessionHeader();
}
async function moreSessions(ev){
 const n=++listEpoch,button=ev.currentTarget||ev.target.closest("button");
 button.disabled=true;
 try{
   const rows=await api("session.list",{archived:state.archived,offset:state.historyLimit,limit:101});
   if(n!==listEpoch)return;
   state.historyLimit+=100;
   state.threads=[...new Map(state.threads.concat(rows.slice(0,100)).map(s=>[s.id,s])).values()];
   state.hasOlder=rows.length>100;markHistory();updateSessionHeader();
 }finally{button.disabled=false;}
}
const perTask=["only_edit","require_changes","require_checks","file_rules","repair_attempts"];
const shared=["max_tokens","max_cost_usd","max_tool_calls","timeout_secs","only_tools"];
const selectedKeys=(obj,keys)=>Object.fromEntries(keys.filter(k=>Object.hasOwn(obj,k)).map(k=>[k,obj[k]]));
let restoring=true;
const drafts=tabDrafts(api,(message,warn)=>{
 const b=$("#draftState");b.hidden=!message;b.textContent=message;
 b.toggleAttribute("data-warning",warn);
 b.title=warn?"保存失败。请保持页面打开，点击重试或管理草稿":"当前标签页 · 仅本机服务内存，关闭服务后清除";
});
function draftKey(){
 return state.run&&!state.run.thread_id&&active(state.run)?"run:"+state.run.id:state.sel||"new";
}
function draft(){
 return {text:promptBox.value,files:state.files.slice(),mode:state.mode,task:selectedKeys(state.limits,perTask),fork:state.fork,forkAfter:state.forkAfter};
}
function hasDraft(d){
 return d.text||d.files.length||d.fork||d.mode!=="work"||Object.keys(d.task).length;
}
function saveDraft(){
 if(restoring)return;
 const key=draftKey(),d=draft();
 if(hasDraft(d))state.drafts.set(key,d);else state.drafts.delete(key);
}
function flushDraft(immediate=false){
 if(restoring)return;
 const all=new Map(state.drafts),key=draftKey(),d=draft();
 if(hasDraft(d))all.set(key,d);else all.delete(key);
 const limits=selectedKeys(state.limits,shared);
 const entries=[...all].map(([k,d])=>[k,{...d,files:d.files.map(({src,...f})=>src?{...f,image:true}:f)}]);
 drafts.change(entries.length||Object.keys(limits).length?{version:1,limits,entries}:null,immediate);
}
function restoreDraft(){
 const key=draftKey();
 const pending=state.runs.find(r=>r.thread_id===key&&state.drafts.has("run:"+r.id));
 const source=state.drafts.has(key)||!pending?key:"run:"+pending.id;
 const saved=state.drafts.get(source);
 state.drafts.delete(source);
 promptBox.value=saved?.text||"";
 state.files=saved?.files||[];
 state.mode=saved?.mode||"work";
 state.fork=!!saved?.fork&&!!state.sel&&!active(state.run);
 state.forkAfter=state.fork?saved.forkAfter:null;
 state.limits={...selectedKeys(state.limits,shared),...saved?.task};
 renderChips();updateMode();updateSend();
}
function draftMenu(){
 openDialog("本页草稿");
 body.append(node("p","muted","仅在本机服务的内存中保留，刷新本页可恢复。服务关闭后清除，超过两小时未更新的草稿可能过期。图片只记录路径与版本，发送时会重新核对。"));
 const all=new Map(state.drafts),d=draft();
 if(hasDraft(d))all.set(draftKey(),d);
 for(const [key,d] of all){
   const name=key==="new"?"新建对话":state.threads.find(t=>t.id===key)?.title||state.runs.find(r=>"run:"+r.id===key)?.prompt||"其他会话";
   body.append(btn(trimText(name,50),async()=>{
     closeDialog();
     if(key===draftKey()){promptBox.focus();return;}
     if(key==="new")return newChat();
     if(!key.startsWith("run:"))return openSession(key);
     const r=state.runs.find(r=>"run:"+r.id===key);
     if(active(r))return switchRun(r);
     if(r?.thread_id)return openSession(r.thread_id);
     throw Error("未找到这次任务，请返回草稿列表复制文字。");
   },"pen"),node("pre","",d.text||"已保留附件、工作模式或验收条件"));
 }
 if(!all.size)body.append(node("p","muted","已保存本页的预算或模型工具限制。"));
 body.append(foot(btn("清空草稿",()=>confirmAction("清空本页草稿","将清除本页所有会话尚未发送的内容、附件与单次条件。保留本页预算和工具限制。","清空",()=>{
   state.drafts.clear();promptBox.value="";inputRevision++;
   state.limits=selectedKeys(state.limits,shared);state.files=[];state.fork=false;state.forkAfter=null;
   updateMode("work");renderChips();updateSend();flushDraft(true);
 }),null,"btn"),btn("重试保存",()=>{flushDraft(true);closeDialog();},null,"btn"),btn("完成",closeDialog,null,"primary")));
}
$("#draftState").onclick=()=>run(draftMenu);
window.addEventListener("pagehide",()=>flushDraft(true));
document.addEventListener("visibilitychange",()=>{if(document.hidden)flushDraft(true);});
function resetView(){
 if(["trace","context","brief"].includes(state.panel))closePane();
 revision++;clearTimeout(liveTimer);state.held=null;state.pending=null;state.run=null;state.result=null;state.extras=[];state.liveText="";state.cursor=0;state.status="";
 state.fork=false;state.forkAfter=null;state.transcript=[];state.historyPage=null;state.selectedHint=null;earlierWrap.hidden=true;$("#pending").hidden=true;$("#usage").textContent="";$("#messages").replaceChildren();closeRail();
}
function newChat(){
 saveDraft();resetView();state.sel=null;sessionStorage.removeItem("ca.active");restoreDraft();markHistory();updateSessionHeader();promptBox.focus();
}
async function openSession(id,hint=null){
 const running=state.runs.find(r=>r.thread_id===id&&active(r));if(running)return switchRun(running);
 const reopenTrace=state.panel==="trace";
 saveDraft();resetView();state.sel=id;state.selectedHint=hint||current();restoreDraft();markHistory();updateSessionHeader();sessionStorage.setItem("ca.active",JSON.stringify({thread:id}));const n=revision;
 if(reopenTrace)run(traceView);
 const [t,trace]=await Promise.all([api("session.history",{id,timeline:true,limit:64}),api("trace",{id}).catch(()=>null)]);
 if(n!==revision)return;
 state.transcript=t.messages;state.historyPage=t;
 if(trace?.latest_result)state.result=trace.latest_result;
 if(trace?.review_required){state.status="上次执行中断，请在运行记录中逐项核对变更和输出。";if(!reopenTrace)run(traceView);}
 renderFeed(true);updateSessionHeader();
}
async function switchRun(r){
 const reopenTrace=state.panel==="trace";
 saveDraft();resetView();state.run=r;state.sel=r.thread_id||r.parent;restoreDraft();markHistory();updateSessionHeader();
 if(reopenTrace&&state.sel)run(traceView);
 sessionStorage.setItem("ca.active",JSON.stringify({run:r.id,thread:state.sel}));
 const n=revision;
 if(r.parent){const t=await api("session.history",{id:r.parent,timeline:true,limit:64,include_turns:true,through_turn:r.fork_after||undefined}).catch(()=>null);
  if(n!==revision)return;state.transcript=branchHistory(t?.messages||[],r.fork_after);
  if(r.fork_after&&t?.before)state.historyPage={...t,stale:true};
  if(!r.fork_after&&r.parent===r.thread_id){
    state.historyPage=t;const idx=state.transcript.findIndex(m=>m.turn_id===r.turn_id&&m.turn_id);
    if(idx>=0)state.transcript.splice(idx);
  }
  const last=state.transcript.at(-1);
  if(!r.fork_after&&!last?.turn_id&&last?.role==="user"&&last.text===r.prompt)state.transcript.pop();
 }
 if(r.mode!=="compact")state.transcript.push({role:"user",text:r.prompt});
 renderFeed(true);pollRun(n);
}

function inline(target,text){
 const chunks=text.split(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/g);
 for(const part of chunks){
  if(part.startsWith("`")&&part.endsWith("`")&&part.length>=2)target.append(node("code","",part.slice(1,-1)));
  else if(part.startsWith("**")&&part.endsWith("**")&&part.length>=4)target.append(node("strong","",part.slice(2,-2)));
  else target.append(document.createTextNode(part));
 }
}
async function copy(value){await navigator.clipboard.writeText(value);inform("已复制");}
function markdown(target,text){
 let list=null,pre=null,paragraph=null;
 const lines=text.split("\n");
 for(const line of lines){
  if(line.startsWith("```")){
   if(pre){const contents=pre.textContent;target.append(btn("复制代码",()=>copy(contents),"copy","muted"));pre=null;}
   else {pre=node("pre");target.append(pre)}
   list=null;paragraph=null;continue;
  }
  if(pre){pre.append(document.createTextNode(line+"\n"));continue}
  const head=line.match(/^(#{1,5})\s+(.+)$/),item=line.match(/^\s*([-*]|\d+[.)])\s+(.+)$/);
  if(item){
   const tag=/^\d/.test(item[1])?"ol":"ul";
   if(!list||list.localName!==tag){list=node(tag);target.append(list)}
   const li=node("li");inline(li,item[2]);list.append(li);paragraph=null;continue;
  }
  list=null;
  if(head){const h=node(head[1].length===1?"h2":"h3");inline(h,head[2]);target.append(h);paragraph=null;continue;}
  if(!line.trim()){paragraph=null;continue;}
  if(!paragraph){paragraph=node("p");target.append(paragraph)}else paragraph.append(document.createTextNode("\n"));
  inline(paragraph,line);
 }
}
function message(m){
 if(m.role==="notice"){
   const notice=node("div","runState contextNotice");
   notice.append(icon("layers"),node("span","",m.text));return notice;
 }
 const user=m.role==="user",e=node("article","message "+(user?"user":"agent"));
 if(user)e.textContent=m.text;
 else{
   markdown(e,m.text||"");
   if(m.text&&!m.live){
     const tools=node("div","copybar");
     tools.append(ib("复制回复",()=>copy(m.text),"copy"));
     if(m.fork_after)tools.append(ib("从第 "+m.fork_after+" 轮分叉",()=>forkSession(m.fork_after),"branch"));
     else if(m.text===state.liveText)tools.append(ib("从会话末尾分叉",forkSession,"branch"));
     e.append(tools);
   }
 }
 return e;
}
let feedCache=[],followTail=true;
const timeline=$("#feed");
async function loadEarlier(){
 const page=state.historyPage,n=revision;
 if(!page?.before)return;
 earlier.disabled=true;
 try{
   const more=await api("session.history",{id:page.id,timeline:true,before:page.before,revision:page.revision,limit:64});
   if(n!==revision||state.historyPage!==page)return;
   const first=$("#messages").firstElementChild,oldY=first?.getBoundingClientRect().top;
   state.historyPage=more;
   state.transcript.unshift(...more.messages);
   const block=more.messages.map(msg=>({msg,el:message(msg)}));
   $("#messages").prepend(...block.map(b=>b.el));feedCache.unshift(...block);
   followTail=false;updateEarlier();
   if(first)timeline.scrollTop+=first.getBoundingClientRect().top-oldY;
 }catch(e){
   if(n!==revision)return;
   if(errMsg(e).includes("history_changed")){
      page.stale=true;updateEarlier();
      inform("会话已更新，请重新打开后查看之前的消息。");return;
   }
   throw e;
 }finally{earlier.disabled=false}
}
const earlier=btn("加载更早的消息",()=>state.historyPage.stale?openSession(state.sel):loadEarlier(),null,"btn");
const earlierWrap=node("div","earlier measure");
earlierWrap.hidden=true;earlierWrap.append(earlier);timeline.prepend(earlierWrap);
function updateEarlier(){
 const p=state.historyPage;
 earlierWrap.hidden=!p?.before||!!active(state.run);
 earlier.firstChild.textContent=p?.stale?"重新加载会话":"加载更早的消息"+(p?.before?" · 还有 "+p.before+" 条":"");
}

timeline.addEventListener("scroll",()=>{followTail=timeline.scrollHeight-timeline.scrollTop-timeline.clientHeight<64;},{passive:true});
// Wrapping changes the document height when an inspector, mobile keyboard or multiline composer opens.
const tailResize=new ResizeObserver(()=>{if(followTail)timeline.scrollTop=timeline.scrollHeight;});
tailResize.observe(timeline);tailResize.observe($("#messages"));
function webResult(t){
 const w=t.web,hops=w.hops||[],chain=hops.map(row=>row.status??"等待响应").join(" → ");
 const info=node("div","webReceipt");
 const bytes=n=>n>=1024?(n/1024).toFixed(1)+" KiB":n+" B";
 const limit="限时 "+(w.timeout_ms/1000)+" 秒";
 const summary=[chain?"HTTP "+chain:null,bytes(w.bytes_received)+" / "+bytes(w.max_bytes),limit,w.truncated?"内容已截取":null];
 const problem=({web_timeout:"请求超时",web_redirect_limit:"跳转次数过多",web_redirect_invalid:"目标地址无效",web_redirect_loop:"跳转循环",web_origin_denied:"地址不在允许范围内",web_body_too_large:"正文超过上限",web_content_type:"内容类型不支持",web_search_invalid:"搜索结果格式错误",web_http_error:"服务返回错误",invalid_url:"地址无效",web_encoding:"仅支持 UTF-8",approval_expired:"权限已变化"})[w.error];
 if(w.error)summary.unshift(problem||"请求未完成");
 const status=node("small","",summary.filter(Boolean).join(" · "));
 info.append(status);
 for(const ref of t.citations||[]){
   if(typeof ref.url!=="string")continue;
   const row=node("div","webSource"),label=node("div");
   if(ref.title)label.append(node("strong","",ref.title));
   label.append(node("span","",ref.url));
   row.append(label,ib("复制来源地址",()=>copy(ref.url),"copy"));
   info.append(row);
 }
 return info;
}
function renderFeed(bottom=false){
 const feed=$("#feed"),box=$("#messages");
 updateEarlier();if(bottom)followTail=true;
 let idx=0;
 for(const m of state.transcript){
   if(feedCache[idx]?.msg!==m){feedCache[idx]={msg:m,el:message(m)};}
   if(box.children[idx]!==feedCache[idx].el){if(box.children[idx])box.children[idx].replaceWith(feedCache[idx].el);else box.append(feedCache[idx].el);}
   idx++;
 }
 feedCache.length=idx;
 const expanded=new Set(Array.from(box.querySelectorAll("details[open]")).map(d=>d.dataset.id));
 while(box.children.length>idx)box.lastChild.remove();
 for(const t of state.extras){
   if(t.role){box.append(message(t));continue;}
   if(t.showPlan){box.append(btn(t.label,showPlan,"list","btn"));continue;}
   if(t.related){box.append(relatedSession(t.related));continue;}
   const d=node("details","tool"+(t.success===false?" failed":""));d.dataset.id=t.id;
   d.append(node("summary","",t.label));
   const raw=node("pre","",trimText(t.body||"",12500));
   if(t.web){
     const more=node("details","webDetails");
     more.dataset.id=t.id+"-details";more.open=expanded.has(more.dataset.id);
     more.append(node("summary","","请求与响应详情"),raw);
     d.append(webResult(t),more);
   }else d.append(raw);
   d.open=expanded.has(t.id);if(t.recover)d.append(btn("取回补充指令",()=>putBack(t.body),"undo","btn"));box.append(d);
 }
 if(state.liveText)box.append(message({role:"assistant",text:state.liveText,live:active(state.run)}));
 if(state.status||active(state.run)){
   const bad=["failed","budget_exceeded","approval_required"].includes(state.run?.status);
   const s=node("div","runState"+(bad?" bad":"")+(active(state.run)?" live":""),state.status||statuses[state.run.status]);
   if(bad&&state.run?.prompt)s.append(btn("取回输入",()=>{promptBox.value=state.run.prompt;updateSend();promptBox.focus();},"undo","btn"));
   box.append(s);
 }
 const r=state.result||state.run;
 if(r){
   const usage=r.team?r.team.tokens:r.usage?.turn_token_usage?.total_tokens;
   $("#usage").textContent=[r.team?r.team.workers.length+" 个子任务":null,usage!=null?usage.toLocaleString()+" tokens":null,r.elapsed_ms!=null?(r.elapsed_ms/1000).toFixed(1)+" 秒":null].filter(Boolean).join(" · ");
   $("#usage").title=money(r.team?r.team.cost:r.cost);
 }
 if(followTail)feed.scrollTop=feed.scrollHeight;
}
function relatedSession(r){
 const ancestor=!!r.parent_thread_id,id=r.child_thread_id||r.parent_thread_id||r.forked_from;
 const name=({investigate:"调查",plan:"计划",review:"审查",editor:"独立编辑"})[r.role]||"调查";
 const label=r.forked_from?"分叉来源"+(r.fork_after?" · 第 "+r.fork_after+" 轮":""):ancestor?"返回父会话":name+" · "+(statuses[r.status]||r.status);
 const b=btn(label,()=>r.worktree&&!ancestor?treeDetail(r.worktree,{thread_id:id}):openSession(id),"branch","btn");
 b.append(node("small","muted",[r.child_model,id.slice(0,8),r.child_tokens!=null?r.child_tokens+" tokens":""].filter(Boolean).join(" · ")));
 return b;
}
function eventRow(e){
 const d=e.data,kind=e.kind;
 if(kind==="upstream.agent_message_content_delta"||kind==="upstream.agent_message_delta")state.liveText+=d.delta||"";
 if(kind==="upstream.agent_message" && d.message)state.liveText=d.message;
 if(kind==="usage.updated"){state.result={...state.result,usage:d.usage,cost:d.cost,elapsed_ms:state.run.elapsed_ms};}
 if(kind==="tool.rejected"){
   const label=d.code==="edit_scope_denied"?"已拦截范围外的编辑":d.code==="job_scope_denied"?"已拦截未授权的自动化编辑":"已拒绝工具请求";
   state.extras.push({id:d.call_id,label,success:false,body:[d.tool,d.code].join(" · ")});
 }
 if(["tool.started","upstream.exec_command_begin","upstream.patch_apply_begin","upstream.mcp_tool_call_begin"].includes(kind)){
   if(state.liveText){state.extras.push({role:"assistant",text:state.liveText});state.liveText="";}
   const raw=d.arguments||d.command||d.changes||d.invocation||{};
   const labels={read_file:"读取文件",list_dir:"列出文件",search_files:"搜索内容",edit_file:"编辑文件",edit_files:"批量编辑",run_command:"执行命令",read_skill:"加载技能",recall_memory:"检索记忆",remember_memory:"保存记忆",delegate_edits:"委派独立编辑",delegate_tasks:"委派任务",spawn_worker:"启动子任务",wait_worker:"等待子任务",list_workers:"查看子任务",send_worker:"补充子任务要求",cancel_worker:"取消子任务"};
   labels.web_fetch="读取网页";labels.web_search="搜索网页";
   labels.run_program="运行程序";labels.verify="执行指定检查";
   const name=labels[d.tool]||d.tool||d.invocation?.tool||(d.command?"执行命令":"应用补丁");
   const label=[name,raw.path||raw.pattern||raw.command||""].filter(Boolean).join("  ");
   state.extras.push({id:d.call_id||e.item_id||e.event_id,name:trimText(label,120),label:"正在执行  "+trimText(label,120),body:pretty(raw)});
 }
 if(["tool.completed","upstream.exec_command_end","upstream.patch_apply_end","upstream.mcp_tool_call_end"].includes(kind)){
   const t=state.extras.findLast(t=>t.id===(d.call_id||e.item_id));
   if(t){
    t.success=d.success??(d.exit_code!=null?d.exit_code===0:!d.error);
    t.label=d.line_endings_only?"仅换行发生变化  "+t.name:(t.success?"完成  ":"失败  ")+t.name+(d.elapsed_ms!=null?" · "+d.elapsed_ms+" ms":"");
    if(d.web){
      t.web=d.web;t.citations=d.citations;
      const count=t.citations?.length||0;
      if(count)t.label+=" · "+count+" 个来源";
    }
    t.body+="\n\n"+pretty(d.output??d.aggregated_output??d.result??d.stderr??"")+(d.truncated?"\n（已截断）":"");
   }
 }
 if(kind==="verification.result"){
    if(d.continuing&&state.liveText){state.extras.push({role:"assistant",text:state.liveText});state.liveText="";}
    state.extras.push({id:e.event_id,label:"第 "+d.attempt+" 次验收 · "+(d.status==="passed"?"已通过":d.continuing?"未通过，继续修正":"未通过"),body:pretty(d),success:d.status==="passed"});
 }
 if(kind==="worker.finished"&&d.child_thread_id)state.extras.push({id:e.event_id,related:d});
 if(kind==="plan.updated" && state.panel==="brief")run(showPlan);
 if(kind==="plan.updated"||kind==="upstream.plan_update" || kind==="upstream.plan_updated"){
   state.extras.push({id:e.event_id,label:"查看会话计划 · "+(d.plan||[]).length+" 步",showPlan:true});
 }
 if(kind==="upstream.context_compacted")state.extras.push({id:e.event_id,role:"notice",text:"已压缩对话上下文"});
 if(kind==="provider.model_fallback")state.extras.push({id:e.event_id,label:"已切换模型",body:pretty(d)});
 if(kind==="provider.retry")state.extras.push({id:e.event_id,label:"服务暂不可用，已重试 "+d.attempt+" 次",body:pretty(d)});
 if(kind==="approval.resolved")state.extras.push({id:e.event_id,label:d.expired?"操作范围已变更，授权已失效":d.accepted?"已允许本次操作":"已拒绝本次操作",body:pretty(d)});
 if(kind==="hook.before_tool"||kind==="hook.after_tool")state.extras.push({id:e.event_id,label:(kind==="hook.before_tool"?"执行前检查":"执行后检查")+(d.modified?" · 已修改参数":d.success?" · 通过":" · 已阻止"),body:pretty(d),success:d.success});
 if(kind==="control.received"&&d.action==="steer"){
   receipt(d.id,d.accepted,d.expired);
 }
 if(state.extras.length>500)state.extras.splice(0,state.extras.length-500);
}
function renderPending(p){
 if(state.pending?.id===p?.id)return;
 state.pending=p;const area=$("#pending");area.hidden=!p;area.replaceChildren();
 if(!p)return;
 const d=p.data,runId=state.run.id;
 const answer=async value=>{
   await api("run.answer",{id:runId,request_id:p.id,answer:value});
   if(state.run?.id===runId&&state.pending?.id===p.id){renderPending(null);updateSend();}
 };
 if(p.kind==="approval"){
   const changes=Array.isArray(d.proposed)?d.proposed:[];
   const what=changes.length===1?"允许修改 "+changes[0].path+"？":changes.length?"允许修改 "+changes.length+" 个文件？":"允许此次操作？";
   area.append(node("h3","",what),node("small","",(d.workspace||state.cfg.workspace)+" · "+({unisolated:"主机环境",docker:"Docker",native:"系统隔离",wsl:"WSL · bubblewrap",appcontainer:"Windows · AppContainer"}[state.cfg.isolation]||state.cfg.isolation)));
   if(d.sandbox_snapshot){
     const snap=d.sandbox_snapshot;
     area.append(node("p","muted","离线 cmd.exe · 只读副本 "+snap.visible_files+" 个文件 · 命令不会回写项目"),node("pre","",d.arguments.command));
   }
   if(d.worktree)area.append(node("p","muted","独立工作树 · "+d.worktree));
   if(d.hook_modified)area.append(node("p","feedback","执行前钩子已改写参数。请核对调整后的操作。"));
   for(const f of changes)area.append(f.unified?lineView(f.unified,true):node("p","muted",f.path+" · 无法预览，请展开完整参数核对。"));
   const raw=node("details","tool");raw.append(node("summary","","完整操作和参数"),node("pre","",pretty(d)));
   raw.open=!d.sandbox_snapshot&&(!changes.length||changes.some(f=>!f.unified));
   area.append(raw,foot(btn("拒绝",()=>answer("no"),null,"btn"),btn("允许一次",()=>answer("yes"),"check","primary")));
 }else{
   area.append(node("h3","",d.question||d.header||"需要你的输入"));
   for(const opt of d.options||[])area.append(btn(opt.label,()=>answer(opt.label),null,"btn"));
   if(!d.options?.length||d.is_other){
     const input=node("input");input.placeholder="输入回答";area.append(input,foot(btn("提交回答",()=>answer(input.value),null,"primary")));
     input.onkeydown=ev=>{if(ev.key==="Enter"&&!ev.isComposing)run(answer,input.value)};
   }
 }
}
async function pollRun(n){
 const r=state.run;if(!r||n!==revision)return;
 try{
   const page=await api("run.events",{id:r.id,after:state.cursor});
   if(n!==revision||r.id!==state.run?.id)return;
   const catchingUp=page.cursor<page.latest;
   state.run={...r,thread_id:page.thread_id,turn_id:page.turn_id,status:catchingUp?"running":page.status,elapsed_ms:page.elapsed_ms,
    can_queue:!catchingUp&&page.can_queue,can_steer:!catchingUp&&page.can_steer,queue:page.queue,queue_held:page.queue_held};
   if(!catchingUp&&page.next_run)return await follow(page.next_run,n);
   if(page.thread_id&&state.sel!==page.thread_id){
     state.sel=page.thread_id;sessionStorage.setItem("ca.active",JSON.stringify({run:r.id,thread:state.sel}));run(refreshHistory);
   }
   if(page.gap)state.extras.push({id:"gap",label:"实时事件已滚动",body:"部分早期事件已移出实时窗口，可从运行记录查看操作索引。"});
   for(const e of page.events)eventRow(e);
   state.cursor=page.cursor;
   renderPending(page.pending);updateSessionHeader();
   if(page.result&&page.cursor===page.latest){
     for(const t of state.extras)if(t.steering&&!steering.get(t.id)?.received){
       t.success=false;t.recover=true;t.label="未收到接收确认，请核对运行记录";
     }
     state.result=page.result;
     if(page.result.review)reviewEvidence(page.result.review);
     if(r.mode==="compact")state.liveText="";
     else if(page.result.message)state.liveText=page.result.message;
     state.status=page.result.error?.message||statuses[page.status]||page.status;
     if(page.result.tool_calls!=null)state.status+=" · "+page.result.tool_calls+" 次工具调用";
     renderFeed();updateSend();
     if(!popup.hidden&&popup.anchor===$("#sessionMenu")){
       const old=popup.querySelector(":focus")?.textContent;hidePopup();sessionMenu();
       if(old)Array.from(popup.children).find(item=>item.textContent===old)?.focus();
     }
     if(state.sel)sessionStorage.setItem("ca.active",JSON.stringify({thread:state.sel}));
     run(refreshHistory);
     if(refreshPaneList)run(refreshPaneList);
     if(state.panel==="brief")run(showPlan);
     if(state.panel==="context")run(showContext);
     return;
   }
   state.status=page.pending?"等待你的确认":statuses[page.status]||page.status;
   renderFeed();
   liveTimer=setTimeout(()=>pollRun(n),page.cursor<page.latest?0:page.pending?550:220);
 }catch(e){
   if(n!==revision)return;state.status="正在重新连接 · "+errMsg(e);renderFeed();
   liveTimer=setTimeout(()=>pollRun(n),2400);
 }
}
function renderChips(){
 flushDraft();
 const box=$("#chips");box.replaceChildren();
 for(const [index,f] of state.files.entries()){
   const label=f.review?f.label:f.reference?"导入会话 "+f.reference.slice(0,8)+(f.include?" · 含附件":""):f.name||pathLabel(f.path)+(f.start? " "+f.start+"–"+f.end:"");
   const b=btn(label,()=>{state.files.splice(index,1);renderChips()},f.name?"boxes":f.src?null:"files","");b.title=(f.path||f.name||f.reference||f.label)+" · 移除";
   if(f.image&&!f.src)b.prepend(icon("files"));
   if(f.src){const img=node("img");img.src=f.src;img.alt=f.path;b.prepend(img)}
   b.append(icon("x"));box.append(b);
 }
 if(state.fork)box.append(btn(state.forkAfter?"分叉至第 "+state.forkAfter+" 轮":"从当前会话分叉",()=>{state.fork=false;state.forkAfter=null;renderChips()},"x",""));
 box.hidden=!box.children.length;
}
function attach(f,start,end){
 if(f.name){if(!state.files.some(v=>v.name===f.name))state.files.push({name:f.name});}
 else {
   if(f.kind==="image"){
     if(state.files.filter(a=>a.src||a.image).length>=8)throw Error("每次最多添加 8 张图片。");
   }else if(!start&&f.bytes>65536)throw Error("文件较大，请选择需要的行号范围。");
   state.files=state.files.filter(v=>v.path!==f.path||v.start!==start||v.end!==end);
   state.files.push({path:f.path,sha256:f.sha256,src:f.src,start,end});
 }
 renderChips();if(dialog.open)closeDialog();if(mobile())closePane();promptBox.focus();
}
function fill(text,mode){promptBox.value=text;updateMode(mode);updateSend();promptBox.focus();}
async function submit(compact=false){
 if(busy)return;
 const original=promptBox.value,edit=inputRevision,startRev=revision;
 const text=compact?"":original.trim();
 if(!compact&&!text)return;
 if(!compact&&!active(state.run)&&/^\/\S+$/.test(text)){
  const command=commands().find(x=>x[0]===text);
  if(command){promptBox.value="";updateSend();return command[1]();}
  const skills=await api("skills"),selected=skills.find(s=>s.activation.user_invocable&&"/"+s.name===text);
  if(startRev!==revision||edit!==inputRevision||original!==promptBox.value||busy)return;
  if(selected){promptBox.value="";attach(selected);updateSend();return;}
 }
 if(compact&&!state.sel)throw Error("请先打开会话。");
 if(state.cfg.issues.length) return settings();
 busy=true;updateSend();
 try{
  if(active(state.run)){
   if(compact)throw Error("任务完成后可以压缩上下文。");
   if(state.run.job_id)throw Error("正在执行已核对的修复目标。若需更改范围，请停止任务后重新核对。");
   if(state.files.length)throw Error("运行中的补充指令只能发送文本。");
   const current=state.run,raw=promptBox.value;
   let queued;
   try{queued=await api("run.steer",{id:current.id,turn_id:current.turn_id,prompt:text});}
   catch(e){
     if(/turn_changed|wait for the active turn|session is offline/.test(errMsg(e)))throw Error("这一轮已结束或正在等待确认，文字仍在输入框。");
     throw e;
   }
   if(startRev!==revision)return;
   const prior=steering.get(queued.id);
   const item={id:queued.id,steering:true,label:"等待本轮接收补充指令",body:text};
   state.extras.push(item);
   if(prior?.received)receipt(queued.id,prior.accepted,prior.expired);
   if(!active(state.run)&&!prior?.received){item.label="请核对运行记录，尚未确认接收";item.recover=true;item.success=false;}
   if(inputRevision===edit&&promptBox.value===raw&&!item.recover)promptBox.value="";
   renderFeed(true);return;
  }
  const params={mode:compact?"compact":state.mode,prompt:text,session:state.sel,fork:!compact&&state.fork,fork_after:compact?null:state.forkAfter,...state.limits};
  if(params.mode!=="work"){delete params.only_edit;delete params.require_changes;delete params.file_rules;delete params.require_checks;delete params.repair_attempts;}
  if(!compact){
    params.references=state.files.filter(f=>f.path&&!f.src&&!f.image).map(({path,sha256,start,end})=>({path,sha256,start,end}));
    const images=state.files.filter(f=>f.src||f.image);
    params.images=images.map(f=>f.path);params.image_sha256=images.map(f=>f.sha256);
    params.skills=state.files.filter(f=>f.name).map(f=>f.name);
    const transcript=state.files.find(f=>f.reference);
    params.transcript=transcript?.reference;
    if(transcript?.include)params.transcript_attachments=true;
  }
  if(params.mode==="review")params.review=state.files.find(f=>f.review)?.review;
  const sent=new Set(state.files),submittedLimits=state.limits,submitted=selectedKeys(state.limits,perTask);
  let r;
  const request_id=crypto.randomUUID();
  params.request_id=request_id;
  const marker={id:request_id,origin:params.session||"new",work:params.mode==="work",compact};
  sessionStorage.setItem("ca.submitting",JSON.stringify(marker));
  try{
    r=await api("run.start",params);
  }catch(e){
    if(!(e instanceof TypeError||e instanceof SyntaxError)){
      sessionStorage.removeItem("ca.submitting");
      throw e;
    }
    // Never retry the action with a fresh identity after losing its response.
    r=await api("run.events",{id:request_id,after:Number.MAX_SAFE_INTEGER}).catch(()=>null);
    if(!r)throw Error("没能确认任务是否已启动。已保留输入，重新发送前请先核对历史记录。");
  }
  sessionStorage.removeItem("ca.submitting");
  if(params.mode==="work"&&state.limits===submittedLimits){delete state.limits.only_edit;delete state.limits.require_changes;delete state.limits.file_rules;delete state.limits.require_checks;delete state.limits.repair_attempts;}
  if(startRev!==revision){
    const key=params.session||"new",saved=state.drafts.get(key);
    if(saved){
      if(params.mode==="work"&&perTask.every(k=>saved.task[k]===submitted[k]))saved.task={};
      if(!compact&&saved.text===original){saved.text="";saved.files=saved.files.filter(file=>!sent.has(file));saved.fork=false;saved.forkAfter=null;}
      if(!hasDraft(saved))state.drafts.delete(key);
    }
    flushDraft(true);run(refreshHistory);return;
  }
  if(r.replayed||!active(r)){
    if(!compact&&inputRevision===edit&&promptBox.value===original)promptBox.value="";
    if(!compact)state.files=state.files.filter(file=>!sent.has(file));
    await refreshHistory();
    if(startRev!==revision)return;
    return switchRun(r);
  }
  const previous=branchHistory(state.transcript,params.fork_after);
  if(!params.fork_after){
   previous.push(...state.extras.filter(e=>e.role));
   if(state.liveText)previous.push({role:"assistant",text:state.liveText});
  }
  if(!compact){
   state.drafts.delete(draftKey());
   if(inputRevision===edit&&promptBox.value===original)promptBox.value="";
   state.files=state.files.filter(file=>!sent.has(file));
  }
  const priorPage=state.historyPage;
  resetView();state.transcript=previous;if(priorPage?.before)state.historyPage={...priorPage,stale:true};
  if(!compact)state.transcript.push({role:"user",text});
  state.run=r;state.mode=params.mode==="compact"?"work":params.mode;
  sessionStorage.setItem("ca.active",JSON.stringify({run:r.id,thread:state.sel}));
  renderChips();updateSessionHeader();renderFeed(true);flushDraft(true);run(refreshHistory);pollRun(revision);
 }finally{busy=false;updateSend();}
}
async function stop(){
 if(!active(state.run))return;
 const r=state.run;
 await api("run.cancel",{id:r.id});
 if(state.run?.id===r.id){state.run.status="stopping";state.status="正在停止";renderPending(null);updateSend();renderFeed();}
}
function branchHistory(messages,after){
 if(!after)return messages.slice();
 const idx=messages.findIndex(m=>m.fork_after===after);
 return idx<0?[]:messages.slice(0,idx+1);
}
function forkSession(after){
 if(!state.sel||active(state.run))throw Error("请先打开已结束的会话。");
 state.fork=true;state.forkAfter=Number.isInteger(after)?after:null;renderChips();promptBox.focus();
}
function renameSession(){
 const id=state.sel;openDialog("重命名会话");
 const e=field("标题",current()?.title||"");
 const save=async()=>{await api("session.rename",{id,title:e.input.value.trim()});closeDialog();await refreshHistory();};
 body.append(e,foot(btn("取消",closeDialog,null,"btn"),btn("保存",save,null,"primary")));e.input.focus();e.input.select();
 e.input.onkeydown=ev=>{if(ev.key==="Enter"&&!ev.isComposing)run(save)};
}
async function archiveSession(){
 const id=state.sel;
 await api(state.archived?"session.restore":"session.archive",{id});
 if(state.sel===id)newChat();await refreshHistory();inform(state.archived?"已恢复会话":"会话已归档");
}
function sessionMenu(){
 const items=[["重命名",renameSession,"pen"],["会话计划",showPlan,"list"],["上下文",showContext,"layers"],["运行记录",traceView,"timer"],["导出脱敏记录",exportSession,"files"],["导出会话包",exportBundle,"archive"],["备份与诊断",sessionBackups,"shield"],["连接设备",deviceLinks,"message"]];
 if(state.cfg.desktop_owner)items.push(["在桌面查看",async()=>{
    await api("desktop.show",{thread:state.sel,run:active(state.run)?state.run.id:null});
    inform("已请求在桌面打开。若有审批，请先在桌面处理。");
 },"enter"]);
 if(!active(state.run))items.push(["分叉会话",forkSession,"branch"],["压缩上下文",()=>submit(true),"layers"],[state.archived?"恢复会话":"归档会话",archiveSession,"archive"]);
 menu($("#sessionMenu"),items);
 if(active(state.run))popup.append(node("small","muted","本轮完成后可压缩或分叉。"));
}
async function showContext(){
 const id=state.sel;if(!id){inform("先打开一个会话。");return}
 const rev=openPane("上下文","context",[ib("刷新",showContext,"refresh")]);
 const d=await loadPane(rev,"session.context",{id});if(!d||id!==state.sel)return;
 const latest=d.checkpoints[0],n=x=>x==null?"未知":x.toLocaleString(),k=x=>x<1024?n(x)+" B":(x/1024).toFixed(1)+" KB";
 const usage=node("section","section"),ratio=d.last_effective_window&&d.last_context_tokens!=null?d.last_context_tokens/d.last_effective_window:null;
 const title=node("div","row");
 title.append(node("h3","","最近上报的用量"),node("small","muted end",ratio==null?"未报告窗口":Math.round(ratio*100)+"%"));
 usage.append(title);
 if(ratio!=null){
    const meter=node("progress","contextMeter");
    meter.max=d.last_effective_window;meter.value=d.last_context_tokens;meter.setAttribute("aria-label","上下文窗口用量");
    usage.append(meter);
 }
 usage.append(node("p","",n(d.last_context_tokens)+" / "+n(d.last_effective_window)+" tokens"),
  node("small","muted","自动压缩阈值 · "+(d.configured_threshold==null?"使用模型默认值":n(d.configured_threshold)+" tokens")),
  node("small","muted",d.active?"会话正在运行。结束后将更新用量。":"取自最近一次运行，发送新指令和工具时还会占用空间。"));
 const history=node("section","section");
 history.append(node("h3","","会话历史"),node("p","",n(d.user_messages)+" 条输入 · "+n(d.tool_outputs)+" 条工具结果 · "+k(d.history_bytes)),
  node("small","muted",latest?"上次压缩后新增 "+d.since_checkpoint+" 条输入。原始会话仍保存在本机。":"还没有压缩记录。"));
 const prior=d.last_request?.historical_memory_filtered;
 if(prior)history.append(node("p","muted","最近一轮已隔离 "+n(prior.previews)+" 段旧记忆和 "+n(prior.outputs)+" 条工具结果。聊天原文和早期摘要仍可能提到旧值。"));
 const p=d.last_projection;
 if(p)history.append(node("p","muted","最近一次缩短旧输入时，已摘要的原文从 "+k(p.previous_user_bytes)+" 减至 "+k(p.projected_user_bytes)+"。其中缩短 "+p.shortened+" 条，省略 "+p.omitted+" 条。"));
 if(!active(state.run)&&!d.active)history.append(btn("压缩上下文",()=>submit(true),"layers","btn"));
 const pins=node("section","section"),row=node("div","row");
 row.append(node("h3","","固定值核对"),btn("会话计划",showPlan,"list","btn end"));
 pins.append(row);
 if(!d.pins.length)pins.append(node("p","muted","在计划里填入版本号、路径等固定值，压缩后可逐项检查。"));
 for(const [i,value] of d.pins.entries()){
    const r=node("div","stepRow pinRow"),a=latest?.anchors[i];
    r.dataset.status=a?.in_summary?"completed":a?.in_retained_text?"in_progress":"blocked";
    const label=!a?"等待压缩":a.in_summary?"摘要包含":a.in_retained_text?"仅见原文":"未匹配";
    r.append(node("small","",label),node("div","",value));pins.append(r);
 }
 if(d.pins.length)pins.append(node("small","muted","按当前计划与最近摘要、压缩时保留的文本逐字匹配。发送时还可能缩短旧原文。请用完成条件核对实际结果。"));
 const items=node("section","section");
 items.append(node("h3","","压缩记录 · "+n(d.compactions)));
 if(d.compactions>d.checkpoints.length)items.append(node("small","muted","显示最近 "+d.checkpoints.length+" 次"));
 for(const item of d.checkpoints){
   const entry=node("details","checkpointDetails"),summary=node("summary","","第 "+item.number+" 次 · "+new Date(item.time).toLocaleString("zh-CN"));
   entry.append(summary,node("p","muted",item.retained_items+" 个保留项 · "+k(item.user_text_bytes)+" 用户输入 · "+k(item.instruction_bytes)+" 项目指令"),
    node("p","",item.summary_preview==null?"可能含敏感信息，已隐藏摘要。":item.summary_preview+(item.preview_truncated?"…":"")),
    node("small","muted","摘要 SHA-256 · "+item.summary_sha256));
   items.append(entry);
 }
 pane.append(usage,history,pins);
 if(d.compactions)pane.append(items);
}
const stepLabels={pending:"待处理",in_progress:"进行中",blocked:"已阻塞",completed:"已完成"};
async function showPlan(){
 const id=state.sel;if(!id){inform("先打开一个会话。");return}
 const version=openPane("会话计划","brief",[ib("刷新",showPlan,"refresh")]);
 const data=await loadPane(version,"session.brief",{id});if(!data||id!==state.sel)return;
 const B=data.brief,P=data.progress,A=data.latest_run,checks=A?.verification;
 const done=P.plan.filter(x=>x.status==="completed").length;
 const top=node("section","section"),row=node("div","row");
 row.append(node("h3","","目标"),btn("编辑",()=>editBrief(data),"pen","btn end"));
 if(data.active)row.lastChild.disabled=true;
 top.append(row,node("p","",B.goal||"可把本次任务的目标固定到会话。"));
 if(data.active)top.append(node("small","muted","运行结束后可编辑目标和步骤。"));
 for(const [title,values] of [["固定要求",B.constraints],["固定值",B.pins||[]],["验收项",B.acceptance]]){
    if(!values.length)continue;
    const list=node("ul","briefItems");
    for(const value of values)list.append(node("li","",value));
    top.append(node("h3","",title),list);
 }
 const progress=node("section","section"),heading=node("div","row");
 heading.append(node("h3","","执行步骤"),node("span","muted end",done+" / "+P.plan.length));
 progress.append(heading);
 for(const s of P.plan){
    const row=node("div","stepRow");
    row.dataset.status=s.status;row.append(node("small","",stepLabels[s.status]),node("div","",s.step));progress.append(row);
 }
 if(P.explanation)progress.append(node("p","muted",P.explanation));
 if(!P.plan.length)progress.append(node("p","muted","还没有步骤。可以使用计划模式制定步骤。"));
 if(!data.active){
    progress.append(btn("按计划继续执行",()=>{
       updateMode("work");if(!promptBox.value)promptBox.value="继续当前会话计划，先核对已完成的工作，再处理未完成的步骤并说明验收结果。";
       if(mobile())closePane();promptBox.focus();updateSend();
    },"up","btn"));
 }
 const verify=node("section","section");
 verify.append(node("h3","","最近一次运行的验收"),node("p",checks&&checks.status!=="passed"?"feedback":"muted",
     !checks?"没有运行完成条件检查。":checks.status==="passed"?"完成条件已通过 · 第 "+checks.attempt+" 次":"完成条件未通过 · 第 "+checks.attempt+" 次"));
 for(const r of checks?.checks||[])verify.append(node("p","",(r.status==="passed"?"通过":"未通过")+" · "+r.name));
 verify.append(node("small","muted","步骤由你或模型更新。需要自动核对的文件和命令，请在发送前设置完成条件。"),btn("设置完成条件",limits,"gauge","btn"));
 pane.append(top,progress,verify);
}
function editBrief(data){
 const id=state.sel,n=openDialog("编辑会话计划",true);
 const b=data.brief,goal=field("目标",b.goal,"area"),constraints=field("固定要求 · 每行一项",b.constraints.join("\n"),"area","例如，保留所有对外接口名"),
   pins=field("固定值 · 每行一项",(b.pins||[]).join("\n"),"area","例如，精确版本号或文件路径。可在上下文面板核对。"),
   acceptance=field("验收项 · 每行一项",b.acceptance.join("\n"),"area","例如，核对返回值和测试结果");
 const halves=node("div","fields");halves.append(constraints,acceptance);
 const list=node("div","stack"),rows=[];
 function add(item){
   if(rows.length>=32)throw Error("最多可添加 32 步。");
   const row=node("div","row briefEditor"),step=field("步骤",item.step),status=select("进度",stepLabels,item.status);
   const entry={step,status};rows.push(entry);
   row.append(step,status,ib("移除步骤",()=>{row.remove();rows.splice(rows.indexOf(entry),1);},"trash"));list.append(row);
 }
 for(const item of data.progress.plan)add(item);
 const lines=field=>field.input.value.split("\n").map(x=>x.trim()).filter(Boolean);
 body.append(node("p","muted","这里的内容会在继续本会话时提供给模型。请勿填入凭据。分叉会话独立维护计划。"),goal,halves,pins,list,foot(
  btn("添加步骤",()=>add({step:"",status:"pending"}),"plus","btn"),
  btn("保存计划",async()=>{
    const plan=rows.map(({step,status})=>({step:step.input.value.trim(),status:status.input.value}));
    if(plan.some(x=>!x.step)||plan.filter(x=>x.status==="in_progress").length>1)throw Error("请填写每个步骤，同时最多只能有一个进行中的步骤。");
    await api("session.brief.save",{id,value:{revision:data.revision,brief:{goal:goal.input.value.trim(),constraints:lines(constraints),pins:lines(pins),acceptance:lines(acceptance)},progress:{plan}}});
    if(n!==modalRevision)return;
    closeDialog();if(id===state.sel)await showPlan();
  },null,"primary")));
}
async function deviceLinks(){
 const rev=openDialog("连接设备"),id=state.sel;
 if(!id){closeDialog();return}
 const name=field("设备名称","我的手机"),duration=select("授权时长",{"900":"15 分钟","3600":"1 小时","14400":"4 小时"},"900");
 name.input.maxLength=48;
 const cancel=check("允许停止当前任务",false),guide=check("允许在执行中追加指令",false);
 guide.input.disabled=state.cfg.tools.approval!=="strict";
 const fields=node("div","fields"),out=node("div","section"),list=node("div");
 fields.append(name,duration);
 const explain=node("p","muted","这台设备只能看到本会话的进度。消息、代码和审批留在电脑上。外部设备需要通过自己的安全隧道访问本机相同端口。");
 const refresh=async()=>{
   const grants=await api("remote.list",{id});
   if(rev!==modalRevision)return;
   list.replaceChildren();
   if(!grants.length)list.append(node("p","muted","还没有连接的设备。"));
   for(const item of grants){
    const e=node("div","section"),summary=node("div","row");
    const rights=[item.cancel?"可停止":"",item.steer?"可追加指令":""].filter(Boolean).join(" · ")||"只读";
    const left=item.remaining<60?item.remaining+" 秒":Math.ceil(item.remaining/60)+" 分钟";
    summary.append(node("strong","",item.name),btn("撤销",async()=>{
        await api("remote.revoke",{id:item.id});
        if(out.dataset.grant===item.id){out.replaceChildren();out.hidden=true;}
        await refresh();
    },null,"btn end"));
    e.append(summary,node("div","muted",(item.paired?"已连接 · ":"等待连接 · ")+rights+" · 剩余 "+left));list.append(e);
   }
 };
 out.hidden=true;
 const make=btn("创建一次性链接",async()=>{
    if(!name.input.value.trim()){name.input.focus();return}
    make.disabled=true;
    try{
      const entry=await api("remote.create",{id,name:name.input.value,seconds:Number(duration.input.value),cancel:cancel.input.checked,steer:guide.input.checked});
      if(rev!==modalRevision){await api("remote.revoke",{id:entry.id});return}
      const url=field("2 分钟内打开，仅交给你信任的设备",entry.url);
      url.input.readOnly=true;
      url.input.onfocus=()=>url.input.select();
      out.hidden=false;out.dataset.grant=entry.id;
      out.replaceChildren(url,foot(btn("复制链接",()=>copy(entry.url),"copy","btn")));
      await refresh();
    }finally{make.disabled=false}
 },null,"primary");
 const head=node("div","row");head.append(node("h3","","当前授权"),btn("刷新",refresh,"refresh","end"));
 body.append(explain,fields,cancel,guide,node("p","muted",guide.input.disabled?"如需追加指令，请先在设置中开启逐次审批。":"追加的指令会进入当前对话，工具仍受电脑上的权限限制。"),foot(make),out,head,list);
 await refresh();
}
async function exportSession(){
 const data=await api("session.history",{id:state.sel});
 downloadJson("codeagent-"+data.id,data);
}
function downloadJson(name,data){
 const a=node("a");a.download=name+".json";a.href=URL.createObjectURL(new Blob([JSON.stringify(data,null,2)],{type:"application/json"}));a.click();
 setTimeout(()=>URL.revokeObjectURL(a.href),2000);
}
async function sessionBackups(){
 const n=openDialog("备份与诊断"),id=state.sel;
 body.append(node("p","muted","快照保存在本机，包含原始会话及附件。仅可恢复缺失或损坏的记录。诊断文件包含操作统计，不包含聊天正文。"));
 const buttons=foot();
 if(id&&!active(state.run))buttons.append(btn("备份当前会话",async()=>{await api("session.snapshot",{id});await sessionBackups();inform("已保存本机快照");},"archive","primary"));
 if(id)buttons.append(btn("导出诊断",async()=>downloadJson("diagnostics-"+id,await api("session.diagnostics",{id})),"files","btn"));
 body.append(buttons,node("h3","","项目快照"));
 const data=await api("session.snapshots");if(n!==modalRevision)return;
 if(!data.length)body.append(node("p","muted","还没有备份。"));
 for(const b of data){
  const row=node("section","section");body.append(row);
  if(b.status==="corrupt"){row.append(node("p","feedback","校验失败 · "+b.backup.slice(0,10)));continue}
  const title=state.threads.find(t=>t.id===b.thread_id)?.title||b.thread_id.slice(0,12);
  row.append(node("strong","",title),node("p","muted",new Date(b.created_utc*1000).toLocaleString()+" · "+Math.ceil(b.bytes/1024)+" KiB · "+b.sha256.slice(0,10)));
  row.append(btn("检查恢复条件",async()=>{
   const p=await api("session.recover",{id:b.backup});if(n!==modalRevision)return;
   if(p.status==="unchanged"||p.status==="diverged"){row.append(node("p","muted",p.status==="unchanged"?"记录与快照一致。":"当前记录已变化，保留当前版本。"));return;}
   confirmAction("恢复本机会话",(p.status==="missing"?"会话记录已缺失。":"将先保留损坏记录的副本。")+"\n"+title+"\n"+b.sha256,"恢复",async()=>{
    await api("session.recover",{id:b.backup,apply:true,expected_sha256:p.current_sha256||"missing"});closeDialog();await refreshHistory();await openSession(b.thread_id);
   });
  },"shield","btn"));
 }
}
function bundleDetails(container,bundle){
 const a=bundle.attachments||[];
 container.replaceChildren(node("h3","",bundle.messages.length+" 条消息 · "+a.length+" 个附件"));
 const pre=node("pre","bundleText",bundle.messages.map(m=>(m.role==="user"?"用户":"助手")+" · "+m.text).join("\n\n"));
 pre.tabIndex=0;container.append(pre);
 for(const f of a){
   const d=node("details","section bundleItem"),summary=node("summary","",f.name+" · "+f.bytes.toLocaleString()+" B");
   d.append(summary,node("small","muted","SHA-256 "+f.sha256));
   if(f.media_type==="image/png"){
     const img=node("img");img.alt=f.name;img.src="data:image/png;base64,"+f.base64;d.append(img);
   }else{
     const text=new TextDecoder("utf-8",{fatal:true}).decode(Uint8Array.from(atob(f.base64),c=>c.charCodeAt(0)));
     d.append(node("pre","bundleText",text));
   }
   container.append(d);
 }
}
async function exportBundle(){
 const id=state.sel,n=openDialog("导出会话包");
 const images=check("包含图片原始画面",false),view=node("section"),buttons=foot();
 body.append(node("p","muted","将收录已发送的消息和文本附件。附件使用匿名文件名，图片会移除元数据。脱敏仅覆盖常见凭据，请先核对所有内容，尤其是图片里的文字。"),images,view,buttons);
 let request=0;
 async function preview(){
    const current=++request;
    buttons.replaceChildren();view.replaceChildren(node("p","muted","正在整理附件…"));
    try{
      const bundle=await api("session.bundle",{id,include_images:images.input.checked});
      if(n!==modalRevision||current!==request)return;
      bundleDetails(view,bundle);
      buttons.append(btn("取消",closeDialog,null,"btn"),btn("下载会话包",()=>downloadJson("conversation-"+id,bundle),"files","primary"));
    }catch(e){if(n===modalRevision&&current===request)view.replaceChildren(node("p","feedback",e.message||"无法导出会话包"))}
 }
 images.input.onchange=preview;await preview();
}
function importSession(){
 const n=openDialog("导入对话记录");
 const file=node("input"),preview=node("div");file.type="file";file.accept=".json,application/json";
 body.append(node("p","muted","仅接收 CodeAgent 导出的 JSON 对话。预览后可将其附加为只读参考，历史授权不会生效。"),file,preview);
 file.onchange=()=>run(async()=>{
  preview.replaceChildren();
  const f=file.files[0];if(!f)return;if(f.size>1048576)throw Error("请选择不超过 1 MiB 的对话文件。");
  const bundle=JSON.parse(await f.text()),p=await api("session.import-preview",{bundle});
  if(n!==modalRevision||f!==file.files[0])return;
  bundleDetails(preview,p.preview);
  const include=check("一并发送预览中的附件",false);
  if(p.attachments?.length)preview.append(node("p","muted","默认仅发送消息内容。请先展开并核对附件，图片中可能包含隐私信息。"),include);
  const sendAttachments=()=>!!p.attachments?.length&&include.input.checked;
  preview.append(foot(btn("取消",closeDialog,null,"btn"),btn("附加到新对话",async()=>{
   const withFiles=sendAttachments();
   const ref=await api("session.import",{bundle});if(n!==modalRevision||f!==file.files[0])return;
   closeDialog();newChat();state.files=state.files.filter(f=>!f.reference);state.files.push({reference:ref.reference,include:withFiles});renderChips();promptBox.focus();
  },null,"primary")));
 });
}
function searchSessions(){
 const n=openDialog(state.archived?"搜索已归档的会话":"搜索会话");
 const input=node("input"),results=node("div");input.placeholder="搜索标题、消息或会话 ID";body.append(input,foot(btn("导入记录",importSession,"files","btn"),btn("本机快照",sessionBackups,"archive","btn")),results);input.focus();
 let version=0,debounce;
 const search=async(v,offset=0)=>{
  const rows=await api("session.list",{archived:state.archived,query:input.value,limit:51,offset});
  if(n!==modalRevision||v!==version)return;
  if(!offset)results.replaceChildren();
  else results.querySelector(".more")?.remove();
  if(!offset&&!rows.length)results.append(node("p","emptyPane","没有匹配的会话"));
  for(const row of rows.slice(0,50)){
   const b=btn(row.title||row.id,()=>{closeDialog();return openSession(row.id,row)},"message");b.append(node("small","end",age(row.modified_ms)));results.append(b);
  }
  if(rows.length>50)results.append(btn("加载更多结果",async ev=>{
    const b=ev.target.closest("button");b.disabled=true;
    try{await search(v,offset+50)}finally{b.disabled=false;}
  },"down","nav more"));
 };
 input.oninput=()=>{
   clearTimeout(debounce);const v=++version;results.replaceChildren(node("p","muted","正在搜索…"));
   debounce=setTimeout(()=>{if(n===modalRevision)run(search,v)},180);
 };
 return search(++version);
}

function openPane(title,key,actions=[]){
 refreshPaneList=null;
 closeRail();paneRevision++;state.panel=key;$("#inspector").hidden=false;
 $("#paneTitle").textContent=title;$("#paneActions").replaceChildren(...actions);
 pane.replaceChildren();pane.scrollTop=0;
 for(const b of $$("header [data-act]"))b.classList.toggle("active",b.dataset.act===key);
 return paneRevision;
}
function closePane(){refreshPaneList=null;state.panel="";paneRevision++;$("#inspector").hidden=true;pane.replaceChildren();for(const b of $$("header .active"))b.classList.remove("active");}
async function loadPane(version,method,p={}){
 try{const value=await api(method,p);return version===paneRevision?value:null;}
 catch(e){if(version===paneRevision)pane.append(node("div","feedback",errMsg(e)));return null;}
}
function lineView(text,diff=false,highlight=0){
 const pre=node("pre","previewText"),lines=text.split("\n");let offset=0;
 function more(){
  const count=Math.min(lines.length,offset+600);
  for(;offset<count;offset++){
   const l=lines[offset];
   const css=diff?(/^(--- |\+\+\+ |@@|diff --|index )/.test(l)?"meta":l.startsWith("+")?"insert":l.startsWith("-")?"remove":""):offset+1===highlight?"selected":"";
   const s=node("span",css);
   if(!diff)s.append(node("b","",offset+1));s.append(document.createTextNode(l||" "));pre.append(s);
  }
  if(offset<lines.length){
    const b=btn("加载更多行",()=>{b.remove();more()},"down","btn");pre.append(b);
  }
 }
 more();return pre;
}
async function showFiles(){
 const version=openPane("项目文件","files",[ib("输出文件",artifacts,"archive"),ib("新建文件",createFile,"plus"),ib("刷新",showFiles,"refresh")]);
 const input=node("input","search");input.placeholder="按文件名查找，或搜索内容";
 const content=check("在文件内容中搜索正则表达式",false),results=node("div");
 const details=node("details","tool"),hidden=check("包含隐藏文件",false),multi=check("允许跨行匹配",false),literal=check("按字面量搜索",false),ignoreCase=check("忽略大小写",false);
 details.append(node("summary","","搜索选项"),hidden,multi,literal,ignoreCase);
 pane.append(input,content,details,results);
 let latest=0,timer;
 refreshPaneList=()=>{if(paneRevision===version&&pane.scrollTop===0)return list();};
 const list=async(offset=0)=>{
   let q=input.value.trim(),n=++latest;
   const p={limit:200,offset,hidden:hidden.input.checked};if(content.input.checked&&q)Object.assign(p,{pattern:q,multiline:multi.input.checked,literal:literal.input.checked,ignore_case:ignoreCase.input.checked,context:1});
   else if(q)p.glob="**/*"+q.replace(/[\\*?[\]{}]/g,"\\$&")+"*";
   let data;
   try{data=await api(p.pattern?"grep":"files",p)}
   catch(e){if(n===latest)results.replaceChildren(node("p","feedback",errMsg(e)));return}
   if(version!==paneRevision||n!==latest)return;
   if(!offset)results.replaceChildren();
   if(!data.results.length)results.append(node("p","emptyPane",q?"没有找到匹配的文件":"此目录中没有可见文件"));
   for(const r of data.results){
    const path=typeof r==="string"?r:r.path;
    const item=btn(path+(r.line?"  ·  "+r.line:""),()=>showFile(path,r.line),/\.(png|jpg|gif|webp|jpeg)$/i.test(path)?"image":"files");
    item.title=path;results.append(item);
    if(r.line){
      const excerpt=node("details","tool");
      excerpt.append(node("summary","ellipsis",r.text),node("pre","", [...(r.before||[]),r,...(r.after||[])].map(x=>x.line+"  "+x.text).join("\n")));
      results.append(excerpt);
    }
   }
   if(data.next_offset!=null){
      const next=btn("加载更多结果",()=>{next.remove();return list(data.next_offset)},"down","btn");results.append(next);
   }else if(data.truncated)results.append(node("p","muted","只显示部分结果。输入更具体的文件名或表达式继续查找。"));
   if(data.skipped)results.append(node("small","muted","已略过 "+data.skipped+" 个超限、二进制或不可读取的文件。"));
 };
 input.oninput=()=>{clearTimeout(timer);timer=setTimeout(()=>run(list),190)};
 for(const v of [content,hidden,multi,literal,ignoreCase])v.input.onchange=()=>run(list);
 await list();
}
function rangeDialog(f,line){
 openDialog("引用选区");
 const first=field("起始行",line||1,"number"),last=field("结束行",Math.min((line||1)+79,f.lines),"number");
 const group=node("div","fields compact");group.append(first,last);
 body.append(node("p","muted",f.path+" · 共 "+f.lines+" 行"),group,foot(btn("取消",closeDialog,null,"btn"),btn("添加选区",()=>{
   const a=Number(first.input.value),b=Number(last.input.value);
   if(!Number.isInteger(a)||!Number.isInteger(b)||a<1||b>f.lines||b<a)throw Error("请输入有效的行号范围。");
   attach(f,a,b);
 },null,"primary")));
}
async function showFile(path,line){
 const back=ib("返回文件",showFiles,"left"),version=openPane(pathLabel(path),"files",[back]);
 const f=await loadPane(version,"preview",{path});if(!f)return;
 $("#paneActions").append(ib("保存到输出文件",async()=>{
  const a=await api("artifact.archive",{path,expected_sha256:f.sha256});if(version===paneRevision)await showArtifact(a);
 },"archive"),btn("引用",()=>attach(f),"clip","btn"));
 pane.append(node("p","muted",path+" · "+f.bytes.toLocaleString()+" B · "+f.sha256.slice(0,10)));
 if(f.src){
  const img=node("img","preview");img.src=f.src;img.alt=path;pane.append(img,node("p","muted",f.width+" × "+f.height+" · "+f.mime));return;
 }
 const bar=node("div","row");
 if(f.lines)bar.append(btn("引用行",()=>rangeDialog(f,line),"list","muted"));
 if(state.cfg.features.patch&&state.cfg.tools.execution==="workspace_write")bar.append(btn("编辑",()=>editFile(f),"pen","muted"));
 if(state.cfg.host_exec)bar.append(btn("代码导航",()=>language(f,line),"search","muted"));
 bar.append(btn("查看归属",async()=>{
   const d=await loadPane(version,"git.blame",{path});if(d){openDialog("Git Blame",true);body.append(node("pre","",d.text));}
 },"branch","muted"));
 pane.append(bar,lineView(f.text,false,line));
 if(line)pane.querySelector(".selected")?.scrollIntoView({block:"center"});
}
async function language(f,line=1){
 const n=openDialog("代码导航",true);
 if(!requireHost())return;
 const running=await api("language.list");if(n!==modalRevision)return;
 const ext=f.path.split(".").pop().toLowerCase();
 const servers=running.filter(s=>s.extensions.some(t=>t.toLowerCase()===ext));
 body.append(node("p","muted",f.path+" · "+f.sha256.slice(0,10)));
 if(!servers.length){
  body.append(node("p","feedback","这个文件类型还没有语言服务。在主目录的 integrations.json 中登记可执行程序，再在 language-servers.json 选择扩展名。"));
  return;
 }
 const server=select("语言服务",Object.fromEntries(servers.map(s=>[s.name,s.name+(s.available?"":" · 未安装")])),servers[0].name);
 const op=select("查询内容",{symbols:"文档符号",definition:"转到定义",references:"查找引用",hover:"悬停说明",diagnostics:"诊断"},"symbols");
 const controls=node("div","fields"),position=node("div","fields compact");
 const row=field("行号",line||1,"number"),col=field("列号 · UTF-16",1,"number");
 row.input.min=col.input.min=1;row.input.max=String(f.lines+1);
 controls.append(server,op);position.append(row,col);
 const output=node("div","section");
 const submit=btn("查询",async()=>{
   if(!position.hidden&&(!row.input.reportValidity()||!col.input.reportValidity()||!row.input.value||!col.input.value))return;
   const request={path:f.path,operation:op.input.value,server:server.input.value,sha256:f.sha256,
    line:position.hidden?0:Number(row.input.value)-1,column:position.hidden?0:Number(col.input.value)-1};
   const change=flag=>{for(const item of [submit,server.input,op.input,row.input,col.input])item.disabled=flag;};
   change(true);
   const status=node("p","muted","正在分析当前文件…");status.setAttribute("role","status");output.replaceChildren(status);
   try{
    const r=await api("language.query",request);if(n!==modalRevision)return;
    const labels={1:"错误",2:"警告",3:"提示",4:"建议"};
    output.replaceChildren(node("p","muted",r.entries.length+" 个位置 · "+(r.transport==="pull"?"主动获取":r.transport==="push"?"服务推送":"当前版本")
      +(r.omitted_locations?" · 已省略 "+r.omitted_locations+" 个位置":"")));
    if(r.hover)output.append(node("pre","",r.hover));
    if(!r.hover&&!r.entries.length)output.append(node("p","",request.operation==="diagnostics"?"服务未报告问题":"未找到相关内容"));
    for(const item of r.entries){
     const title=[labels[item.severity],item.label||item.path].filter(Boolean).join(" · ");
     const button=btn(title,async()=>{
       if(item.path===f.path){
          const current=await api("preview",{path:f.path});
          if(current.sha256!==r.content_sha256)throw Error("文件已经变化，请重新打开后查询。");
       }
       closeDialog();await showFile(item.path,item.line+1);
     },"files","nav");
     button.title=item.label;button.append(node("small","end",item.path+" · "+(item.line+1)+":"+(item.column+1)));output.append(button);
     if(item.severity&&item.label)output.append(node("p","",item.label));
    }
   }catch(e){
    if(n===modalRevision)output.replaceChildren(node("p","feedback",errMsg(e)),foot(btn("重新打开文件",()=>{closeDialog();return showFile(f.path,line)},"refresh","btn")));
   }finally{change(false);}
 },"search","primary");
 const reset=()=>{
   position.hidden=!["definition","references","hover"].includes(op.input.value);
   submit.disabled=!servers.find(s=>s.name===server.input.value)?.available;
   output.replaceChildren();
 };
 op.input.onchange=server.input.onchange=row.input.oninput=col.input.oninput=reset;
 reset();
 body.append(controls,position,node("p","muted","行、列从 1 开始。查询会运行本机已配置的程序，语言服务可读取项目。"),foot(submit),output);
}
async function artifacts(){
 const v=openPane("输出文件","files",[ib("项目文件",showFiles,"left"),ib("管理保留期限",artifactRetention,"timer"),ib("刷新",artifacts,"refresh")]);
 const rows=await loadPane(v,"artifact.list");if(!rows)return;
 if(!rows.length)pane.append(node("p","emptyPane","在文件预览中点保存，或运行终端、浏览器与文档工具后，在这里查看完整输出。"));
 for(const a of rows){
  const label=a.sources[0]||({browser:"页面内容",screenshot:"浏览器截图",terminal:"终端输出",integration:"扩展输出",execution:"命令输出",ssh:"远程输出",media:"文档与媒体"})[a.origins[0]]||a.sha256.slice(0,12);
  const row=node("section","section"),bar=node("div","row");
  bar.append(btn(trimText(label,58),()=>showArtifact(a),"files"),btn(a.pinned?"取消固定":"固定",async()=>{
    await api("artifact.pin",{id:a.sha256,pin:!a.pinned});if(v===paneRevision)await artifacts();
  },null,"end muted"));
  row.append(bar,node("small","muted",a.mime+" · "+a.bytes.toLocaleString()+" B · "+age(a.updated_ms)+" · "+a.sha256.slice(0,10)));pane.append(row);
 }
}
async function artifactRetention(){
 const n=openDialog("管理输出文件"),age=field("保留最近的天数",30,"number");
 body.append(age,node("p","muted","仅清理没有引用的输出。固定文件、会话引用、检查点和备份会保留。"),foot(btn("预览候选项",async()=>{
  const days=Number(age.input.value);if(!age.input.value||!Number.isInteger(days)||days<0||days>36500)throw Error("请填写 0 至 36500 的整数。");
  const v=await api("artifact.cleanup",{days});if(n!==modalRevision)return;
  if(!v.candidates.length){body.append(node("p","muted","没有可清理的输出。"));return}
  confirmAction("删除未引用的输出",v.candidates.length+" 个文件 · "+v.bytes.toLocaleString()+" B\n\n"+v.candidates.join("\n"),"确认删除",async()=>{
   await api("artifact.cleanup",{days,revision:v.revision});await artifacts();
  });
 },null,"primary")));
}
async function showArtifact(a){
 const v=openPane("输出预览","files",[ib("返回输出列表",artifacts,"left"),ib("复制 SHA-256",()=>copy(a.sha256),"copy")]);
 const id=a.sha256,chunks=[];
 pane.append(node("p","muted",a.mime+" · "+a.bytes.toLocaleString()+" B · "+id));
 let offset=0;
 while(offset!=null){
  const page=await loadPane(v,"artifact.page",{id,offset});if(!page)return;
  chunks.push(Uint8Array.from(atob(page.base64),v=>v.charCodeAt(0)));offset=page.next;
 }
 const blob=new Blob(chunks,{type:a.mime});
 if(blob.size!==a.bytes)throw Error("输出大小与记录不符。");
 const hash=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",await blob.arrayBuffer())),n=>n.toString(16).padStart(2,"0")).join("");
 if(hash!==id)throw Error("输出校验失败。");
 if(v!==paneRevision)return;
 pane.append(btn("下载文件",()=>{
   const ext={"image/png":".png","image/jpeg":".jpg","application/json":".json","text/plain":".txt","text/html":".html.txt","application/pdf":".pdf","audio/mpeg":".mp3","audio/wav":".wav","video/mp4":".mp4","video/webm":".webm","application/zip":".zip","image/webp":".webp","image/gif":".gif"}[a.mime]||".bin";
   const base=a.name?.split("/").pop()?.replace(/\.[^.]+$/,"").replace(/[^a-zA-Z0-9_\u4e00-\u9fff-]/g,"_").slice(0,80);
   const link=node("a");link.download=(base||"codeagent-"+id.slice(0,12))+ext;
   link.href=URL.createObjectURL(blob);link.click();setTimeout(()=>URL.revokeObjectURL(link.href),3000);
 },"down","btn"));
 if(/^image\/(png|jpeg|webp|gif)$/.test(a.mime)){
  const img=node("img","preview");img.alt="输出图片";const reader=new FileReader();
  reader.onload=()=>{if(v===paneRevision)img.src=reader.result;};reader.readAsDataURL(blob);pane.append(img);
 }else if(/^(audio\/(wav|mpeg)|video\/(mp4|webm))$/.test(a.mime)){
  const player=node(a.mime.split("/")[0],"preview");player.controls=true;player.preload="metadata";
  const reader=new FileReader();reader.onload=()=>{if(v===paneRevision)player.src=reader.result;};reader.readAsDataURL(blob);pane.append(player);
 }else if(a.mime.startsWith("text/")||a.mime==="application/json"){
  const content=await blob.slice(0,1048576).text();if(v!==paneRevision)return;
  if(blob.size>1048576)pane.append(node("p","muted","正在显示前 1 MiB，下载可查看完整内容。"));
  pane.append(lineView(stripAnsi(content)));
 }else pane.append(node("p","muted","此格式仅支持下载。"));
}
function createFile(){editFile({path:"",text:""});}
function editFile(f){
 const creating=!f.path;openDialog(creating?"新建文件":"编辑文件",true);
 const name=field("项目相对路径",f.path),text=field("内容",f.text,"area");
 name.input.readOnly=!creating;text.input.rows=14;text.input.spellcheck=false;
 const save=async()=>{
  const path=name.input.value;
  if(!path)throw Error("请输入文件名。");
  const value=f.text.includes("\r\n")?text.input.value.replaceAll("\n","\r\n"):text.input.value;
  await api("edit",{path,text:value,operation:creating?"create":"replace",expected_sha256:f.sha256});closeDialog();
  inform("已保存并创建检查点");await showFile(path);
 };
 body.append(name,text,foot(node("small","","保存会创建可撤销的检查点"),btn("取消",closeDialog,null,"btn"),btn("保存",save,null,"primary")));
}
function patchEditor(){
 const revision=openDialog("应用补丁",true),alive=()=>revision===modalRevision&&dialog.open;
 const raw=field("补丁内容","","area","*** Begin Patch\n*** Update File: …\n@@\n-旧内容\n+新内容\n*** End Patch");
 raw.input.rows=9;raw.input.classList.add("patchText");raw.input.spellcheck=false;
 const output=node("div"),note=node("p","muted","使用项目相对路径。预览不会改动项目，确认后生成一个可回退的检查点。");
 const preview=btn("预览变更",async()=>{
  const input=raw.input.value;
  if(!input.trim())throw Error("请先粘贴补丁。");
  const ticket=++version;
  output.replaceChildren(node("p","muted","正在核对文件…"));
  preview.disabled=true;
  try{
   const r=await api("patch.preview",{input});
   if(!alive()||ticket!==version)return;
   output.replaceChildren(node("h3","",r.proposed.length+" 个文件待核对"));
   for(const f of r.proposed){
    const line=node("div","row"),label=!f.before?"新建":!f.after?"删除":"修改";
    line.append(node("small","muted",label),node("strong","",f.path));
    output.append(line,lineView(f.unified||"空文件",true));
   }
   const approve=btn("确认写入",async()=>{
    if(waiting||ticket!==version||raw.input.value!==input)return;
    waiting=approve.disabled=raw.input.disabled=preview.disabled=true;
    try{
     const saved=await api("patch.apply",{input,approve:r.scope_sha256});
     if(!alive()){inform("补丁已保存，可在检查点中核对。");return;}
     closeDialog();inform("补丁已保存并创建检查点");await checkpoint(saved.id);
    }catch(e){
     if(alive()){clear();output.append(node("p","feedback","写入未确认，请先在检查点中核对，再重新预览。"));}
     throw e;
    }finally{waiting=raw.input.disabled=preview.disabled=false;}
   },"check","primary");
   output.append(foot(node("small","muted","10 分钟内有效，仅限本次变更"),btn("放弃",closeDialog,null,"btn"),approve));
   output.scrollIntoView({block:"start"});
  }catch(e){if(ticket===version)output.replaceChildren(node("p","feedback",errMsg(e)));}
  finally{if(!waiting)preview.disabled=false;}
 },"diff","btn");
 let version=0,waiting=false;
 function clear(){version++;output.replaceChildren();}
 raw.input.oninput=clear;
 body.append(note,raw,foot(preview),output);raw.input.focus();
}
async function showDiff(){
 const version=openPane("工作区变更","diff",[ib("应用补丁",patchEditor,"pen"),btn("检查点",checkpoints,"timer","btn"),ib("刷新",showDiff,"refresh")]);
 refreshPaneList=()=>{if(paneRevision===version&&pane.scrollTop===0)return showDiff();};
 const data=await loadPane(version,"diff");if(!data)return;
 const lines=data.text.split("\n"),added=lines.filter(l=>l.startsWith("+")&&!l.startsWith("+++ ")).length,
 removed=lines.filter(l=>l.startsWith("-")&&!l.startsWith("--- ")).length;
 const filtered=lines.filter(l=>l&&!["Staged changes","Unstaged changes"].includes(l));
 if(!filtered.length){pane.append(node("p","emptyPane","工作区没有变更"));return;}
 const count=node("div","row");count.append(node("strong","", "+"+added+"  −"+removed),btn("审查变更",()=>{fill("请审查当前变更，按严重程度列出问题、位置和验证方法。","review");if(mobile())closePane();},"scan","end btn"));
 const [staged,unstaged]=data.text.replace(/^Staged changes\r?\n/,"").split(/\r?\nUnstaged changes\r?\n/);
 pane.append(count);
 for(const [label,part] of [["已暂存",staged],["未暂存",unstaged]]){
   const text=part?.trimEnd()||"";
   pane.append(node("p","muted",text?label:label+" · 暂无变更"));
   if(text)pane.append(lineView(text,true));
 }
}
const checkpointState={pending:"写入待核实",applied:"已应用",undo_pending:"回退待核实",undone:"已回退",before:"与变更前一致",after:"与变更后一致",diverged:"另有修改"};
function checkpointSource(row){
 const name=row.thread_id?(state.threads.find(t=>t.id===row.thread_id)?.title||"会话 "+row.thread_id.slice(0,8)):row.created_ms?"手动编辑":"早期记录";
 return (row.created_ms?new Date(row.created_ms).toLocaleString("zh-CN")+" · ":"")+name;
}
async function checkpoints(){
 const version=openPane("项目检查点","diff",[ib("返回差异",showDiff,"left")]);
 const list=await loadPane(version,"checkpoints");if(!list)return;
 if(!list.length)pane.append(node("p","emptyPane","还没有通过版本化编辑创建的检查点"));
 for(const row of list){
  const b=btn(row.files.map(f=>f.path).join("、"),()=>checkpoint(row.id),"files");
  const group=node("div","section");
  b.append(node("small","end",checkpointState[row.status]||row.status));b.title=row.id;group.append(b,node("small","muted",checkpointSource(row)));pane.append(group);
 }
}
async function checkpoint(id){
 const version=openPane("检查点 "+id.slice(0,8),"diff",[ib("返回列表",checkpoints,"left")]);
 const data=await loadPane(version,"checkpoints",{id});if(!data)return;
 pane.append(node("p","muted",checkpointSource(data.edit)),node("p","",checkpointState[data.edit.status]||data.edit.status));
 if(data.edit.status==="undone")pane.append(node("p","muted","下方是当时的修改，已从工作区回退。"));
 if(data.edit.thread_id)pane.append(btn("打开来源会话",async()=>{closePane();await openSession(data.edit.thread_id)},"message","btn"));
 for(const [i,file] of data.edit.files.entries()){
   const current=data.current[i];
   if(current==="diverged"||current==="after"&&file.after||current==="before"&&file.before){
     pane.append(btn("查看当前文件 · "+file.path,()=>showFile(file.path),"files","nav"));
   }
 }
 for(const [i,f] of data.diff.entries()){pane.append(node("strong","",f.path),node("p","muted",checkpointState[data.current[i]]),lineView(f.unified||"无法预览该内容",true))}
 if(data.current.includes("diverged"))pane.append(node("p","feedback","文件已经发生其他变化，不能回退。"));
 else if(data.edit.status==="applied"&&data.current.includes("before"))pane.append(node("p","feedback","文件已被其他操作还原，请核实当前内容。"));
 else if(["applied","pending","undo_pending"].includes(data.edit.status))pane.append(foot(btn("回退这些文件",()=>confirmAction("回退检查点",data.diff.map(f=>f.path).join("\n")+"\n只恢复列出的文件，外部操作不会撤销。","确认回退",async()=>{
   await api("rewind",{id});await checkpoint(id);
 }),"undo","btn")));
}
const pullStatus={approval_required:"尚未提交",created:"已创建合并请求",already_open:"远程已有合并请求",
 outcome_unknown:"提交结果待核对",review_required:"分支或状态已有变化",rejected:"远程未接受请求"};
async function pullForm(initial={}){
 const n=openDialog("新建合并请求",true);if(!requireHost())return;
 const [targets,receipts]=await Promise.all([api("pull.list"),api("pull.receipts")]);if(n!==modalRevision)return;
 body.append(node("p","muted","先核对本地已提交的修改。确认提交后才会联系所选服务。两个分支都需要已存在于同一远程仓库，且与本地提交一致。"));
 if(!targets.length){
   body.append(node("p","","请在用户目录的 pulls.json 绑定本项目、目标仓库和凭据变量。"));
 }else{
   const choice=select("目标仓库与分支",Object.fromEntries(targets.map(v=>[v.target,(v.service==="gitea"?"Gitea":"GitHub")+" · "+v.repository+" / "+v.base+(v.fixture?" · 本地测试":"")])),initial.target||targets[0].target);
   const head=field("源分支",initial.head),title=field("标题",initial.title),note=field("说明",initial.body,"area","说明改动、验证方法与剩余风险"),
     draft=check("创建为草稿",initial.draft??true),cols=node("div","fields");cols.append(head,choice);
   const detail=node("p","muted"),ack=check("我已核对目标服务，准备发起正式请求",false);
   const refreshTarget=()=>{
      const target=targets.find(v=>v.target===choice.input.value);
      const unsupported=target?.draft_supported===false;
      draft.hidden=unsupported;draft.input.disabled=unsupported;ack.hidden=!unsupported;
      ack.input.checked=false;
      if(unsupported)draft.input.checked=false;
      detail.textContent=target?.service==="gitea"?
        target.endpoint+" · "+(unsupported?"未配置草稿前缀，只能提交正式请求。":"草稿将在标题前加上 "+target.draft_prefix+"。请确认服务端使用这个前缀。"):
        target?.endpoint||"";
   };
   choice.input.onchange=()=>{draft.input.checked=true;refreshTarget();};refreshTarget();
   body.append(cols,detail,title,note,draft,ack,foot(btn("预览合并请求",async()=>{
      if(draft.input.disabled&&!ack.input.checked)throw Error("请先确认要向该服务发起正式请求。");
      const proposal={target:choice.input.value,head:head.input.value.trim(),title:title.input.value.trim(),body:note.input.value,draft:draft.input.checked};
      if(!proposal.title||!proposal.head)throw Error("请填写源分支和标题。");
      const value=await api("pull.preview",{proposal});if(n===modalRevision)pullPreview(value,proposal);
   },"git","primary")));
 }
 if(receipts.length)body.append(node("h3","","最近提交"));
 for(const row of receipts){
    const b=btn(row.head+" → "+row.base,()=>pullReceipt(row),"branch");b.append(node("small","end",pullStatus[row.status]||"待核对"));body.append(b);
 }
}
function pullPreview(v,proposal){
 const p=v.preview,d=p.destination,r=p.request;
 if(typeof p.draft!=="boolean"||p.draft!==proposal.draft)throw Error("草稿状态和请求不符，请重新预览。");
 const n=openDialog("核对合并请求",true);
 body.append(node("p","",(d.service==="gitea"?"Gitea":"GitHub")+" · "+d.repository+" · "+(p.draft?"草稿":"正式请求")),node("small","muted",d.endpoint),
    node("pre","",r.head+"  "+p.head_sha+"\n→ "+r.base+"  "+p.base_sha),node("h3","",r.title),
    node("pre","",r.body||"无说明"),node("h3","","已提交的变更"),node("pre","",p.commits+"\n\n"+p.stat),
    node("p","muted","确认后将核对两端提交并发送标题、说明和分支信息。不会推送文件、合并代码或自动重试。此授权仅可用一次，10 分钟后失效。"));
 const feedback=node("div","");
 const back=btn("返回编辑",()=>pullForm(proposal),"left","btn");
 const send=btn(p.draft?"确认创建草稿":"确认创建合并请求",async()=>{
   send.disabled=true;back.disabled=true;
   feedback.textContent="正在核对远程分支…";
   let result;
   try{result=await api("pull.create",{id:v.scope_sha256,proposal});}
   catch(e){
     if(n!==modalRevision)return;
     const receipt=await api("pull.status",{id:v.scope_sha256}).catch(()=>null);
     if(receipt&&receipt.status!=="approval_required")result=receipt;
     else {
        feedback.className="feedback";feedback.textContent=errMsg(e)+" 请先核对最近提交记录和远程状态。";
        back.disabled=false;return;
     }
   }
   if(n===modalRevision)pullReceipt(result);else inform(pullStatus[result.status]||"已收到远程响应");
 },null,"primary");
 body.append(feedback,foot(back,send));
}
function pullReceipt(r){
 const n=openDialog(pullStatus[r.status]||"合并请求记录",true);
 body.append(node("p","",r.target+" · "+r.head+" → "+r.base),node("p","muted","授权记录 "+r.scope_sha256));
 if(r.http_status)body.append(node("small","muted","HTTP "+r.http_status));
 const summary=x=>{
   body.append(node("h3","","#"+x.number+" · "+(x.state==="open"?"打开":"关闭")+(x.draft?" · 草稿":"")),
       node("p",x.matches?"muted":"feedback",x.matches?"分支提交和草稿状态与预览一致。":"分支提交或草稿状态有变化，请在远程核对。"));
   if(x.url)body.append(node("p","",x.url),btn("复制链接",()=>copy(x.url),"copy","btn"));
 };
 if(r.remote)summary(r.remote);
 if(["outcome_unknown","review_required"].includes(r.status))body.append(node("p","feedback","不要重复创建。请核查远程仓库中的结果。"));
 if(r.candidates){
    body.append(node("h3","","同源和目标分支的最近请求"),node("small","muted","匹配项可能由其他人创建，请核对提交者、内容和时间。"));
    if(!r.candidates.length)body.append(node("p","muted","暂未找到匹配请求。"));
    for(const x of r.candidates)summary(x);
 }
 body.append(foot(btn("返回",()=>pullForm({head:r.head}),"left","btn"),btn("核对远程状态",async()=>{
     const next=await api("pull.reconcile",{id:r.scope_sha256});if(n===modalRevision)pullReceipt(next);
 },"refresh","btn")));
}
function treeCall(action,name,value,revision){return api("worktree",{action,name,value,revision});}
async function treeSync(name,back){
 const n=openDialog("同步预览",true);
 const d=await treeCall("sync",name);if(n!==modalRevision)return;
 const title={same:"两个目录已经同步",fast_forward:"主目录可快进",behind:"工作树落后于主目录",conflict:"需要解决 "+d.conflicts.length+" 个冲突",diverged:"两个分支可以合并"}[d.kind];
 body.append(node("h3","",title),node("p","muted","共同起点  "+d.base.slice(0,10)));
 if(d.conflicts.length)body.append(node("pre","feedback",d.conflicts.join("\n")));
 for(const [label,hash,part] of [["主目录",d.primary,d.primary_diff],["工作树",d.head,d.worker_diff]]){
  body.append(node("h3","",label+"  ·  "+hash.slice(0,10)),part?lineView(part,true):node("p","muted","没有新增变更"));
 }
 const actions=foot(btn("返回工作树",back,"left","btn"));
 if(["diverged","conflict"].includes(d.kind)){
  body.append(node("p","muted","将主目录的提交合入独立工作树，保留未提交状态。解决冲突、提交并验证后，才能快进主目录。"));
  actions.append(btn("同步到工作树",()=>confirmAction("同步到工作树",
   "主目录提交  "+d.primary+"\n工作树提交  "+d.head+"\n"+title+"\n主目录将保持原样。","确认同步",async()=>{
    await treeCall("sync",name,d.scope_sha256);await back();
   }),"branch","primary"));
 }
 body.append(actions);
}
async function treeConflict(name,path,revision,back,draft){
 const n=openDialog("处理冲突",true);
 const d=await treeCall("conflict",name,path);if(n!==modalRevision)return;
 body.append(node("strong","",path),node("p","muted","对照两个版本，在下方编辑合并结果。保存后仍需暂存这个文件。"));
 if(d.base){
  const details=node("details","ancestor");details.append(node("summary","","共同版本"),lineView(d.base.text));body.append(details);
 }
 const fields=node("div","fields mergeSides");
 const result=field("合并结果",draft??d.current.text,"area");
 if(draft!=null){
  const now=node("details","ancestor");now.open=true;now.append(node("summary","","文件已更改，展开核对磁盘版本"),lineView(d.current.text));
  body.append(now,node("p","muted","已保留上次编辑的草稿。请对照新文件再保存。"));
 }
 result.input.className="patchText";result.input.spellcheck=false;result.input.rows=8;
 function showSides(){
  fields.replaceChildren();
  for(const [title,obj] of [["工作树",d.worker],["主目录",d.incoming]]){
   const col=node("div","mergeSide");
   col.append(node("h3","",title),lineView(obj.text),btn("采用"+title+"版本",()=>{
    result.input.value=obj.text;result.input.focus();validate();
   },"down","btn"));
   fields.append(col);
  }
 }
 showSides();
 const note=node("small","muted");
 const save=btn("保存合并结果",async ev=>{
  const b=ev.target.closest("button");b.disabled=true;result.input.disabled=true;
  try{
   const data={path,expected_sha256:d.current.sha256,index_sha256:d.index_sha256,text:result.input.value};
   await treeCall("resolve",name,JSON.stringify(data),revision);
   if(n===modalRevision){await back();inform("已保存到工作树，请确认内容并暂存。");}
  }catch(e){
   if(n!==modalRevision)return;
   if(!errMsg(e).includes("worktree_changed"))throw e;
   inform("冲突文件已更改，草稿保留在下方。");
   $("#dialogBody .dialogNotice").append(btn("对照最新文件",async()=>{
    const latest=await treeCall("compare",name);
    if(n===modalRevision)await treeConflict(name,path,latest.revision,back,result.input.value);
   },"refresh","btn"));
  }finally{result.input.disabled=false;b.disabled=false}
 },"check","primary");
 function validate(){
  const unresolved=/^(?:<{7,}|>{7,}|={7,}|\|{7,})(?:\s|$)/m.test(result.input.value);
  save.disabled=unresolved;
  note.textContent=unresolved?"请先移除所有冲突标记。":"仅写入工作树，改动可通过检查点恢复。";
 }
 result.input.oninput=validate;validate();
 const controls=foot(btn("返回工作树",back,"left","btn"),btn("恢复原稿",()=>{
  result.input.value=d.current.text;validate();
 },"refresh","btn"),save);
 controls.classList.add("mergeControls");
 body.append(fields,result,note,controls);
}

const treeAction={create:"创建",stage:"暂存",commit:"提交",merge:"合并到主目录",sync:"同步到工作树",remove:"移除"};
const treeOutcome={applied:"已执行",conflicted:"存在冲突",git_failed:"Git 返回失败",outcome_unknown:"结果待核对",
 reviewed_applied:"已核对 · 生效",reviewed_absent:"已核对 · 未生效",reviewed_partial:"已核对 · 部分生效"};
async function treeReceipts(){
 const n=openDialog("工作树操作记录",true);
 const report=await readTreeDialog(n,"receipts",treeReceipts);if(!report)return;
 body.append(foot(btn("全部工作树",treeList,"left","btn"),node("small","muted","最近 64 次 Git 写入")));
 if(report.review_required)body.append(node("p","feedback","有操作在确认结果前中断。请先检查主目录和独立工作树的提交、暂存区及文件。记录结果后才能继续写入。"));
 if(!report.entries.length)body.append(node("p","emptyPane","暂无操作记录"));
 for(const r of report.entries){
   const detail=node("details","ancestor"),label=(treeAction[r.action]||r.action)+" · "+r.worktree;
   detail.append(node("summary","",label+"　"+treeOutcome[r.state]),
      node("p","muted",new Date(r.started_ms).toLocaleString()+" · "+r.id),
      node("pre","",[r.base?"执行前  "+r.base:"",r.observed?"完成时  "+r.observed:""].filter(Boolean).join("\n")||"没有提交指纹"));
   if(r.state==="outcome_unknown"){
      detail.open=true;
      const ctl=foot();
      for(const [value,text] of [["applied","已生效"],["not-applied","未生效"],["partial","部分生效"]]){
         ctl.append(btn(text,()=>confirmAction("记录核对结果",label+"\n核对结论　"+text+"\n仅记录人工结论，不会执行 Git 命令或撤销文件。","确认记录",async()=>{
            await treeCall("acknowledge",r.id,value);await treeReceipts();
         }),null,"btn"));
      }
      detail.append(ctl);
   }
   body.append(detail);
 }
}
// Both reads hold the checkout lease. Reopening a closed dialog must never
// let a late response replace a newer view or repeat a Git write.
async function readTreeDialog(n,action,reload){
 const pending=node("p","muted",action==="list"?"正在读取工作树…":"正在读取工作树操作记录…");
 pending.setAttribute("role","status");body.append(pending);
 try{
  const data=await treeCall(action);
  return n===modalRevision&&dialog.open?data:null;
 }catch(e){
  if(n!==modalRevision||!dialog.open)return null;
  const message=errMsg(e);
  inform(message.includes("workspace_busy")?"工作区正在使用中，请等待当前操作完成后再试。":message);
  body.append(foot(btn("重新加载",reload,"refresh","btn")));
  return null;
 }finally{pending.remove();}
}
async function treeList(){
 const n=openDialog("独立工作树",true);
 if(!requireHost())return;
 body.append(node("p","muted","每棵工作树从当前提交开始。未提交的修改仍保留在主目录。"));
 const report=await readTreeDialog(n,"receipts",treeList);if(!report)return;
 if(report.review_required)body.append(node("p","feedback","上次写入结果尚未确认，请先核对操作记录。"));
 const receipts=btn("工作树操作记录",treeReceipts,"timer","btn");
 receipts.disabled=true;body.append(foot(receipts));
 const rows=await readTreeDialog(n,"list",treeList);
 receipts.disabled=false;
 if(!rows)return;
 if(!rows.length)body.append(node("p","emptyPane","还没有工作树"));
 for(const r of rows){
  const button=btn(r.branch,()=>treeDetail(r.name,r.session),"branch");
  button.append(node("small","end",r.session?statuses[r.session.status]||r.session.status:"手动创建"));
  body.append(button);
 }
 if(report.review_required)return;
 const f=field("新分支名称","","text","例  check-layout");
 body.append(f,foot(btn("创建本地工作树",async ev=>{
  const name=f.input.value.trim();if(!name)throw Error("请输入分支名称");
  const b=ev.target.closest("button");b.disabled=true;
  try{await treeCall("create",name);if(n===modalRevision)await treeDetail(name);}finally{b.disabled=false}
 },"plus","btn")));
}
async function treeDetail(name,session){
 const n=openDialog("工作树详情",true);
 const details=await treeCall("compare",name);if(n!==modalRevision)return;
 const d=details,info=node("div","section"),back=()=>treeDetail(name,session);
 const summary=foot(btn("全部工作树",treeList,"left","btn"),btn("刷新",back,"refresh","btn"),btn("预览合并请求",async()=>{
  const p=await treeCall("pr-preview",name);if(n!==modalRevision)return;
  openDialog("本地合并请求预览",true);body.append(node("p","",p.head+" → "+p.base),node("pre","",p.commits||"无新提交"),foot(node("small","muted","未向远程写入"),btn("返回",back,null,"btn"),btn("准备合并请求",()=>pullForm({head:p.head}),"git","btn")));
 },"git","btn"));
 if(session?.thread_id)summary.append(btn("子任务记录",async()=>{
  const h=await treeCall("history",name,session.thread_id);if(n!==modalRevision)return;
  openDialog("子任务记录",true);body.append(foot(btn("返回工作树",back,"left","btn")));
  for(const m of h.messages)body.append(node("h3","",m.role==="user"?"任务":m.role==="notice"?"提示":"助手"),node("pre","",m.text));
 },"trace","btn"));
 info.append(node("strong","",d.branch+"  ·  "+d.head.slice(0,10)),node("p","muted",d.worktree),summary);body.append(info);
 const mutate=(action,value,title)=>{
  if(!value?.trim()&&action!=="remove")throw Error("请填写"+title+"所需内容。");
  const note={merge:"仅快进合并到主目录，完成后将再次运行验证。",remove:"保留本地分支。只允许移除干净的工作树。",verify:"在本机执行已配置的验证程序。"}[action]||"";
  confirmAction(title,[d.branch,d.head,value,note].filter(Boolean).join("\n"),"确认"+title,async()=>{
   const r=await treeCall(action,name,value,d.revision);
   if(action==="remove")return treeList();
   if(action==="merge"){closeDialog();await gitInfo();inform("已合并并通过验证 · "+r.head.slice(0,10));return;}
   await back();
  });
 };
 if(d.merge_pending)body.append(node("div","feedback","正在合并主目录提交 "+d.merge_pending.slice(0,10)+(d.conflicts.length?"，请逐个解决冲突并暂存。":"，请检查已暂存的内容并提交。")));
 if(d.conflicts.length)for(const path of d.conflicts){
  const row=node("div","conflictRow");
  const review=btn(path,()=>treeConflict(name,path,d.revision,back),"diff");
  const quick=btn("暂存此文件",()=>mutate("stage",path,"暂存"),"plus","btn");
  row.append(review,quick);body.append(row);
 }
 if(d.working_tree){
  const [staged,unstaged]=d.local_diff.replace(/^Staged changes\r?\n/,"").split(/\r?\nUnstaged changes\r?\n/);
  for(const [label,part] of [["已暂存",staged],["未暂存",unstaged]])if(part?.trim())body.append(node("h3","",label),lineView(part.trimEnd(),true));
  const files=d.working_tree.split("\n");
  const single=files.length===1?files[0].replace(/^[ MADRCU?!]{1,2} /,""):"";
  const path=field("文件相对路径",single.startsWith('"')||single.includes(" -> ")?"":single);
  if(!d.conflicts.length)body.append(path,foot(btn("暂存文件",()=>mutate("stage",path.input.value,"暂存"),"plus","btn")));
 }
 if((d.working_tree||d.merge_pending)&&!d.conflicts.length){
  const msg=field("提交说明",d.merge_pending?"合入主目录提交 "+d.merge_pending.slice(0,10):"");
  body.append(msg,foot(btn("提交已暂存变更",()=>mutate("commit",msg.input.value,"提交"),"check","btn")));
 }
 if(d.diff)body.append(node("h3","","分支已提交的变更"),lineView(d.diff,true));
 if(!d.working_tree&&!d.merge_pending){
  if(d.primary!==d.base){
   const divergent=d.head!==d.base;
   body.append(node("div","feedback",divergent?"主目录和工作树各有新提交。请先查看两边的修改。":"主目录已包含这个分支的提交。"));
   body.append(foot(btn("预览同步",()=>treeSync(name,back),"branch","btn")));
  }
  const verified=d.verified,proof=d.verification;
  if(proof)body.append(node("p",verified?"muted":"feedback",verified?"当前提交已通过验证 · "+proof.integration:"验证结果已过期，请重新验证。"));
  const test=field("验证程序",proof?.integration||"","text","integrations.json 中的名称");
  const controls=foot(btn("验证分支",()=>mutate("verify",test.input.value.trim(),"验证"),"check","btn"));
  if(verified&&d.primary===d.base&&d.head!==d.primary)controls.append(btn("快进合并",()=>mutate("merge",proof.integration,"合并"),"branch","primary"));
  body.append(test,controls);
  if(d.has_ignored)body.append(node("p","muted","此工作树有被 Git 忽略的文件，移除前请先备份并移走这些文件。"));
  else body.append(foot(btn("移除工作树",()=>mutate("remove",undefined,"移除工作树"),"trash","btn danger")));
 }
}
function reviewRange(initial="workspace",ref=""){
 const n=openDialog("选择审查范围",true);
 const type=select("比较对象",{workspace:"当前工作区",staged:"仅已暂存",commit:"单个提交",base:"当前分支与基准分支"},initial);
 const commit=field("提交 ID 或标签",initial==="commit"?ref:"");
 const base=field("基准分支",initial==="base"?ref:"");
 const paths=field("限定到文件或目录","","area","每行一个，留空查看全部");
 const input=paths.input;input.rows=2;
 const panels=node("div","reviewFields"),output=node("section","reviewOutput"),actions=foot();
 panels.append(type,commit,base,paths);body.append(panels,actions,output);
 let version=0;
 function changed(){
   version++;output.replaceChildren();commit.hidden=type.input.value!=="commit";base.hidden=type.input.value!=="base";
   actions.replaceChildren(btn("取消",closeDialog,null,"btn"),btn("预览差异",preview,"diff","primary"));
 }
 panels.oninput=changed;type.input.onchange=changed;changed();
 async function preview(){
   const seq=++version;
   const key=type.input.value,scope={paths:input.value.split(/\r?\n/).map(p=>p.trim()).filter(Boolean)};
   if(key==="commit")scope.commit=commit.input.value.trim();
   if(key==="base")scope.base=base.input.value.trim();
   if(key==="staged")scope.staged=true;
   output.replaceChildren(node("p","muted","正在读取 Git 对象…"));
   let data;
   try{data=await api("diff",scope);}
   catch(e){if(seq===version&&n===modalRevision)output.replaceChildren(node("p","feedback",e.message));return;}
   if(seq!==version||n!==modalRevision)return;
   const c=data.comparison;
   const label=type.input.selectedOptions[0].textContent+(c.to?" · "+c.to.slice(0,9):"");
   output.replaceChildren(node("p","muted",label+" · "+c.files_with_hunks+" 个文本文件 · SHA-256 "+c.sha256.slice(0,12)));
   if(c.from)output.append(node("small","muted",c.from.slice(0,12)+" → "+c.to.slice(0,12)));
   output.append(lineView(data.text.replace(/^(?:Commit |Branch changes: ).*\n/,""),true));
   if(!c.line_locations){output.prepend(node("p","feedback","没有可定位的文本差异。"));return;}
   actions.replaceChildren(btn("取消",closeDialog,null,"btn"),btn("选择此范围",()=>{
    if(active(state.run))throw Error("请先等待当前回复完成。");
    closeDialog();if(mobile())closePane();
    state.files=state.files.filter(f=>!f.review);
    state.files.push({review:{...scope,expected_sha256:c.sha256},label});
    fill(promptBox.value.trim()||"请审查选定的变更，按严重程度列出问题、文件行号、触发条件和验证方法。","review");renderChips();
   },"scan","primary"));
 }
}
function reviewEvidence(report){
 const rows=report.citations,parts=[({branch:"分支比较",commit:"单个提交",workspace:"工作区",staged:"已暂存"})[report.comparison.kind]+" · SHA-256 "+report.comparison.sha256.slice(0,16),"仅核对是否引用了差异中的行。请自行确认问题是否成立。"];
 for(const row of rows){
    parts.push(row.path+":"+row.line+" · "+(row.matched?(row.side==="added"?"新增":"删除")+"\n"+row.excerpt:"差异中未找到此行"));
 }
 if(report.truncated)parts.push("仅核对前 64 个引用。");
 state.extras.push({id:"review-locations",label:rows.length?
   "行号核对 · "+report.matched+" 处匹配"+(report.unmatched?" · "+report.unmatched+" 处待确认":""):"没有检测到文件行号",
   body:parts.join("\n\n"),success:true});
}
async function gitInfo(){
 const v=openPane("Git 记录","git",[btn("工作树",treeList,"branch","btn"),btn("变更",showDiff,"diff","btn")]);
 const info=await loadPane(v,"git.info");if(!info)return;
 pane.append(node("h3","",info.branch||"HEAD"),node("p","muted",info.root));
 pane.append(btn("选择审查范围",()=>reviewRange(),"scan","btn"));
 if(state.cfg.host_exec)pane.append(btn("新建合并请求",()=>pullForm({head:info.branch||""}),"git","btn"));
 const log=await loadPane(v,"git.log");if(!log)return;
 for(const line of log.text.split("\n")){
   const row=node("div","section gitRevision"),id=line.split(" ")[0];row.append(node("span","",line));
   if(/^[a-f0-9]{4,64}$/i.test(id))row.append(ib("审查提交 "+id,()=>reviewRange("commit",id),"scan"));
   pane.append(row);
 }
}
async function traceView(){
 const id=state.sel;if(!id)throw Error("请先选择会话");
 const v=openPane("运行记录","trace",[ib("刷新",traceView,"refresh")]);
 pane.append(node("p","muted",state.threads.find(t=>t.id===id)?.title||id));
 let after=0;
 async function load(){
  const data=await loadPane(v,"trace",{id,after});if(!data)return;
  if(!after&&data.relatives?.length){
   pane.append(node("h3","","相关会话"));
   for(const r of data.relatives.filter(x=>x.child_thread_id||x.parent_thread_id||x.forked_from).reverse())pane.append(relatedSession(r));
  }
  if(!after&&data.review_required){
   pane.append(node("div","feedback","执行中断，请核对文件、命令和服务商记录。记录核对结论不会重新执行，也不会回滚变更。"));
   for(const e of data.unconfirmed_tools.filter(x=>x.review_required)){
    const row=node("section","section");
    row.append(node("h3","",e.data.action||e.data.tool||e.kind),node("p","muted",new Date(e.timestamp).toLocaleString()+" · "+e.event_id.slice(0,8)));
    const d=node("details","tool");d.append(node("summary","","执行信息"),node("pre","",pretty(e)));row.append(d);
    const choose=select("实际结果",{"":"请选择",applied:"已生效","not-applied":"未生效",unknown:"仍无法确定"},"");
    const save=btn("确认记录",()=>{
     const outcome=choose.input.value;
     if(!outcome)throw Error("请先核对并选择实际结果。");
     confirmAction("记录核对结论","将记录为「"+choose.input.selectedOptions[0].textContent+"」。记录不可撤回。后续请从已完成的回合分叉，避免重复提交。","记录结论",async()=>{
      await api("trace.acknowledge",{id,event_id:e.event_id,outcome});
      if(state.sel===id){state.status="核对结论已记录，操作不会自动重放。";renderFeed();await traceView();}
     });
    },null,"btn");
    row.append(choose,foot(save));pane.append(row);
   }
  }else if(!after&&!data.active&&data.unfinished_runs?.length){
   pane.append(node("p","feedback","此会话曾中断，可从已保存的历史继续。"),btn("分叉并继续",()=>{forkSession();closePane();},"branch","btn"));
  }
  if(!data.events.length)pane.append(node("p","emptyPane","此会话尚无运行索引。"));
  for(const e of data.events){
   const d=node("details","tool");d.append(node("summary","",e.seq+" · "+e.kind),node("pre","",pretty(e)));pane.append(d);
  }
  after=data.cursor;if(after<data.latest){
   const b=btn("加载更多",()=>{b.remove();return load()},"down");pane.append(b);
  }
 }
 await load();
}
async function completionConditions(n,defaults,repair){
 const gate=node("details","section"),files=field("必须有实质改动的文件 · 每行一个",(defaults.require_changes||[]).join("\n"),"area","src/app.py");
 const fileRules=[],ruleGroup=node("div");
 function addRule(current={}){
   if(fileRules.length>=32)throw Error("最多 32 项文本条件。");
   const row=node("div","section"),match=select("匹配方式",{line:"存在完整一行",equals:"全文完全相等",contains:"包含",excludes:"不含"},current.kind||"line");
   const path=field("文件",current.path||files.input.value.split("\n")[0].trim()),text=field("匹配文本",current.text||"","area");
   text.input.rows=2;
   const item={match,path,text};fileRules.push(item);
   const top=node("div","fields");top.append(path,match);
   row.append(top,text,btn("移除此条件",()=>{fileRules.splice(fileRules.indexOf(item),1);row.remove();},null,"btn"));
   ruleGroup.append(row);return path;
 }
 for(const entry of defaults.file_rules||[])addRule(entry);
 const addCondition=btn("添加文本条件",()=>addRule().input.focus(),"plus","btn");
 const repairs=select("失败后继续修正",{"0":"仅检查，不继续","1":"最多 1 次","2":"最多 2 次"},String(defaults.repair_attempts||0));
 const selected=new Map(),checks=node("div");
 gate.append(node("summary","",repair?"文件与验收条件":"本次执行的完成条件"),node("p","muted",repair?"每个文件都需要实质性改动，不能移动或删除。请为每个文件添加文本条件，或选择检查。文本条件会发送给模型，请勿填写密钥。":"只对下一次执行生效。检查和修正共用工具、时间与费用预算。文件必须由当前任务修改。文本条件会传给模型，区分大小写，请勿填入密钥。"),files,ruleGroup,addCondition,checks,repairs);
 if(repair){files.input.rows=2;gate.classList.add('goalConditions');}
 gate.open=repair||!!(defaults.require_changes||defaults.require_checks);
 body.append(gate);
 if(state.cfg.host_exec){
   try{
     const rows=await api("check.list");if(n!==modalRevision)return;
     if(rows.length)checks.append(node("h3","","必须通过的检查"));
     for(const r of rows){
       const label=check(r.name+" · "+r.kind,defaults.require_checks?.includes(r.name));
       selected.set(r.name,{input:label.input,repeatable:r.repeatable});checks.append(label,node("small","muted",[r.program,...r.args].join(" ")));
     }
   }catch(e){checks.append(node("p","feedback",errMsg(e)));}
 }
 return opts=>{
   const paths=[...new Set(files.input.value.split(/\n/).map(x=>x.trim()).filter(Boolean))];
   const required=[...selected].filter(([k,v])=>v.input.checked).map(([k])=>k);
   if(paths.length>32||required.length>8)throw Error("最多选择 32 个文件和 8 个检查。");
   if(fileRules.length){
      opts.file_rules=fileRules.map(({path,text,match})=>({path:path.input.value.trim(),text:text.input.value,kind:match.input.value}));
      if(opts.file_rules.some(v=>!paths.includes(v.path)||!v.text||(v.kind==="line"&&v.text.includes("\n"))))throw Error("文本条件需要填写匹配文本，文件必须在上面的列表中。");
   }
   if(paths.length)opts.require_changes=paths;
   if(required.length)opts.require_checks=required;
   if(Number(repairs.input.value)){
     if(!opts.max_tool_calls)throw Error("自动修正前请设置工具调用上限。");
     if(!paths.length&&!required.length)throw Error("请先指定文件或检查。");
     if(required.some(k=>!selected.get(k).repeatable))throw Error("选择的检查不允许重复运行。");
     opts.repair_attempts=Number(repairs.input.value);
   }
   if(required.length&&opts.only_tools&&!opts.only_tools.includes("verify"))throw Error("要运行检查，请在工具名称中加入 verify。");
 };
}
$("#editScope").onclick=()=>run(()=>{
 if(!active(state.run))return limits();
 openDialog("本轮允许修改的文件");
 for(const path of state.run.only_edit||[])body.append(node("pre","",path));
 body.append(node("p","muted","编辑范围已经锁定。补充指令无法扩大允许范围，手动选择的验收命令独立运行。"),foot(btn("知道了",closeDialog,null,"primary")));
});
async function limits(){
 const n=openDialog("预算与用量");
 const t=field("时间上限（秒）",state.limits.timeout_secs||600,"number"),u=field("本次 token 上限",state.limits.max_tokens,"number","不限"),
 calls=field("工具调用上限",state.limits.max_tool_calls,"number","不限"),cost=field("费用上限（美元）",state.limits.max_cost_usd,"number","需设置模型价格");
 const group=node("div","fields compact");group.append(t,u,calls,cost);
 group.addEventListener("input",()=>body.querySelector(".dialogNotice")?.remove());
 body.append(node("p","muted","预算和工具限制从下次发送开始，在本页各会话间共用。文件范围和完成条件仅对当前会话的下一次执行生效。用量按服务上报统计，单次请求可能超出限额。"),group);
 const restrict=check("仅使用指定的模型工具",!!state.limits.only_tools);
 const names=field("工具名称 · 逗号分隔",state.limits.only_tools?.join(", ")||"","text","例如 read_file, list_dir, search_files");
 const note=node("small","muted","留空会关闭所有模型工具。此限制同时停用内置命令和委派。启用钩子时请先关闭钩子。");
 restrict.input.onchange=()=>{names.hidden=note.hidden=!restrict.input.checked;};
 restrict.input.onchange();body.append(restrict,names,note);
 const allow=check("仅允许模型修改指定文件",!!state.limits.only_edit);
 const box=node("div","section");
 const allowed=field("允许修改的文件 · 每行一个",(state.limits.only_edit||[]).join("\n"),"area","src/app.py\npyproject.toml");
 allowed.input.rows=3;
 box.append(allowed,node("small","muted","用于下一次执行。填写项目相对路径，用 / 分隔目录。模型仍可读其他文件。命令、委派、MCP 和自动记忆写入会关闭，钩子需先停用。你选择的验收命令独立运行，不受此列表限制。"));
 allow.input.onchange=()=>{box.hidden=!allow.input.checked;};
 allow.input.onchange();
 body.append(allow,box);
 const configure=await completionConditions(n,state.limits,false);if(!configure||n!==modalRevision)return;
 if(state.result){
  const t=state.result.team||state.result;
  body.append(node("p","muted",(state.result.team?"含子任务":"本次运行")+" · "+(t.tool_calls??"—")+" 次工具调用 · "+money(t.cost)));
 }
 const saveButtons=foot(btn("模型价格",priceSettings,null,"btn"),btn("应用",()=>{
   const opts={};
   for(const [key,f] of Object.entries({timeout_secs:t,max_tokens:u,max_tool_calls:calls,max_cost_usd:cost})){
    const s=f.input.value;if(!s)continue;const a=Number(s);
    if(!Number.isFinite(a)||a<=0||(key!=="max_cost_usd"&&!Number.isSafeInteger(a))||(key==="timeout_secs"&&a>86400))throw Error("请填写有效的预算。");
    opts[key]=a;
   }
   if(opts.max_cost_usd&&!state.cfg.price)throw Error("请先为模型设置价格。");
   if(restrict.input.checked){
     const items=[...new Set(names.input.value.split(/[,\s，]+/).filter(Boolean))];
     if(items.length>96||items.some(k=>!/^[A-Za-z0-9_]{1,128}$/.test(k)))throw Error("请输入有效的工具名称。");
     opts.only_tools=items;
   }
   configure(opts);
   if(allow.input.checked){
     const files=allowed.input.value.split("\n").map(s=>s.trim()).filter(Boolean);
     if(!files.length||files.length>32||new Set(files).size!==files.length)throw Error("请填写 1 至 32 个不重复的文件路径。");
     if(files.some(name=>name.includes("\\")||name.split("/").some(s=>!s||s==="."||s==="..")||/[\x00-\x1f]/.test(name)))throw Error("请使用项目相对路径，不要包含 . 或 .. 目录。");
     if(opts.require_changes?.some(name=>!files.includes(name)))throw Error("必须改动的文件需要在允许列表中。");
     if(opts.only_tools&&!opts.only_tools.some(k=>k==="edit_file"||k==="edit_files"))throw Error("请在工具列表中加入 edit_file 或 edit_files。");
     opts.only_edit=files;
   }
   if(opts.timeout_secs===600)delete opts.timeout_secs;
   state.limits=opts;updateSend();flushDraft(true);closeDialog();
 },null,"primary"));
 saveButtons.classList.add("saveBudget");body.append(saveButtons);
 const stats=await api("stats");if(n!==modalRevision)return;
 body.append(btn("团队策略与审计",auditPanel,"shield","btn"));
 body.append(node("h3","","项目记录"),node("p","muted",stats.threads.length+" 个会话 · 已上报 "+stats.known_tokens.toLocaleString()+" tokens · "+money(stats.cost)));
 if(stats.unreported_runs||stats.legacy_threads)body.append(node("small","muted",stats.unreported_runs+" 次运行用量不完整，"+stats.legacy_threads+" 个会话包含旧版累计值。合计仅包含本次运行可核对的响应。"));
 if(stats.models?.length){
   const rates=node("details","section");rates.append(node("summary","","按模型统计"));
   for(const m of stats.models){
     const u=m.usage;
     rates.append(node("p","",m.model+" · "+(u?.total_tokens?.toLocaleString()??"—")+" tokens · "+money(m.cost)),
       node("small","muted","输入 "+(u?.input_tokens??"—")+" · 含缓存读取 "+(u?.cached_input_tokens??"—")+" · 缓存写入 "+(u?.cache_write_input_tokens??"—")+" · 输出 "+(u?.output_tokens??"—")));
   }
   body.append(rates);
 }
 if(stats.elapsed_ms?.p50!=null){
   body.append(node("small","muted","单轮用时中位数 "+stats.elapsed_ms.p50+" ms · P95 "+stats.elapsed_ms.p95+" ms"));
   const d=node("details","section");d.append(node("summary","","工具统计"));
   for(const t of stats.tools)d.append(node("p","",t.name+" · "+t.calls+" 次 · 失败 "+t.failures+" 次 · "+t.elapsed_ms+" ms"));
   body.append(d);
 }
 for(const t of stats.threads.slice(0,8)){
  const b=btn(state.threads.find(s=>s.id===t.thread_id)?.title||t.thread_id.slice(0,8),()=>{closeDialog();return openSession(t.thread_id)},"message");
  b.append(node("small","end",(t.usage?.total_tokens??"—")+" tokens · "+money(t.cost)));body.append(b);
 }
}
async function auditPanel(){
 const n=openDialog("团队策略与审计");
 const [policy,key]=await Promise.all([api("audit.policy"),api("audit.key")]);
 if(n!==modalRevision)return;
 const layers=[policy.system_policy?"系统策略":"",policy.user_policy?"用户策略":""].filter(Boolean);
 body.append(node("h3","","生效范围"),node("p","",layers.join(" + ")||"当前未配置额外策略"),
    node("p","muted","项目只能收紧权限。当前配置的审批方式为"+(state.cfg.tools.approval==="strict"?"逐次确认":"免审批")+"。"));
 const info=node("details","section");
 info.append(node("summary","","查看限制和策略摘要"),node("pre","",pretty(policy)));body.append(info);
 body.append(node("h3","","签名审计记录"),node("p","muted","导出会话编号、时间、事件类型、审批结果和策略摘要。不会导出对话正文、项目路径、命令参数或工具输出。文件只下载到本机。"));
 if(!key.initialized){
   body.append(btn("创建本机签名密钥",async()=>{
     await api("audit.key",{create:true});if(n===modalRevision)await auditPanel();
   },"shield","btn"));return;
 }
 body.append(node("p","muted","公钥指纹 · "+key.storage),node("pre","",key.key_sha256),
    btn("复制公钥指纹",()=>copy(key.key_sha256),"copy","btn"),
    node("p","muted","请通过独立可信渠道交付指纹。签名用来核实导出后文件是否发生变化。"));
 const options={project:"当前项目的全部记录"};
 if(state.sel)options.thread="当前会话";
 const scope=select("记录范围",options,state.sel?"thread":"project");
 const after=field("仅包含此序号之后的记录",0,"number","0");
 scope.input.onchange=()=>{after.hidden=scope.input.value!=="thread";};
 scope.input.onchange();
 const save=btn("下载签名记录",async()=>{
   const thread=scope.input.value==="thread"?state.sel:null;
   const offset=thread?Number(after.input.value||0):0;
   if(!Number.isSafeInteger(offset)||offset<0)throw Error("请输入非负整数。");
   save.disabled=true;
   try{
     const data=await api("audit.export",{thread,after:offset});
     if(n!==modalRevision||!dialog.open)return;
     if(data.key_sha256!==key.key_sha256)throw Error("签名密钥已改变，请重新核对指纹。");
     downloadJson("audit-"+data.payload_sha256.slice(0,12),data);
   }finally{save.disabled=false;}
 },"files","primary");
 body.append(scope,after,foot(btn("返回",limits,"left","btn"),save));
}
function priceSettings(){
 const c=state.cfg;openDialog("模型价格");const model=field("模型",c.provider.model);
 body.append(node("p","muted","每百万 token 的美元单价。仅使用你明确填写的价格。"),model);
 const fields={input:field("普通输入",c.price?.input,"number"),cached:field("缓存读取",c.price?.cached,"number"),cache_write:field("缓存写入",c.price?.cache_write,"number","可选，缺少适用费率时费用未知"),output:field("输出",c.price?.output,"number")};
 body.append(...Object.values(fields),foot(btn("返回",limits,null,"btn"),btn("保存",async()=>{
  const rates={};for(const [key,f] of Object.entries(fields)){if(!f.input.value&&key==="cache_write")continue;if(!f.input.value)throw Error("请完整填写价格。");rates[key]=Number(f.input.value);}
  await api("price.set",{model:model.input.value,rates});await config();await limits();
 },null,"primary")));
}
function showPolicy(parent,overrides){
 const values=Object.entries(overrides||{});
 if(!values.length)return;
 const names={"tools.approval":"审批","tools.execution":"执行权限","sandbox.network":"联网","sandbox.required":"强制隔离",
    "features.exec":"命令执行","features.mcp":"MCP","features.hooks":"钩子","features.subagents":"子代理",
    "features.read":"文件读取","features.search":"文件搜索","features.patch":"版本化编辑","features.web":"网页工具",
    "features.auto_memory":"自动记忆","features.skills":"技能"};
 const translate=v=>({true:"开启",false:"关闭",never:"无需审批",strict:"逐次审批",workspace_write:"允许修改",read_only:"只读",disabled:"禁用工具"})[v]??String(v);
 const box=node("div","feedback policyOverrides");
 box.append(node("strong","","策略限制了当前项目的权限"),node("p","","以下是实际生效的设置。修改全局开关无法放宽策略。"));
 for(const [key,{effective,requested}] of values){
   const item=node("div","row");
   item.append(node("span","",names[key]||key),node("span","muted",translate(requested)+" → "+translate(effective)));
   box.append(item);
 }
 parent.append(box);
}
function isolationDetails(c){
 const current=c.isolation_policy,policy=current.policy;
 const panel=node("details","ancestor isolationDetails");
 panel.append(node("summary","","检查当前命令隔离"));
 const list=node("dl","isolationList");
 const labels={
    host:"主机 · 未隔离",missing:"未配置可用后端",appcontainer:"Windows AppContainer",
    wsl:"WSL · bubblewrap",docker:"Docker",bubblewrap:"Linux bubblewrap",seatbelt:"macOS sandbox-exec",
    host_user:"当前用户的主机权限",unavailable:"不可用",filtered_readonly_snapshot:"只读副本，跳过隐藏和忽略文件",
    workspace_write:"挂载项目，可写回原文件",workspace_readonly:"只读挂载项目",
    host_network:"使用主机网络",no_capabilities:"无网络能力授权",none:"仅容器内部回环",bridge:"容器桥接网络",
    seatbelt_deny:"系统策略限制网络",private_namespace:"独立网络命名空间",
    appcontainer_job:"应用容器及进程树回收",container_pid:"容器内独立进程空间",private_pid:"独立进程命名空间",seatbelt_profile:"使用系统沙箱规则"
 };
 for(const [name,key] of [["执行环境","backend"],["文件","workspace"],["网络","network"],["进程","processes"]]){
    list.append(node("dt","muted",name),node("dd","",labels[policy[key]]||policy[key]));
 }
 panel.append(list);
 if(!policy.command_permitted_by_config)panel.append(node("p","muted","当前配置没有开放命令执行。"));
 panel.append(node("p","muted","以上为已保存配置的范围。命令隔离不覆盖模型请求、版本化编辑或外部服务。"));
 const report=node("div","probeResult");
 const verify=btn(policy.backend==="docker"?"核对本地镜像":"运行只读探测",async()=>{
    verify.disabled=true;report.replaceChildren(node("p","muted","正在核对已保存的执行环境…"));
    try{
       const result=await api("settings.isolation",{revision:current.revision});
       if(!panel.isConnected)return;
       if(result.status==="unavailable"){
          report.replaceChildren(node("p","feedback",result.probe_error||"后端不可用，无法执行。"));return;
       }
       const title=result.image_id?"已找到本机镜像，未启动容器。":result.probe_passed?"隔离环境启动检查通过":"未运行隔离测试";
       report.replaceChildren(node("strong","",title));
       if(result.image_id)report.append(node("p","muted",result.image_id));
       const facts={workspace_path:"项目路径格式",local_image_digest:"本机镜像摘要",cmd_output:"命令输出",shell_output:"Shell 输出",
          appcontainer_token:"受限令牌",appcontainer_sid:"应用容器身份",zero_capabilities:"无额外能力授权",hidden_host_paths:"主机目录未挂载",
          workspace_mount:"项目挂载点",pid1_bwrap:"隔离进程空间",readonly_probe_mount:"探测时只读挂载",no_external_network_interface:"没有外部网络接口",
          sandbox_exec_output:"系统沙箱输出"};
       report.append(node("p","muted",result.observed.map(x=>facts[x]||x).join(" · ")));
    }catch(e){report.replaceChildren(node("p","feedback","检查失败，请确认配置仍有效。"+errMsg(e)));}
    finally{verify.disabled=false;}
 },"scan","btn");
 if(policy.configured)panel.append(verify,report);
 return panel;
}
function settings(){
 const c=state.cfg;if(!c)throw Error("设置暂时不可用");
 openDialog("设置",true);
 const g=c.profile?c:c.global,fields={},tabs=node("div","tabs"),section=node("div");
 section.addEventListener("input",()=>section.querySelector(".confirmSettings")?.remove());
 const tabsList=c.local_model?["本机模型","访问权限","外观与服务","配置来源"]:["模型与上下文","权限与工具","外观","配置来源"];
 const save=async()=>{
  const changes={};
  for(const [key,f] of Object.entries(fields)){
   if(f.input.type==="checkbox"){if(f.input.checked!==f.initial)changes[key]=f.input.checked}
   else if(key==="web.allowed_origins"){
     if(f.input.value!==f.initial)changes[key]=[...new Set(f.input.value.split(/\r?\n/).map(x=>x.trim()).filter(Boolean))];
   }
   else if(f.input.value!==f.initial)changes[key]=f.input.type==="number"?(f.input.value?Number(f.input.value):null):f.input.value.trim();
  }
  if(!Object.keys(changes).length){closeDialog();return;}
  const apply=async()=>{await api("settings.save",{revision:c.revision,changes});closeDialog();await config();inform(Object.keys(state.cfg?.policy_overrides||{}).length?"全局设置已保存。部分权限仍受策略限制。":"已保存设置，下次运行生效");};
  const detail=Object.entries(changes).map(([k,v])=>k+" = "+(v===""||v==null||Array.isArray(v)&&!v.length?"（清空）":Array.isArray(v)?v.join("，"):v)).join("\n");
  const warn=section.querySelector(".confirmSettings");
  if(!warn){
   const box=node("div","confirmSettings feedback");
   box.append(node("p","","即将更改本机全局配置。请核对服务地址及权限，主机执行可访问当前用户的文件和网络。"),node("pre","",detail),foot(btn("返回",()=>box.remove(),null,"btn"),btn("确认保存",apply,null,"primary")));section.prepend(box);body.scrollTop=0;
  }
 };
 function visit(i){
  section.replaceChildren();tabs.replaceChildren();
  tabsList.forEach((name,k)=>tabs.append(btn(name,()=>visit(k),null,k===i?"active":"")));
  const put=(key,e)=>{
    if(fields[key])return fields[key];
    e.initial=e.input.type==="checkbox"?e.input.checked:e.input.value;fields[key]=e;return e;
  };
  const a=g.provider||{},t=g.tools||{},s=g.sandbox||{},f=g.features||{};
  if(i===1||i===3)showPolicy(section,c.policy_overrides);
  if(c.local_model&&i<2){
    const l=c.local_model,p=c.provider;
    const line=(key,value,hint)=>{
      const group=node("div","section");
      group.append(node("small","muted",key),node("p","",value));
      if(hint)group.append(node("small","muted",hint));
      section.append(group);
    };
    if(i===0){
      if(l.reasoning_budget)line("推理预算",l.reasoning_budget+" tokens","每次回答的推理上限。推理用量计入总输出。");
      line("当前模型",p.model,l.device+" · 本机推理 · "+(l.images?"支持图片":"纯文本"));
      line("上下文窗口",p.context_window.toLocaleString()+" tokens","达到 "+p.auto_compact_token_limit.toLocaleString()+" tokens 时自动压缩，可在对话菜单里查看上下文。");
      line("模型与运行器指纹",l.fingerprint,"同一套模型重启后仍可恢复会话。切换模型时请新建对话。");
      line("服务地址",p.base_url,"仅本机访问。工作台关闭服务时一起停止推理。");
    }else{
      const rights=c.tools.execution==="disabled"?"禁用工具":c.features.patch?"可编辑 · 每次确认":"只读";
      line("项目",c.workspace,rights);
      line("文件与命令",[c.features.read&&"读取",c.features.search&&"搜索",c.features.patch&&"版本化编辑"].filter(Boolean).join("、")||"未开放文件工具",
        "文件工具在主机上运行。本机模式关闭了命令、网页工具、插件、MCP 和钩子。");
      line("记忆与技能",(c.features.memory?"项目记忆已开启":"项目记忆未开启")+" · "+(c.features.skills?"技能已开启":"技能未开启"),"本机模式不会自动写入记忆。");
      line("当前设置","仅本次启动有效","要修改全局配置，请使用常规工作台。");
    }
  }else if(i===0){
    const protocol=put("provider.protocol",select("模型协议",{responses:"OpenAI Responses",chat_completions:"Chat Completions",anthropic_messages:"Anthropic Messages"},a.protocol||"responses"));
    const pair=node("div","fields");pair.append(protocol,put("provider.model",field("模型 ID",a.model,"text","由服务提供的模型名称")));
    section.append(pair,put("provider.base_url",field("服务地址",a.base_url,"text","https://…/v1 或本机服务地址")),
     put("provider.api_key_env",field("凭据环境变量名",a.api_key_env,"text","可选，不要填写密钥")),
     put("provider.context_window",field("模型上下文窗口（tokens）",a.context_window,"number","本机服务请按实际启动参数填写")),
     put("provider.concise_instructions",select("基础指令",{"":"默认指令",true:"精简指令 · 适合小模型",false:"完整指令"},a.concise_instructions)),
     put("provider.auto_compact_token_limit",field("自动压缩阈值（tokens）",a.auto_compact_token_limit,"number","使用模型默认值")),
     put("provider.max_retries",field("收到临时错误后的重试次数（0–4）",a.max_retries,"number","默认不重试")),
     put("provider.stream",select("兼容接口的流式输出",{"":"默认开启",true:"开启",false:"仅接收完整 JSON"},a.stream)),
     put("provider.single_system_message",select("Responses 系统指令",{"":"保留原始消息",true:"合并至开头 · 单段本地模板",false:"保持原样"},a.single_system_message)),
     put("provider.llama_plan_direct",select("本机 llama.cpp · 规划模式",{"":"使用服务默认值",true:"读完工具结果后直接作答",false:"保留推理设置"},a.llama_plan_direct)),
     put("provider.images",select("图片输入",{"":"跟随模型目录",true:"服务支持",false:"禁止发送图片"},a.images)),
     node("p","muted","凭据仅读取系统环境变量。保存配置不会发起模型请求。"));
    if(Object.keys(c.roles).length)section.append(node("pre","",pretty(c.roles)));
  }else if(i===1){
    const group=node("div","fields");
    group.append(put("tools.execution",select("执行权限",{disabled:"禁用工具",read_only:"只读",workspace_write:"允许修改"},t.execution||"disabled")),put("sandbox.docker_image",field("Docker 镜像",s.docker_image,"text","本机已存在的镜像")));
    section.append(group);
    if(c.os==="windows")section.append(put("sandbox.wsl_distribution",field("WSL 发行版",s.wsl_distribution,"text","例如 Ubuntu，需预装 bubblewrap 和 timeout")),node("small","muted","使用 WSL 时请启用强制隔离与系统原生隔离，并清空 Docker 镜像。"));
    const toggles=node("div","fields compact");
    for(const [key,title,checked] of [
      ["sandbox.required","强制隔离",s.required??true],["sandbox.native","系统原生隔离",s.native],["sandbox.network","允许执行环境联网",s.network],
      ...Object.entries({read:"文件读取",search:"文件搜索",patch:"版本化编辑",exec:"命令执行",skills:"技能",auto_skills:"按任务自动选择技能",plugins:"插件",memory:"项目记忆",auto_memory:"自动记忆",subagents:"子代理",worktree_workers:"独立工作树编辑",code_mode:"模型只读工作流",hooks:"钩子",mcp:"MCP",web:"网页工具",claude_rules:"CLAUDE.md 规则",cursor_rules:"Cursor 规则",copilot_rules:"Copilot 规则"}).map(([k,title])=>["features."+k,title,f[k]??["read","search","claude_rules","copilot_rules","cursor_rules"].includes(k)])
    ])toggles.append(put(key,check(title,checked)));
    if(c.os==="windows"){
       const app=put("sandbox.appcontainer",check("Windows AppContainer · 只读副本",s.appcontainer));
       const sync=()=>{
         const enabled=app.input.checked;
         for(const [key,value] of Object.entries({"sandbox.required":true,"sandbox.native":true,"sandbox.network":false,"sandbox.docker_image":"","sandbox.wsl_distribution":""})){
           const field=fields[key].input;
           if(enabled){if(typeof value==="boolean")field.checked=value;else field.value=value;}
           field.disabled=enabled;
         }
       };
       app.input.onchange=sync;sync();
       section.append(app,node("small","muted","启用后清空 Docker 和 WSL 选择。命令通过离线 cmd.exe 读取项目副本，跳过隐藏及忽略文件。版本化编辑仍需单独启用。"));
    }
    section.append(toggles,node("p","muted","禁用强制隔离并清空镜像后将在本机运行。只读模式不会向模型提供写入工具。"));
    if(c.isolation_policy)section.append(isolationDetails(c));
    const web=node("details","ancestor webSettings");
    const limits=node("div","fields"),wc=g.web||{};
    limits.append(put("web.timeout_ms",field("总超时（毫秒）",wc.timeout_ms,"number","12000")),
      put("web.max_bytes",field("正文上限（字节）",wc.max_bytes,"number","524288")));
    web.append(node("summary","","网页搜索与读取"),
      node("p","muted","需启用网页工具和联网权限。搜索会把关键词发给指定服务，读取仅允许下列地址，同一来源内最多跳转 4 次。"),
      put("web.search_url",field("搜索服务地址",wc.search_url,"text","https://search.example.org/search")),
      put("web.allowed_origins",field("允许读取的来源，每行一个",(wc.allowed_origins||[]).join("\n"),"area","https://docs.example.org")),
      limits,node("small","muted","不含账号、密钥或查询参数。总超时 100–60000 毫秒，正文上限 1024–524288 字节。"));
    section.append(web);
    if(!c.profile&&c.tools.approval==="never")section.append(btn("恢复逐次审批",async()=>{await api("settings.save",{revision:c.revision,changes:{"tools.approval":"strict"}});await config();settings();},"shield","btn"));
  }else if(i===2){
    const appearance=select("主题",{system:"跟随系统",light:"浅色",dark:"深色"},pref("theme")||"system");
    appearance.input.onchange=()=>{pref("theme",appearance.input.value);theme(appearance.input.value)};section.append(appearance);
    if(c.desktop_owner){
        section.append(node("p","muted","此窗口与桌面共用会话、审批和工具。关闭桌面将停止网页服务。"),
          btn("断开网页工作台",()=>confirmAction("断开网页工作台","全部网页连接和设备链接将失效。桌面会话、终端和模型继续运行。","确认断开",async()=>{
             await api("shutdown");sessionStorage.removeItem("codeagent.access");closeDialog();
             document.querySelector("#app").inert=true;
             const startup=$("#startup");startup.hidden=false;startup.replaceChildren(node("span","","已断开。需要时可从桌面重新打开网页工作台。"));
          }),"square","nav danger"));
    }else section.append(btn("关闭本机服务",()=>confirmAction("关闭本机服务","正在进行的会话和终端将停止。","确认关闭",async()=>{await api("shutdown");sessionStorage.removeItem("codeagent.access");inform("服务已停止。");}),"square","nav danger"));
  }else{
    const report=node("div","configReport");
    const validate=async ev=>{
      const b=ev.target.closest("button");b.disabled=true;
      try{
        const r=await api("settings.check",{all:!c.local_model});
        report.replaceChildren(node("p","","配置有效 · 已核对 "+r.profiles.length+" 份配置"),node("small","muted","仅检查配置和权限，未探测运行环境或连接模型。"));
        const warnings={...issueText,memory_disabled:"自动记忆依赖项目记忆",skills_disabled:"自动发现依赖技能开关",sandbox_not_selected:"已要求隔离，尚未选择后端",worktree_dependencies_disabled:"独立工作树需要子代理、编辑和命令",host_execution_requested:"已选择主机执行，请核对信任范围",edit_permission_missing:"当前权限不允许编辑文件"};
        for(const p of r.profiles){
          const row=node("section","section");
          const rights=({workspace_write:"允许修改",read_only:"只读",disabled:"禁用工具"})[p.execution];
          row.append(node("strong","",p.profile||"默认配置"),node("p","muted",rights+" · "+(p.approval==="strict"?"逐次审批":"无需审批")));
          for(const k of p.warnings)if(k!=="policy_restricted")row.append(node("p","feedback",warnings[k]||k));
          if(p.profile!==c.profile)showPolicy(row,p.policy_overrides);
          report.append(row);
        }
      }finally{b.disabled=false}
    };
    const details=node("details","ancestor");details.append(node("summary","","查看每个字段的生效来源"),node("pre","",pretty(c.sources)));
    section.append(node("p","",c.workspace),node("small","",c.home+" · "+(c.profile||"全局默认")),foot(btn(c.local_model?"检查当前配置":"检查全部配置档",validate,"check","btn")),report,details);
    if(c.build){
       const b=c.build,about=node("details","ancestor");
       about.append(node("summary","","版本与构建信息 · "+b.source_sha256.slice(0,12)),
          node("p","","CodeAgent "+b.version+" · "+b.target+" · "+b.profile),
          node("small","muted",b.rustc+" · 最低 Rust "+b.rust_version+" · 协议 v"+b.protocol),
          node("pre","","产品源码  "+b.source_sha256+"\n依赖锁定  "+b.lock_sha256+"\n上游提交  "+b.upstream_commit),
          btn("复制构建信息",()=>copy(pretty(b)),"copy","btn"));
       section.append(about);
    }
  }
  if(c.profile&&i<2)for(const el of section.querySelectorAll("input,select,textarea"))el.disabled=true;
 }
 if(c.profile)body.append(node("p","feedback","当前使用配置档 "+c.profile+"，请从无配置档的工作台修改全局设置。"));
 body.append(tabs,section,c.local_model||c.profile?foot(node("small","muted",c.profile?"配置档 · "+c.profile:"本机工作台 · "+(c.features.patch?"逐次审批":"只读")),btn("关闭",closeDialog,null,"btn")):
  foot(node("small","","全局配置 · "+({disabled:"工具已关闭",read_only:"项目只读",workspace_write:"允许编辑"})[c.tools.execution]),btn("关闭",closeDialog,null,"btn"),btn("保存更改",save,null,"primary")));
 visit(c.issues.length===1&&c.issues[0]==="sandbox_unavailable"?1:0);
}

async function memoryBackups(){
 const n=openDialog("记忆备份与恢复");
 const result=await api("memory.backups");if(n!==modalRevision)return;
 const {current,backups}=result;
 const labels={legacy:"旧版",valid:"当前版本",missing:"没有记录",unsupported:"格式无法识别",corrupt:"记录已损坏"};
 body.append(node("p","muted",state.cfg.project+" · "+(labels[current.status]||"未知")+(current.notes!==undefined?" · "+current.notes+" 条记忆":"")));
 const actions=node("div","row backupActions");
 actions.append(btn("返回记忆",memory,"undo","btn"));
 if(["valid","legacy"].includes(current.status)){
   actions.append(btn("备份当前记忆",async ev=>{
     const b=ev.target.closest("button");b.disabled=true;
     try{await api("memory.backup");if(n===modalRevision){await memoryBackups();inform("已保存本机备份");}}
     finally{b.disabled=false;}
   },"archive","primary"));
 }
 if(current.status==="legacy")actions.append(btn("升级预览",async()=>{
    const p=await api("memory.migrate");if(n!==modalRevision)return;
    confirmAction("升级旧版项目记忆","先在本机保留原文件，再将 "+p.current.notes+" 条记忆转换为新版。只要升级后没有修改，就能从备份退回旧版。\n\n当前文件摘要\n"+p.current.sha256,
      "备份并升级",async()=>{await api("memory.migrate",{approve:p.approval_sha256});await memoryBackups();inform("旧版已备份，记忆已升级");});
 },"layers","btn"));
 body.append(actions,node("p","muted","备份保留原始内容，不发送给模型。删除当前记忆不会清除已有备份。相同内容只保存一份。"));
 if(current.status==="unsupported")body.append(node("p","feedback","文件可能来自其他版本。为保护已有数据，已停止恢复。"));
 if(current.status==="corrupt")body.append(node("p","feedback","当前文件无法读取。恢复前会单独保留损坏文件。"));
 body.append(node("h3","","本机备份 · "+backups.length+" / "+result.limit));
 if(!backups.length)body.append(node("p","muted","还没有备份。"));
 for(const record of backups){
    const id=record.id;
    const row=node("section","section"),bar=node("div","row backupActions");
    if(record.status==="corrupt"){
      row.append(node("p","feedback","校验失败 · "+id.slice(0,12)));
    }else{
      const stamp=new Date(record.created_ms).toLocaleString();
      row.append(node("strong","",stamp),node("p","muted",record.notes+" 条 · 格式 v"+record.version+" · "+record.sha256.slice(0,12)));
      bar.append(btn("检查恢复条件",async()=>{
        const p=await api("memory.restore",{id});if(n!==modalRevision)return;
        if(!p.approval_sha256){
          row.querySelector(".backupReport")?.remove();
          row.append(node("p","backupReport muted",p.status==="unchanged"?"当前文件与备份一致。":"当前记录已变化。为避免覆盖修改，已保留当前版本。"));return;
        }
        const title=p.status==="rollback"?"退回旧版记忆":"恢复项目记忆";
        const hint={rollback:"升级后尚未修改，可以退回旧版。",corrupt:"先保留损坏的当前文件，再恢复这份备份。",missing:"当前文件已缺失，将从所选备份恢复。"}[p.status];
        confirmAction(title,hint+"\n\n"+stamp+" · "+record.notes+" 条记忆\n"+record.sha256,"确认恢复",async()=>{
           await api("memory.restore",{id,approve:p.approval_sha256});await memory();inform("已恢复项目记忆");
        });
      },"shield","btn"));
    }
    bar.append(btn("删除备份",async()=>{
      const p=await api("memory.remove-backup",{id});if(n!==modalRevision)return;
      confirmAction("删除本机备份","只移除这份备份，不更改当前记忆。删除后无法撤销。\n\n"+p.sha256,"删除备份",async()=>{
        await api("memory.remove-backup",{id,approve:p.approval_sha256});await memoryBackups();inform("已删除这份备份");
      });
    },"trash","nav danger"));
    row.append(bar);body.append(row);
 }
}
async function memory(){
 closeRail();const n=openDialog("项目记忆");
 if(!state.cfg.features.memory){body.append(node("p","muted","尚未开启项目记忆。启用后，记录仅属于当前项目。"),foot(btn("打开设置",settings,"gear","primary")));return;}
 let data;
 try{data=await api("memory.inspect");}
 catch(e){
   if(n!==modalRevision)return;
   body.append(node("p","feedback","暂时无法读取项目记忆。"+errMsg(e)),foot(btn("检查本机备份",memoryBackups,"archive","btn")));
   return;
 }
 if(n!==modalRevision)return;
 body.append(node("p","muted",state.cfg.project+" · "+(state.cfg.features.auto_memory?"自动记忆已开启":"仅手动维护")+" · "+data.length+" / 64"));
 const query=field("查找记忆","","search","标题、来源或内容"),list=node("div","noteList"),tools=node("div","row");
 const summary=node("p","muted"),extra=node("div");
 summary.setAttribute("aria-live","polite");
 tools.classList.add("backupActions");tools.append(btn("添加记忆",()=>noteForm(),"plus"),btn("备份与恢复",memoryBackups,"archive"));
 body.append(tools);
 if(data.length)body.append(query,extra,summary);else body.append(node("p","muted","添加常用约定或已确认的决定，之后可在这个项目里找回。"));
 body.append(list);
 const entries=new Map();
 function filter(){
   const needle=query.input.value.trim().toLowerCase();
   let visible=0;
   for(const {row,badge,source} of entries.values()){
      badge.hidden=true;
      row.hidden=!!needle&&!source.includes(needle);
      if(!row.hidden)visible++;
      list.append(row);
   }
   summary.textContent=needle?(visible?"匹配 "+visible+" 条记录":"没有找到相同文字。"):"";
 }
 query.input.oninput=filter;
 if(state.cfg.host_exec && data.length && state.cfg.features.search){
    const semantic=btn("按含义查找",async()=>{
      const hosts=(await api("model.list")).filter(m=>m.kind==="embedding"&&m.available);
      if(n!==modalRevision)return;
      if(!hosts.length)throw Error("请在主目录的 models.json 配置本地向量模型。");
      semantic.hidden=true;
      const chosen=select("本机向量模型",Object.fromEntries(hosts.map(m=>[m.name,m.name])),hosts[0].name);
      const collapse=btn("返回文字筛选",()=>{extra.replaceChildren();semantic.hidden=false;filter();},null,"btn");
      const find=btn("查找相关记忆",async()=>{
          const value=query.input.value.trim();
          if(!value){query.input.focus();throw Error("请先输入想查找的约定或问题。");}
          const model=chosen.input.value;
          chosen.input.disabled=collapse.disabled=query.input.disabled=find.disabled=true;
          summary.textContent="正在本机查找…";list.hidden=true;
          try{
             const result=await api("memory.semantic",{query:value,model,limit:8});
             if(n!==modalRevision)return;
             if(result.some(m=>entries.get(m.key)?.revision!==m.revision))throw Error("记忆已变化，请重新打开项目记忆。");
             for(const {row} of entries.values())row.hidden=true;
             for(const item of result){
                const {row,badge}=entries.get(item.key);
                badge.textContent=item.exact?"文字匹配":"语义相似度 "+item.score.toFixed(2);
                badge.hidden=row.hidden=false;list.append(row);
             }
             summary.textContent=result.length?"相关记忆 · "+result.length+" 条，文字匹配优先":"没有可引用的记忆。";
          }catch(e){
             if(n===modalRevision){filter();throw e;}
          }finally{
             list.hidden=chosen.input.disabled=collapse.disabled=query.input.disabled=find.disabled=false;
          }
      },"search","primary");
      extra.append(chosen,node("small","muted","仅在本机处理可引用的记录。不会保存记忆向量。"),foot(collapse,find));
      query.input.focus();
    },"search","btn end");
    tools.append(semantic);
 }
 for(const m of data){
   const {key:k,value:v}=m;
   const row=node("section","section"),top=node("div","row");
   top.append(node("strong","",(m.pinned?"★ ":"")+k),btn("编辑",()=>noteForm(m),"pen","end muted"),ib("删除",()=>confirmAction("删除记忆",k+"\n"+v,"删除",async()=>{
    await api("memory.forget",{key:k,previous:v,revision:m.revision});await memory();
   }),"trash"));row.append(top,node("p","",v));
   const by={user:"手动记录",legacy:"早期记录",session:"会话保存"}[m.origin];
   row.append(node("small","muted",[by,m.source,m.updated_ms?age(m.updated_ms):"",m.expires_utc?"到期 "+new Date(m.expires_utc*1000).toLocaleDateString():""].filter(Boolean).join(" · ")));
   if(m.thread_id)row.append(btn("查看来源会话",()=>{closeDialog();return openSession(m.thread_id)},"message","btn"));
   if(m.status!=="active")row.append(node("p","feedback",({expired:"已到期",unavailable:"来源文件不可用",stale:"来源内容已变化",sensitive:"疑似含有凭据"})[m.status]+"，已暂停引用。"));
   const badge=node("small","muted");badge.hidden=true;row.append(badge);
   entries.set(k,{row,badge,revision:m.revision,source:[k,v,m.source||""].join("\n").toLowerCase()});
   list.append(row);
 }
}
function noteForm(m={}){
 const {key:k,value:previous}=m;
 openDialog(k?"编辑记忆":"添加记忆");const key=field("标题",k),value=field("项目约定或已核实的决定",m.status==="sensitive"?"":previous,"area");
 const source=field("关联文件（可选）",m.source||"","text","相对项目根目录的路径"),pin=check("固定并优先引用，禁止模型改写",m.pinned);
 const date=m.expires_utc?new Date(m.expires_utc*1000):null;
 const expires=field("到期时间（可选）",date?new Date(+date-date.getTimezoneOffset()*60000).toISOString().slice(0,16):"","datetime-local");
 key.input.readOnly=Boolean(k);body.append(key,value,source,expires,pin,node("small","","请勿保存密钥。保存时会核对文件内容，之后文件变化会暂停引用。"));
 if(m.status==="stale")body.append(node("p","feedback","请核对新文件内容。保存后将绑定当前版本。"));
 body.append(foot(btn("返回",memory,null,"btn"),btn("保存",async()=>{
  const path=source.input.value.trim()||null;
  const expiry=expires.input.value?Math.floor(+new Date(expires.input.value)/1000):null;
  if(expiry!==null&&(!Number.isFinite(expiry)||expiry<=Date.now()/1000))throw Error("请选择未来的时间，或清空到期时间。");
  const metadata={source:path,pinned:pin.input.checked,expires_utc:expiry};
  if(path&&path===m.source&&m.status==="active")metadata.source_sha256=m.sha256;
  await api("memory.set",{key:key.input.value.trim(),value:value.input.value.trim(),previous,revision:m.revision,metadata});await memory();
 },null,"primary")));(k?value:key).input.focus();
}
async function packageView(){
 const n=openDialog("本地插件",true);
 const [rows,retained]=await Promise.all(["list","retained"].map(action=>api("package",{action})));if(n!==modalRevision)return;
 body.append(foot(btn("返回扩展",library,"left","btn"),btn("检查安装包",inspectPackage,"plus","btn")));
 if(!rows.length&&!retained.length)body.append(node("p","emptyPane","尚未安装托管插件。可从项目内的插件目录检查并安装。"));
 for(const row of rows){
  const p=row.package;
  const line=node("div","section");
  const action=(op,title,detail)=>btn(title,()=>confirmAction(title,row.name+"\n"+detail,"确认",async()=>{
    await api("package",{action:op,name:row.name});await config();await packageView();
  }),null,op==="uninstall"?"btn danger":"btn");
  line.append(node("strong","",row.name+"  ·  "+(p?.version||"未知版本")),node("p","muted",[row.enabled?"已启用":"已停用",p?.format,row.pinned?"固定版本":"",row.locked?"已校验内容":"早期安装包"].filter(Boolean).join(" · ")));
  if(row.error)line.append(node("div","feedback",row.error));
  if(p)line.append(node("small","muted","SHA-256  "+p.sha256));
  if(row.provenance?.source){
   const src=row.provenance.source;
   line.append(node("p","muted",[row.provenance.catalog?"目录条目 "+row.provenance.catalog:"",src.commit?"Git "+src.commit.slice(0,12):"",src.origin||src.path].filter(Boolean).join(" · ")));
  }
  const actions=foot(action(row.enabled?"disable":"enable",row.enabled?"停用":"启用","将在下次任务生效。"));
  if(p)actions.append(action(row.pinned?"unpin":"pin",row.pinned?"解除固定":"固定版本","固定后需解除才能更新或回退。"));
  if(row.rollback&&!row.pinned)actions.append(action("rollback","回退","切换至上个版本。程序授权绑定到安装包内容。"));
  actions.append(action("uninstall","卸载","保留已安装文件与用户配置，不再加载插件。"));
  line.append(actions);body.append(line);
 }
 if(retained.length)body.append(node("h3","","已卸载"),node("p","muted","这里保留了旧版本。清理只影响本机安装副本，用户配置和项目源文件会保留。"));
 for(const record of retained){
   const line=node("div","section");
   line.append(node("strong","",record.name),node("span","muted"," · "+record.versions+" 个已记录版本"));
   if(record.versions)line.append(foot(btn("预览清理",()=>purgePackage(record.name),"trash","btn danger")));
   else line.append(node("p","muted","早期安装包缺少文件校验记录，不能自动清理。"));
   body.append(line);
 }
}
async function purgePackage(name){
 const n=openDialog("清理安装副本",true);
 const back=btn("返回插件",packageView,"left","btn");
 body.append(back);
 const plan=await api("package",{action:"purge",name});
 if(n!==modalRevision)return;
 body.replaceChildren();
 const pairs=Object.entries(plan.files);
 body.append(node("h3","",name),node("p","muted",plan.versions+" 个版本 · "+pairs.length+" 个文件 · "+plan.bytes.toLocaleString()+" B"),
   node("p","","清理后无法恢复。只删除下列安装文件和它们的空目录，保留本机配置和插件来源。"));
 if(plan.interrupted)body.append(node("p","feedback","上次清理中断，已重新核对剩余文件。"));
 if(pairs.length)body.append(node("pre","",pairs.map(([path,sha])=>path+"\nSHA-256  "+sha).join("\n\n")));
 body.append(foot(back,btn("确认清理",async ev=>{
    const button=ev.target.closest("button");button.disabled=true;
    try{
      await api("package",{action:"purge",name,approve:plan.approval_sha256});
      if(n===modalRevision)await packageView();
    }catch(e){button.disabled=false;throw e}
 },null,"btn danger")));
}
function packageCompatibility(r){
 const box=node("div","pluginCompatibility");
 const labels={supported:"支持",metadata_only:"仅供查看",standard_directory_only:"仅标准目录",requires_local_binding:"需本机绑定",unsupported:"不支持"};
 for(const [title,report] of [["清单字段",r.fields],["钩子事件",r.hook_events]]){
   const items=Object.entries(report||{});
   if(!items.length)continue;
   box.append(node("h3","",title));
   const table=node("dl","");
   for(const [name,level] of items){
     const key=node("dt","",name);
     key.dir="auto";
     if(report===r.hook_events&&r.hook_bindings?.[name])key.append(node("small","muted"," → "+r.hook_bindings[name]));
     const status=node("dd","",Object.hasOwn(labels,level)?labels[level]:"不支持");
     status.dataset.level=level;
     table.append(key,status);
   }
   box.append(table);
 }
 const detail=node("details","");
 detail.append(node("summary","","查看来源与完整摘要"),node("pre","",pretty({manifest:r.manifest,manifest_sha256:r.manifest_sha256,sha256:r.sha256,source:r.provenance?.source})));
 box.append(detail);
 return box;
}
async function inspectPackage(){
 const n=openDialog("检查插件",true);
 const kind=select("来源",{directory:"项目内目录",git:"本地 Git 提交",catalog:"已配置的插件目录"},"directory");
 const path=field("项目内路径","","text","例  plugins/notes"),commit=field("完整提交 ID","","text","40 或 64 位十六进制");
 const catalog=select("选择插件",{"":"请选择"},""),hint=node("p","muted");
 const panel=node("div","section");
 let rows=[],rev=0;
 function reset(){
   rev++;panel.replaceChildren();
   const k=kind.input.value;
   path.hidden=k==="catalog";commit.hidden=k!=="git";catalog.hidden=k!=="catalog";
   const item=rows.find(row=>row.id===catalog.input.value);
   hint.textContent=k==="catalog"?(item?[item.source.origin||item.source.path,item.source.commit?.slice(0,12),"SHA-256 "+item.sha256.slice(0,16)].filter(Boolean).join(" · "):
    "从用户主目录的 plugin-catalog.json 读取，联网来源需要额外配置访问权限。"):k==="git"?"仅读取当前仓库的已提交内容，留空路径可检查根目录。":"使用当前工作区的插件文件，包含尚未提交的改动。";
 }
 for(const f of [kind,path,commit,catalog])f.input.oninput=reset;
 kind.input.onchange=reset;catalog.input.onchange=reset;
 reset();
 body.append(kind,path,commit,catalog,hint,foot(btn("返回插件",packageView,"left","btn"),btn("检查内容",async()=>{
   const k=kind.input.value,source=path.input.value.trim(),v=++rev;
   if(k==="directory"&&!source)throw Error("请输入项目内目录");
   if(k==="git"&&!commit.input.value.trim())throw Error("请输入完整提交 ID");
   if(k==="catalog"&&!catalog.input.value)throw Error("请选择插件");
   const options=k==="catalog"?{catalog:catalog.input.value}:k==="git"?{source:source||".",commit:commit.input.value.trim()}:{source};
   panel.replaceChildren(node("p","muted","正在核对插件来源和内容…"));
   let r;
   try{r=await api("package",{action:"inspect",...options})}
   catch(e){if(n===modalRevision&&v===rev)panel.replaceChildren(node("p","feedback",errMsg(e)));return;}
   if(n!==modalRevision||v!==rev)return;
   panel.replaceChildren(node("strong","",r.name+" · "+(r.version||"本地版本")),node("p","muted",r.format+" · "+r.files+" 个文件 · "+r.bytes+" 字节"),
     node("p","","技能 "+r.skills.length+" · 命令 "+r.commands.length+" · 只读角色 "+r.agents.length),
     packageCompatibility(r),
     node("p","muted","安装时不会执行脚本。要启用钩子或 MCP 服务，请在本机绑定可信程序和这份插件的摘要。"),
     foot(btn("安装并启用",async()=>{
       if(v!==rev||n!==modalRevision)return;
       await api("package",{action:"install",name:r.name,...options,sha256:r.sha256,approve:r.approval_sha256});
       if(n!==modalRevision)return;await config();await packageView();
     },null,"primary")));
 },"scan","btn")),panel);
 try{
   rows=await api("package.catalog");
   if(n!==modalRevision)return;
   for(const item of rows)catalog.input.add(new Option(item.name+" · "+item.id,item.id));
 }catch(e){if(n===modalRevision)body.append(node("p","feedback",errMsg(e)))}
}
async function diagnoseExtensions(){
 const n=openDialog("扩展诊断",true);
 const v=await api("extensions.diagnose");if(n!==modalRevision)return;
 body.append(foot(btn("返回扩展",library,"left","btn")));
 for(const error of v.warnings)body.append(node("p","feedback",error));
 if(!v.warnings.length)body.append(node("small","muted","已检查本机配置。连接状态需在对应服务中单独验证。"));
 for(const [title,rows] of [["技能",v.skills],["角色",v.roles],["钩子程序",v.programs],["MCP 服务",v.mcp],["本机程序授权",v.bindings]]){
   const d=node("details","section");d.append(node("summary","",title+" · "+rows.length),node("pre","",pretty(rows)));body.append(d);
 }
}
async function skillPreview(seed){
 const n=openDialog("预览技能调用",true);
 const task=field("任务或快捷命令",typeof seed==="string"?seed:promptBox.value,"area","输入日常任务，或输入 /技能名 参数");
 const view=node("div");
 const run=btn("预览匹配",async()=>{
   if(!task.input.value.trim())throw Error("请输入任务或快捷命令。");
   run.disabled=true;
   const current=task.input.value;
   try{
    const r=await api("skill.preview",{prompt:current});
    if(modalRevision!==n||task.input.value!==current)return;
    const labels={catalog:"未自动选中",automatic:"自动选中",mention:"明确指定",slash:"快捷命令",explicit:"手动选择"};
    view.replaceChildren(node("h3","",labels[r.activation]||r.activation));
    for(const item of r.rendered){
     const d=node("details","section");d.open=true;
     d.append(node("summary","",item.name+" · "+item.sha256.slice(0,10)),node("pre","",item.body));view.append(d);
    }
    if(!r.rendered.length)view.append(node("p","muted",r.auto_skills?"没有足够明确的匹配。可选择下方建议，或直接指定技能。":"可手动添加技能，或在设置中开启自动选择。"));
    for(const item of r.matches){
     if(!item.user_invocable){view.append(node("p","muted",item.name+" · 仅供模型发现"));continue;}
     const b=btn(item.name,()=>{
       task.input.value="/"+item.name+" "+current;
       view.replaceChildren();task.input.focus();
     },"boxes");
     b.append(node("small","end",item.terms.join(" · ")));view.append(b);
    }
    view.append(foot(btn("放入输入框",()=>{
     closeDialog();promptBox.value=current;updateSend();promptBox.focus();
    },"pen","primary")));
   }catch(e){if(modalRevision===n)view.replaceChildren(node("p","feedback",errMsg(e)));}
   finally{run.disabled=false;}
 },"scan","btn");
 task.input.oninput=()=>view.replaceChildren();
 body.append(node("p","muted","这里只在本机检查匹配和参数替换。不会调用模型或执行脚本，技能不会增加权限。"),task,foot(run),view);
 task.input.focus();
}
async function library(){
 closeRail();const n=openDialog("技能与扩展",true);
 const controls=foot(btn("诊断",diagnoseExtensions,"scan","btn"),btn("配置",settings,"gear","btn"));
 if(state.cfg.features.skills)controls.append(btn("预览技能",()=>skillPreview(),"scan","btn"));
 controls.append(btn("项目工作流",workflows,"list","btn"),btn("浏览器验证",browserPlans,"scan","btn"));
 controls.append(btn("SSH 远程运行",()=>transfers("ssh"),"term","btn"),btn("文档与媒体",()=>transfers("media"),"image","btn"));
 if(state.cfg.features.plugins)controls.append(btn("本地插件",packageView,"boxes","btn"));
 body.append(controls);
 const [skills,plugins,rules]=await Promise.all([api("skills"),api("plugins"),api("rules",{paths:state.files.filter(v=>v.path).map(v=>v.path)})]);
 if(n!==modalRevision)return;libraryCache=skills;
 body.append(node("h3","","技能"));
 if(!skills.length)body.append(node("p","muted",state.cfg.features.skills?"没有发现可用技能":"技能已停用"));
 for(const s of skills){
   const row=node("section","section"),mode=!s.activation.user_invocable?"仅供模型发现":s.activation.allow_implicit?"可自动发现":"仅手动调用";
   if(s.activation.user_invocable){
    const b=btn(s.name,()=>attach(s),"boxes");
    b.append(node("small","end",mode));row.append(b);
   }else row.append(node("strong","",s.name+" · "+mode));
   row.append(node("p","",s.description),node("small","",s.path+" · "+s.sha256.slice(0,12)));
   if(s.activation.user_invocable)row.append(foot(btn("预览 /"+s.name,()=>skillPreview("/"+s.name+" "),"scan","btn")));
   if(s.activation.argument_hint)row.append(node("p","muted","参数 "+s.activation.argument_hint));
   body.append(row);
 }
 body.append(node("h3","","项目指令"));
 if(!rules.length)body.append(node("p","muted","尚未加载项目指令"));
 for(const r of rules){
   const d=node("details","section");d.append(node("summary","",(r.priority+1)+" · "+r.path),node("small","","生效目录 "+r.scope+" · "+r.sha256),node("pre","",r.text));body.append(d);
 }
 body.append(node("h3","","插件与连接"));
 if(!Object.keys(plugins).length&&!state.cfg.mcp.length)body.append(node("p","muted","没有可用的插件或 MCP 连接。"));
 for(const s of Object.values(plugins))body.append(node("p","",s.name+" · "+(s.version||"本地版本")),node("small","",s.root));
 for(const r of state.cfg.mcp){
  const row=node("div","section");
  row.append(node("strong","",r.name+" · "+r.transport),node("p","muted",r.tools.join("、")));
  row.append(btn("管理连接",()=>mcpDetails(r),"gear","btn"));
  body.append(row);
 }
}
let disposeApp;
async function openApp(server,tool,args,result){
 const revision=openDialog("交互工具 · "+tool,true);
 const identity={server:server.name,tool};
 const details=await api("app.open",identity);
 if(modalRevision!==revision)return;
 const status=node("p","muted","正在连接工具界面…"),prompt=node("div"),view=node("iframe","appView");
 view.title="隔离工具 · "+tool;
 view.setAttribute("sandbox","allow-scripts");
 view.setAttribute("allow","camera 'none'; microphone 'none'; geolocation 'none'; payment 'none'; clipboard-read 'none'; clipboard-write 'none'");
 view.referrerPolicy="no-referrer";
 body.append(node("p","",server.name+" · "+details.uri),node("small","muted","隔离界面 · 仅允许请求 "+tool+" · 需逐次确认 · "+details.sha256.slice(0,12)),status,prompt,view,
   foot(btn("返回连接",()=>mcpDetails(server),"left","btn")));
 const seen=new Set();
 let phase="new",count=0,waiting=false;
 const valid=()=>revision===modalRevision&&dialog.open&&view.isConnected;
 const post=v=>view.contentWindow?.postMessage({jsonrpc:"2.0",...v},"*");
 const fail=(id,message,code=-32601)=>post({id,error:{code,message}});
 const notice=(method,params)=>post({method,params});
 const hostContext=()=>({theme:document.documentElement.dataset.theme,locale:navigator.language,displayMode:"inline",platform:"web",containerDimensions:{width:view.clientWidth}});
 const got=ev=>{
   const d=ev.data;
   if(!valid()||ev.source!==view.contentWindow||ev.origin!=="null"||!d||d.jsonrpc!=="2.0"||typeof d.method!=="string")return;
   if(++count>150){disposeApp?.();view.remove();prompt.replaceChildren();status.textContent="消息过多，已关闭此工具。";return;}
   const {method,id}=d,p=d.params||{};
   if(id===undefined){
    if(method==="ui/notifications/initialized"&&phase==="init"){
     phase="ready";
     status.textContent="已连接 · 请只在上方确认栏授权操作";
     notice("ui/notifications/tool-input",{arguments:args.arguments||{}});
     notice("ui/notifications/tool-result",result);
    }
    if(method==="ui/notifications/size-changed"&&phase==="ready"&&Number.isFinite(p.height))view.height=String(Math.max(160,Math.min(520,Math.ceil(p.height))));
    return;
   }
   if(!(Number.isSafeInteger(id)||(typeof id==="string"&&id.length<=128)))return;
   if(seen.has(id))return fail(id,"duplicate request",-32600);
   seen.add(id);
   if(method==="ui/initialize"&&phase==="new"){
    if(p.protocolVersion!==details.version){status.textContent="不兼容的工具界面版本";return fail(id,"unsupported version",-32602)}
    phase="init";
    return post({id,result:{protocolVersion:details.version,hostCapabilities:{serverTools:{}},hostInfo:{name:"CodeAgent",version:state.cfg.release},hostContext:hostContext()}});
   }
   if(phase!=="ready")return fail(id,"initialize first",-32002);
   if(method==="ping")return post({id,result:{}});
   if(method!=="tools/call"||p.name!==tool)return fail(id,"operation not allowed");
   if(waiting)return fail(id,"another action is pending",-32000);
   const input=p.arguments??{};
   let raw;
   try{raw=JSON.stringify(input);}catch{return fail(id,"invalid JSON",-32602)}
   if(!input||Array.isArray(input)||typeof input!=="object"||!raw||raw.length>32768)return fail(id,"invalid arguments",-32602);
   waiting=true;
   const finish=()=>{prompt.replaceChildren();waiting=false;};
   const allow=btn("批准一次",async()=>{
    if(!valid()||allow.disabled)return;
    allow.disabled=true;deny.disabled=true;
    try{
     const r=await api("app.call",{...identity,sha256:details.sha256,arguments:JSON.parse(raw)});
     if(valid())post({id,result:r});
    }catch(e){if(valid()){fail(id,"request failed",-32000);inform(errMsg(e));}}
    finally{finish()}
   },null,"primary");
   const deny=btn("拒绝",()=>{finish();fail(id,"permission denied",-32000)},null,"btn");
   prompt.className="feedback";
   prompt.replaceChildren(node("strong","","确认调用 "+server.name+" / "+tool+"？"),node("pre","",pretty(JSON.parse(raw))),foot(deny,allow));
   body.scrollTop=0;
 };
 disposeApp=()=>{
  if(phase==="ready")post({id:"close",method:"ui/resource-teardown",params:{}});
  window.removeEventListener("message",got);
  phase="closed";disposeApp=null;
 };
 window.addEventListener("message",got);
 view.src=details.src;
 setTimeout(()=>{if(valid()&&phase!=="ready")status.textContent="工具没有完成握手，可能需要本机未授权的外部资源。"},8000);
}

async function localInference(kind="embedding"){
 const voice=kind==="speech",n=openDialog(voice?"语音转写":"语义查找",true);
 if(!state.cfg.host_exec){requireHost();return;}
 const hosts=(await api("model.list")).filter(m=>m.kind===kind);if(n!==modalRevision)return;
 if(!hosts.length){
   body.append(node("p","muted","请在 CodeAgent 主目录的 models.json 中配置本地 "+(voice?"faster-whisper 语音模型":"MiniLM 向量模型")+" 和 Python 环境。本功能不下载模型。"));return;
 }
 const chosen=select("本机模型",Object.fromEntries(hosts.map(m=>[m.name,m.name+(m.available?"":" · 路径不可用")])),hosts[0].name);
 const query=voice?select("识别语言",{"":"自动检测",zh:"中文",en:"英语",ja:"日语",ko:"韩语",es:"西班牙语",fr:"法语",de:"德语"},""):field("想找什么","","text","例如 怎样撤销一次文件修改");
 const paths=voice?field("项目内的音频","","text","例如 notes/meeting.wav"):field("查找范围 · 每行一个项目文件",state.files.filter(f=>f.path&&!f.src&&!f.image).map(f=>f.path).join("\n"),"area","docs/guide.md\nsrc/main.rs");
 const output=node("div"),status=node("p","muted");
 const execute=btn(voice?"开始转写":"查找",async()=>{
    const files=paths.input.value.split("\n").map(s=>s.trim()).filter(Boolean);
    if(!files.length||files.length>(voice?1:32))throw Error(voice?"请输入一个音频路径。":"请指定 1 至 32 个文件。");
    if(!voice&&!query.input.value.trim())throw Error("请输入查找内容。");
    const model=chosen.input.value;
    execute.disabled=true;
    release.disabled=clear.disabled=chosen.input.disabled=true;
    output.replaceChildren(node("p","muted",voice?"正在本机识别语音…":"正在本机分析所选文件…"));
    try{
      const data=await api(voice?"model.speech":"model.search",voice?{model,path:files[0],language:query.input.value||null}:{model,query:query.input.value,files});
      if(n!==modalRevision)return;
      output.replaceChildren(node("p","muted",model+(data.keep_alive_secs?(data.reused?" · 已复用模型":" · 首次加载"):"")+" · "+(data.elapsed_ms/1000).toFixed(1)+" 秒 · "+(voice?data.language+" · "+data.duration.toFixed(1)+" 秒音频":data.passages+" 段 · "+data.cached_passages+" 段来自缓存")));
      if(voice){
        const text=field("转写结果 · 可编辑",data.text,"area");
        const insert=btn("放入输入框",()=>{
           if(!text.input.value.trim())throw Error("没有可插入的内容。");
           promptBox.value=[promptBox.value.trimEnd(),text.input.value.trim()].filter(Boolean).join("\n");
           closeDialog();updateSend();promptBox.focus();
        },"pen","primary");
        output.append(text,foot(insert));text.input.focus();
        const detail=node("details","section");detail.append(node("summary","","分段时间"));
        for(const s of data.segments)detail.append(node("p","",s.start+"–"+s.end+"s　"+s.text));output.append(detail);
      }else for(const r of data.results){
        const row=node("section","section");
        row.append(node("strong","",r.path+" · "+r.start+"–"+r.end),node("small","muted",r.exact?"　精确匹配":"　相似度 "+r.score.toFixed(3)),node("pre","",r.text),btn("引用这些行",()=>attach(r,r.start,r.end),"clip","btn"));
        output.append(row);
      }
      output.scrollIntoView({block:"nearest"});
    }catch(e){output.replaceChildren();throw e;}finally{execute.disabled=release.disabled=clear.disabled=chosen.input.disabled=false;}
 },voice?"pen":"search","primary");
 const clear=btn("清除缓存",async()=>{
    await api("model.clear",{model:chosen.input.value});if(n===modalRevision)output.replaceChildren(node("p","muted","当前模型的项目向量已清除。"));
 },null,"btn");
 const release=btn("释放模型",async()=>{
    release.disabled=true;
    try {
      const r=await api("model.release",{});
      if(n===modalRevision)status.textContent=r.released?"已释放本地模型。查找结果和转写草稿仍在当前窗口。":"没有驻留的本地模型。";
    }finally{release.disabled=false;}
 },null,"btn");
 const refresh=()=>{
   const m=hosts.find(m=>m.name===chosen.input.value);
   release.hidden=!m.keep_alive_secs;
   clear.hidden=voice||!m.cache;
   status.textContent=voice?"支持 16 位 PCM WAV，最长 5 分钟，最大 16 MiB。只处理所选文件，文本由你确认后插入。":"仅使用指定文件，精确匹配优先。"+(m.cache?"本机保留最近一次查找的向量，文件变更后重算。":"不保存向量。");
   if(m.keep_alive_secs)status.textContent+="　空闲 "+m.keep_alive_secs+" 秒后释放模型，切换模型时会重新加载。";
   output.replaceChildren();
 };
 chosen.input.onchange=refresh;refresh();
 body.append(chosen,query,paths,status,foot(clear,release,execute),output);
}

const flowLabels={running:"执行中",completed:"已完成",timeout:"超时",cancelled:"已停止",failed:"执行失败",approval_required:"等待确认",unknown:"结果未知，请核对检查点"};
async function workflows(){
 closeRail();const n=openDialog("项目工作流",true);
 const path=field("项目中的脚本","","text","例如 tools/check.star 或 workflow.json");
 const seconds=field("最长运行秒数",30,"number");seconds.input.min=1;seconds.input.max=120;seconds.input.step=1;
 const history=node("div"),output=node("div"),busyNote=node("p","muted");
 busyNote.setAttribute("role","status");
 let timer,serial=0,waiting=false;
 const alive=()=>dialog.open&&modalRevision===n;
 function audit(row){
  const details=node("details","section");
  details.append(node("summary","",new Date(row.created_ms).toLocaleString("zh-CN")+" · "+(row.source_kind==="model"?"模型只读":row.source_kind==="json"?"JSON":"Starlark")+" · "+(flowLabels[row.status]||row.status)));
  details.append(node("p","muted","任务 "+row.id+" · 脚本 "+row.source_sha256.slice(0,12)));
  details.ontoggle=()=>{
   if(!details.open||details.dataset.loaded)return;
   details.dataset.loaded="true";
   api("workflow.status",{id:row.id}).then(info=>{
    if(!alive())return;
    for(const x of info.audit){
     if(x.phase==="started")continue;
     const label=x.phase==="approved"?"已批准":x.phase==="preview"?"已预览":x.success?"成功":"失败";
     details.append(node("p","", (x.call?x.call+" · ":"")+x.tool+" · "+label+(x.elapsed_batch_ms!=null?" · "+x.elapsed_batch_ms+" ms":"")));
     if(x.checkpoint)details.append(btn("查看检查点",()=>{closeDialog();return checkpoint(x.checkpoint)},"diff","btn"));
    }
    const raw=node("details");raw.append(node("summary","","查看审计记录"),node("pre","",pretty(info)));details.append(raw);
   }).catch(e=>{delete details.dataset.loaded;details.append(node("p","feedback",errMsg(e)));});
  };
  return details;
 }
 async function refresh(){
  clearTimeout(timer);if(!alive())return;
  const seq=++serial;
  let rows;
  try{rows=await api("workflow.list");}
  catch(e){if(alive()&&seq===serial)history.replaceChildren(node("p","feedback",errMsg(e)));return;}
  if(!alive()||seq!==serial)return;
  const live=rows.filter(r=>r.status==="running");
  const list=[...live,...rows.filter(r=>r.status!=="running").slice(0,12)];
  const key=list.map(r=>r.id+r.status).join();
  if(history.dataset.key!==key){
   history.dataset.key=key;
   history.replaceChildren(node("h3","","最近运行"));
   if(!list.length)history.append(node("p","muted","还没有工作流记录"));
   for(const row of list){
    if(row.status==="running")history.append(foot(btn("停止 "+row.id.slice(0,8),async e=>{
     const b=e.target.closest("button");b.disabled=true;
     try{await api("workflow.cancel",{id:row.id});b.textContent="正在停止…";}
     catch(err){b.disabled=false;throw err}
    },"square","btn")));
    history.append(audit(row));
   }
  }
  if(live.length||waiting)timer=setTimeout(refresh,700);
 }
 function reset(){if(!waiting)output.replaceChildren();}
 path.input.oninput=seconds.input.oninput=reset;
 async function execute(id){
  if(waiting)return;
  if(!id.path||!seconds.input.reportValidity()||!id.seconds)throw Error("请输入脚本路径和 1 至 120 秒的运行时限。");
  waiting=path.input.disabled=seconds.input.disabled=runFlow.disabled=true;
  busyNote.textContent=id.scope_sha256?"正在重新核对文件与权限…":"正在运行，可在下方停止。";
  output.replaceChildren();refresh();
  try{
   const r=await api("workflow.run",id);if(!alive())return;
   output.append(node("h3","",flowLabels[r.status]||r.status),node("p","muted",r.tool_calls+" 次工具调用 · "+r.elapsed_ms+" ms · "+r.source_sha256.slice(0,12)));
   if(r.error)output.append(node("p","feedback",r.error));
   if(r.status==="approval_required"){
    output.append(node("p","muted","核对以下 "+r.proposed.length+" 个文件，确认后整批写入。输入变化或超过 10 分钟需重新预览。"));
    for(const f of r.proposed)output.append(node("strong","",f.path),lineView(f.unified||"空文件 · "+(f.after?"创建":"删除"),true));
    output.append(foot(btn("放弃",reset,null,"btn"),btn("确认写入",()=>execute({...id,scope_sha256:r.scope_sha256}),"check","primary")));
   }
   if(r.checkpoint)output.append(foot(btn("查看检查点",()=>{closeDialog();return checkpoint(r.checkpoint)},"diff","btn")));
   if(r.results?.length)output.append(node("h3","","输出"),node("pre","",pretty(r.results)));
   if(r.status==="approval_required")output.scrollIntoView({block:"start"});
  }finally{
   busyNote.textContent="";
   waiting=path.input.disabled=seconds.input.disabled=runFlow.disabled=false;refresh();
  }
 }
 const runFlow=btn("运行并预览",()=>execute({path:path.input.value.trim(),seconds:Number(seconds.input.value)}),"bolt","primary");
 const help=node("details","section");
 help.append(node("summary","","查看 Starlark 示例"),node("pre","",'rows = read_many(["README.md", "Cargo.toml"])\nfor entry in rows:\n    if entry.complete:\n        emit(entry.total_lines)'));
 body.append(node("p","muted","支持受限的 Starlark 和 JSON 步骤。模型只能读取项目。手动运行的脚本可用 propose 提议修改，写入需要你确认。"),help,path,seconds,foot(runFlow),busyNote,output,history);
 await refresh();
}
function chargeLine(r){
 const val=v=>"$"+Number(v).toFixed(6).replace(/0+$/,"").replace(/\.$/,"");
 const parts=[];
 if(r.cost_limit_usd!=null)parts.push("单次上限 "+val(r.cost_limit_usd));
 if(r.cost_usd!=null)parts.push("服务回报 "+val(r.cost_usd));
 const label={local_unpriced:"本机运行，未计资源费用",external_unknown:"主机费用由外部结算",unknown:"费用待确认",disputed:"报告费用超出上限，请核账",not_submitted:"需发送文件给服务商"};
 if(label[r.charge_status])parts.push(label[r.charge_status]);
 return parts.join(" · ");
}
async function transferDetail(id){
 const n=openDialog("查看运行记录",true);
 const view=node("div"),action=node("div","formFoot");
 body.append(view,action);
 const live=()=>n===modalRevision&&dialog.open;
 let stopping=false;
 async function poll(){
   if(!live())return;
   const r=await api("transfer.status",{id});
   if(!live())return;
   const label={running:"运行中",cancelled:"已取消",completed:"已完成",timeout:"超时",failed:"失败",unknown:"结果待核实"}[r.status];
   const name={approved:"等待执行",connecting:"正在连接主机",uploading:"正在传输选定文件",converting:"正在本机转换",submitting:"正在提交",queued:"等待服务处理",running:"正在执行",cancelling:"正在取消",checking:"正在校验输出"}[r.phase];
   if(r.restricted)view.replaceChildren(node("h3","",label),node("p","feedback","当前策略已限制运行记录。仍可停止已启动的任务。"));
   else view.replaceChildren(node("h3","",r.request.name+" · "+label),node("p","",r.request.path),node("p","muted","主机 "+(r.host==="local"?"本机":r.host)+" · "+chargeLine(r)));
   if(r.status==="running"){
    const p=node("progress","transferProgress");p.max=100;if(r.progress!=null)p.value=r.progress;p.setAttribute("aria-label","任务进度");
    view.append(p,node("p","muted",(name||"运行中")+(r.progress==null?"":" · "+r.progress+"%")));
    if(!action.childElementCount){
      const end=btn("停止任务",async()=>{
       if(stopping)return;stopping=true;end.disabled=true;end.textContent="正在停止…";
       try{await api("transfer.cancel",{id})}catch(e){if(live()){stopping=false;end.disabled=false;end.textContent="停止任务";throw e;}}
      },null,"btn");
      action.append(end);
    }
    setTimeout(()=>run(poll),850);return;
   }
   if(r.restricted){action.replaceChildren();return;}
   action.replaceChildren(btn("返回运行记录",()=>transfers(r.request.kind),"left","btn"));
   if(r.error)view.append(node("p","feedback",stripAnsi(r.error)));
   if(r.status==="unknown")view.append(node("p","feedback","无法确认远端是否完成。请先核对主机或服务商记录，避免重复执行和扣费。"));
   if(r.elapsed_ms!=null)view.append(node("small","muted","用时 "+(r.elapsed_ms/1000).toFixed(1)+" 秒"+(r.exit==null?"":" · 退出码 "+r.exit)));
   for(const file of r.outputs||[]){
     const item=node("section","section");
     item.append(btn(file.name,()=>{closeDialog();return showArtifact(file);},"files","btn"),
       node("p","muted",file.mime+" · "+file.bytes.toLocaleString()+" B · SHA-256 "+file.sha256.slice(0,12)));
     view.append(item);
   }
   for(const [title,s] of [["标准输出",r.stdout],["错误输出",r.stderr]]){
     if(!s?.bytes)continue;
     view.append(node("h3","",title+(s.remote_limit?" · 保留前 1 MiB":"")),node("pre","",stripAnsi(s.text)));
     if(s.artifact)view.append(btn("查看日志文件",async()=>{
       const row=(await api("artifact.list")).find(a=>a.sha256===s.artifact.sha256);
       if(!row)throw Error("日志已清理。");
       closeDialog();await showArtifact(row);
     },"files","btn"));
   }
   const d=node("details","section");d.append(node("summary","","输入与运行编号"),node("pre","",pretty({id,inputs:r.inputs,forward:r.forward})));view.append(d);
 }
 await poll();
}
async function transfers(kind){
 closeRail();const remote=kind==="ssh";
 const n=openDialog(remote?"SSH 远程运行":"文档与媒体",true);
 const live=()=>n===modalRevision&&dialog.open;
 if(!state.cfg.host_exec){requireHost();return;}
 const [list,history]=await Promise.all([api("transfer.available",{kind}),api("transfer.list")]);
 if(!live())return;
 const message=node("p","muted",remote?"只上传清单中列出的文件。命令在已配置的主机执行，取回的文件保存在输出列表中。":"从项目中选择一个输入文件，预览处理位置和费用后再执行。");
 body.append(message);
 if(!list.length)body.append(node("p","feedback","请先在主目录的 "+(remote?"runners.json 中配置 SSH 主机、专用密钥和命令。":"media.json 中配置本地转换器或媒体服务。")));
 else{
  const profile=select(remote?"主机与命令":"处理方式",Object.fromEntries(list.map(p=>[p.name,p.name+" · "+(p.host==="local"?"本机":p.host)])),list[0].name);
  const file=field(remote?"项目内的传输清单":"项目内的输入文件","","text",remote?"例如 ops/check.json":"例如 notes/report.txt");
  const hint=node("p","muted"),out=node("section","section");
  out.hidden=true;
  let rev=0;
  const check=btn("核对任务",async()=>{
   const ticket=++rev;
   const req={kind,name:profile.input.value,path:file.input.value.trim()};
   if(!req.path)throw Error("请填写项目内的文件路径。");
   check.disabled=true;
   try{
    const {preview:r,scope_sha256}=await api("transfer.preview",req);
    if(!live()||ticket!==rev)return;
    const ok=btn(r.host==="local"?"确认并转换":"确认并发送",async()=>{
     if(!live()||rev!==ticket)return;
     ok.disabled=true;check.disabled=true;profile.input.disabled=true;file.input.disabled=true;
     try{
      const started=await api("transfer.start",{request:req,scope_sha256});
      if(live())await transferDetail(started.id);
     }finally{
      if(live()){check.disabled=false;profile.input.disabled=false;file.input.disabled=false;reset();}
     }
    },null,"primary");
    out.replaceChildren(node("h3","","确认本次操作"),node("p","","运行位置 "+(r.host==="local"?"本机":r.host)+" · 最长 "+r.timeout_secs+" 秒"),
      node("p",r.host==="local"?"muted":"feedback",chargeLine(r)));
    if(r.argv)out.append(node("pre","",pretty(r.argv)));
    if(r.forward)out.append(node("p","feedback","运行期间将本机 127.0.0.1:"+r.forward.local+" 转发到远端 127.0.0.1:"+r.forward.remote));
    for(const f of r.inputs)out.append(node("p","",f.name+" · "+f.bytes.toLocaleString()+" B · "+f.sha256.slice(0,12)));
    out.append(node("p","muted","输出 "+(r.outputs.join("、")||"仅日志")),foot(ok));
    out.hidden=false;ok.scrollIntoView({block:"nearest"});
   }finally{if(live()&&ticket===rev)check.disabled=false;}
  },"scan","btn");
  const reset=()=>{
    rev++;out.replaceChildren();out.hidden=true;
    const p=list.find(t=>t.name===profile.input.value);
    hint.textContent=p.available?(remote?"仅使用已验证的主机密钥和专用身份":"输入 "+p.accepts.join("、")+" · 输出 "+p.output_type):"依赖未就绪 · "+(p.issue||"请核对 SSH 路径、凭据和主机文件。");
    check.disabled=!p.available;
  };
  file.input.oninput=profile.input.onchange=reset;
  reset();body.append(profile,hint,file,foot(check),out);
 }
 const rows=history.filter(v=>v.request?.kind===kind||v.restricted&&v.status==='running');
 if(rows.length)body.append(node("h3","","最近运行"));
 for(const r of rows.slice(0,18)){
    const item=btn(r.restricted?"运行中的任务 · "+r.id.slice(0,8):r.request.name+" · "+trimText(r.request.path,40),()=>transferDetail(r.id),"files");
    item.append(node("small","end",({running:"运行中",completed:"已完成",unknown:"待核实",failed:"失败",timeout:"超时",cancelled:"已取消"}[r.status]||r.status)+" · "+age(r.created_ms)));
    body.append(item);
 }
}

async function browserPlans(){
 const n=openDialog("浏览器验证",true);
 if(!state.cfg.host_exec){requireHost();return;}
 const hosts=await api("browser.list");if(n!==modalRevision)return;
 if(!hosts.length){
  body.append(node("p","muted","请先在主目录的 browsers.json 中配置 Node、Playwright 和浏览器的绝对路径。可选填一个本机开发服务器地址。"));return;
 }
 const host=select("运行环境",Object.fromEntries(hosts.map(h=>[h.name,h.name+" · "+(h.origin||"只加载清单内的文件")])),hosts[0].name);
 const file=field("项目内的步骤文件","","text","例如 tests/login-flow.json");
 body.append(host,file,node("p","muted","每次使用新浏览器档案。支持填写、点击、键盘、页面跳转、文本验证和截图。不要在步骤中保存账号凭据。"));
 const output=node("div");
 const preview=btn("核对操作",async()=>{
   const id={host:host.input.value,path:file.input.value.trim()};
   const data=await api("browser.preview",id);if(n!==modalRevision)return;
   const action=btn("执行并截图",async()=>{
    action.disabled=true;
    preview.disabled=true;
    const started=node("p","muted","正在打开浏览器…");
    output.prepend(started);body.scrollTop=0;
    try{
     const r=await api("browser.run",{...id,sha256:data.sha256});if(n!==modalRevision)return;
     output.replaceChildren(node("h3","",r.status==="completed"?"验证通过":"验证未通过"),node("p","muted",[r.title,r.path].filter(Boolean).join(" · ")));
     if(r.failure)output.append(node("p","feedback",r.failure));
     for(const [i,step] of r.steps.entries())output.append(node("p","", (step.ok?"✓ ":"✕ ")+(i+1)+" · "+step.op+" "+(step.text||step.path||"")));
     if(r.screenshot)output.append(btn("查看截图",()=>{closeDialog();return showArtifact({...r.screenshot,mime:"image/png"})},"files","btn"));
     for(const [name,lines] of [["控制台",r.console],["页面错误",r.errors],["拦截的请求",r.blocked]])if(lines?.length)output.append(node("h3","",name),node("pre","",lines.join("\n")));
    }finally{started.remove();preview.disabled=false;}
   },null,"primary");
   output.replaceChildren(node("p","feedback",(data.origin?"可与 "+data.origin+" 交互":"仅使用已核对的项目文件")+" · "+data.sha256.slice(0,12)),node("pre","",pretty(data.plan)),foot(action));
 },null,"btn");
 host.input.onchange=file.input.oninput=()=>output.replaceChildren();
 body.append(foot(preview),output);
}

async function mcpDetails(server){
 const n=openDialog("MCP 连接 · "+server.name,true);
 const auth=await api("mcp.auth",{server:server.name});if(n!==modalRevision)return;
 const back=()=>mcpDetails(server);
 const head=foot(btn("返回扩展",library,"left","btn"));
 body.append(head,node("small","muted",server.transport.toUpperCase()+"  ·  "+(server.version||"2025-11-25")));
 if(!state.cfg.features.mcp){
   body.append(node("p","feedback","当前项目未启用 MCP。"),foot(btn("打开设置",settings,"gear","btn")));return;
 }
 if(server.transport==="stdio"&&!state.cfg.host_exec){requireHost();return;}
 if(auth.kind==="oauth"){
   body.append(node("p","",auth.issuer),node("small","muted",auth.scopes.join(" · ")));
   const authLabel=auth.authorized?(auth.expired?(auth.refreshable?"访问令牌已过期，下次使用时将刷新":"授权已过期"):"已授权"):"尚未授权";
   body.append(node("h3","",authLabel));
   const actions=foot(btn(auth.authorized?"重新授权":"登录授权",()=>beginLogin(server),null,"btn"));
   if(auth.authorized)actions.append(btn("退出授权",()=>confirmAction("退出授权","仅删除本地授权。请在服务方管理远程授权。","删除本地授权",async()=>{
     await api("mcp.logout",{server:server.name});await back();
   }),null,"btn danger"));
   body.append(actions);
 }else if(auth.kind==="environment")body.append(node("p","muted",auth.present?"已配置环境凭据":"缺少环境凭据"));
 const browse={health:"连接诊断",tools:"可用工具",resources:"资源",templates:"资源模板",prompts:"提示模板"};
 const actions=node("div","formFoot");
 for(const [op,label] of Object.entries(browse))actions.append(btn(label,()=>mcpRun(server,op,{},label),null,"btn"));
 body.append(actions);
 const methods={call:"调用工具",read:"读取资源",prompt:"展开提示模板"};
 if(server.tasks)Object.assign(methods,{"start-task":"启动异步任务",tasks:"任务列表",task:"任务状态","task-result":"任务结果","cancel-task":"取消任务"});
 const kind=select("操作",methods,"call"),target=select("已允许的工具",Object.fromEntries(server.tools.map(k=>[k,k])),server.tools[0]);
 const params=field("工具参数（JSON 对象）","{}","area");
 body.append(kind,target,params);
 kind.input.onchange=()=>{
  const op=kind.input.value;
  target.hidden=!["call","start-task"].includes(op);
  params.hidden=op==="tasks";
  params.firstChild.textContent=target.hidden?"请求参数（JSON 对象）":"工具参数（JSON 对象）";
  params.input.value=op==="read"?'{"uri":""}':op==="prompt"?'{"name":"","arguments":{}}':!target.hidden?"{}":'{"taskId":""}';
 };
 body.append(foot(btn("继续",()=>{
  const op=kind.input.value;
  let args;try{args=params.hidden?{}:JSON.parse(params.input.value);}catch{throw Error("请输入有效的 JSON 对象。");}
  if(!args||typeof args!=="object"||Array.isArray(args))throw Error("参数需要是 JSON 对象。");
  if(!target.hidden)args={name:target.input.value,arguments:args};
  confirmAction(methods[op],server.name+"\n"+pretty(args),"发送请求",()=>mcpRun(server,op,args,methods[op]));
 },"right","primary")));
}
async function beginLogin(server){
 const n=openDialog("登录授权");
 const auth=await api("mcp.login",{server:server.name});
 const stop=()=>api("mcp.cancel_login",{id:auth.id});
 const url=new URL(auth.url);
 if(n!==modalRevision){await stop();return;}
 const link=node("a","btn","打开授权页");link.target="_blank";link.rel="noopener noreferrer";link.href=url.href;
 body.append(node("p","","请在新窗口确认授权，完成后返回本页。"),node("p","muted",url.origin),
   foot(btn("取消",async()=>{await stop();await mcpDetails(server)},null,"btn"),link));
 async function poll(){
   if(n!==modalRevision){await stop();return;}
   const v=await api("mcp.pending",{id:auth.id});
   if(n!==modalRevision)return;
   if(v.status==="pending")return setTimeout(()=>run(poll),900);
   if(v.status==="authorized")return mcpDetails(server);
   throw Error(v.error||"授权未完成");
 }
 await poll();
}
async function mcpRun(server,operation,args,label){
 const n=openDialog(server.name+" · "+label,true);
 const data=await api("mcp.start",{server:server.name,operation,arguments:args});
 const id=data.id,cancel=()=>api("mcp.cancel",{id});
 if(n!==modalRevision){await cancel();return;}
 const message=node("p","muted","正在等待服务响应…"),panel=node("div","section"),actions=foot(btn("停止请求",cancel,"square","btn"));
 body.append(message,panel,actions);
 let current="";
 async function answer(request_id,reply){
  const r=await api("mcp.answer",{id,request_id,answer:reply});
  if(n===modalRevision&&current===request_id){panel.replaceChildren();current="";message.textContent="已回复，等待服务完成…";}
  return r;
 }
 function ask(p){
  if(current===p.id)return;
  current=p.id;panel.replaceChildren();
  const d=p.data,fields=[],buttons=foot(btn("拒绝",()=>answer(p.id,{action:"decline"}),null,"btn"));
  if(p.kind==="form"){
   panel.append(node("h3","",d.message),node("p","feedback","仅向信任的服务提供必要信息。请勿输入密码、密钥或其他敏感信息。"));
   for(const [k,v] of Object.entries(d.schema.properties)){
    const required=d.schema.required?.includes(k);
    const title=(v.title||k)+(required?" *":"");
    const f=v.type==="boolean"?select(title,{"":"未选择","true":"是","false":"否"},""):Array.isArray(v.enum)?select(title,{"":"请选择",...Object.fromEntries(v.enum.map(o=>[o,o]))},""):field(title,"",v.type==="string"?"text":"number");
    fields.push({k,v,f,required});panel.append(f);if(v.description)panel.append(node("small","muted",v.description));
   }
  }else{
   panel.append(node("h3","",p.kind==="share"?"允许将以下结果发回 MCP 服务？":"允许该服务调用当前模型？"),node("p","muted",d.server+" → "+d.model));
   if(p.kind==="sample")panel.append(node("p","feedback","该请求可能产生额外费用。不会发送当前会话和项目内容。"));
   panel.append(node("pre","",d.text||pretty(d.request)));
  }
  buttons.append(btn(p.kind==="form"?"提交表单":p.kind==="share"?"允许分享":"允许调用",()=>{
    const content=Object.create(null);
    for(const {k,v,f,required} of fields){
      const x=f.input.value;if(x===""){if(required)throw Error("请填写 "+k);continue;}
      const value=v.type==="boolean"?x==="true":v.type==="string"?x:Number(x);
      if((v.type==="integer"&&!Number.isInteger(value))||(typeof value==="number"&&!Number.isFinite(value)))throw Error("请检查 "+k);
      content[k]=value;
    }
    return answer(p.id,{action:"accept",content});
  },"check","primary"));
  panel.append(buttons);
 }
 async function poll(){
  if(n!==modalRevision){await cancel();return}
  const v=await api("mcp.poll",{id});
  if(n!==modalRevision){if(!v.done)await cancel();return;}
  const progress=v.progress.at(-1);
  if(progress)message.textContent=[progress.progress+(progress.total?" / "+progress.total:""),progress.message].filter(Boolean).join(" · ");
  if(!v.done){
   if(v.pending)ask(v.pending);
   setTimeout(()=>run(poll),330);return;
  }
  panel.replaceChildren();
  message.textContent=v.error||"请求已完成";
  if(v.error)message.className="feedback";
  if(v.result){
   const r=v.result;
   if(r.pages>1)panel.append(node("small","muted","已读取 "+r.pages+" 页"));
   if(server.apps&&operation==="call"&&!r.result?.isError)panel.append(btn("打开隔离界面",()=>{
    const details=["来源 "+server.name,"工具 "+args.name,"会把本次参数与结果交给此服务提供的隔离界面。新工具请求需要你逐次批准。"].join("\n");
    confirmAction("打开工具界面",details,"继续",()=>openApp(server,args.name,args,r.result));
   },"boxes","btn"));
   panel.append(node("pre","",pretty(r.result)));
   if(operation==="health")panel.append(node("pre","",pretty(r.capabilities)));
  }
  actions.replaceChildren(btn("返回连接",()=>mcpDetails(server),"left","btn"));
 }
 await poll();
}
async function jobs(){
 closeRail();const n=openDialog("自动化任务",true);
 const [items,inbox]=await Promise.all([api("job.list"),api("job.inbox")]);if(n!==modalRevision)return;
 $("#jobCount").textContent=items.length||"";
 body.append(foot(btn("创建任务",newJob,"plus","btn"),btn("修复目标",()=>repairForm(),"bolt","btn"),btn("后台命令",processes,"term","btn"),btn("验证",verifyChecks,"check","btn")));
 if(inbox.length){
   const notes=node("details","section");notes.open=true;
   notes.append(node("summary","","未读通知 · "+inbox.length));
   for(const row of inbox){
     const label=({rescheduled:"本周期完成",unknown:"执行结果待核实",expired:"已过期",authorization_required:"需重新授权",blocked:"已阻塞"})[row.status]||statuses[row.status]||row.status;
     const b=btn(label+" · "+row.title,async()=>{await api("job.ack",{id:row.job_id,text:row.id});return jobDetails(row.job_id)},"timer");
     b.append(node("small","end",new Date(row.time*1000).toLocaleString()));notes.append(b);
   }
   body.append(notes);
 }
 if(!items.length)body.append(node("p","emptyPane","还没有任务。可安排只读调研，也可指定文件和验收条件来修复问题。"));
 for(const job of items){
   const button=btn(job.title||job.id,()=>jobDetails(job.id),job.repair?"bolt":"timer");
   const done=Object.values(job.states).filter(v=>v==="done").length;
   button.append(node("small","end",(job.cancelled?"已取消 · ":job.paused?"暂停 · ":"")+done+" / "+Object.keys(job.states).length));
   body.append(button);
 }
 body.append(node("small","","定时任务需要在同一项目运行 codeagent job serve。错过的周期会合并为一次执行。"));
}
function requireHost(){
 if(state.cfg.host_exec)return true;
 body.append(node("p","muted","当前配置不允许主机命令。使用前请确认项目信任、网络与读写权限。"),foot(btn("返回",jobs,null,"btn"),btn("查看设置",settings,"gear","btn")));
 return false;
}
function processSummary(r){
 const label=({timeout:"超时",queued:"排队中",skipped:"已跳过",passed:"通过"})[r.status]||statuses[r.status]||r.status;
 return [label,r.exit!=null?"退出码 "+r.exit:"",r.elapsed_ms!=null?r.elapsed_ms+" ms":""].filter(Boolean).join(" · ");
}
async function processes(){
 const n=openDialog("后台命令",true);if(!requireHost())return;
 body.append(foot(btn("返回",jobs,"left","btn"),btn("刷新",processes,"refresh","btn"),btn("启动命令",startProcess,"plus","primary")));
 const rows=await api("process.list");if(n!==modalRevision)return;
 if(!rows.length)body.append(node("p","emptyPane","暂无命令记录。"));
 for(const p of rows){
  const b=btn(pathLabel(p.program)+" · "+age(p.created_ms),()=>processDetails(p.id),"term");
  b.append(node("small","end",processSummary(p)));body.append(b);
 }
}
function startProcess(){
 openDialog("启动本机命令");
 const program=field("程序","","text","python"),args=field("参数（每行一个）","","area","-m\nunittest"),timeout=field("超时秒数",300,"number");
 body.append(program,args,timeout,node("small","","每行作为一个独立参数传递，不解析引号。命令离开窗口后继续运行。"),foot(btn("返回",processes,null,"btn"),btn("核对命令",()=>{
  const s={program:program.input.value.trim(),args:args.input.value?args.input.value.split("\n"):[],timeout_secs:Number(timeout.input.value)};
  if(!s.program||!Number.isInteger(s.timeout_secs)||s.timeout_secs<=0||s.timeout_secs>86400)throw Error("请填写程序与有效的时间上限。");
  confirmAction("以本机用户权限执行",state.cfg.workspace+"\n"+pretty(s),"启动",async()=>{
   const p=await api("process.start",s);await processDetails(p.id);
  });
 },null,"primary")));
}
function outputBlock(row,data){
 if(data.error)row.append(node("p","feedback",data.error));
 for(const stream of ["stdout","stderr"]){
  const output=data[stream];if(!output?.bytes)continue;
  const d=node("details","tool");d.open=true;
  d.append(node("summary","",stream+" · "+output.bytes+" B"+(output.truncated?" · 已截取":"")),node("pre","",stripAnsi(output.text)));
  if(output.artifact)d.append(btn("打开完整输出",async()=>{
   const a=(await api("artifact.list")).find(v=>v.sha256===output.artifact);
   if(!a)throw Error("无法读取此输出。");closeDialog();await showArtifact(a);
  },"files","btn"));
  row.append(d);
 }
}
async function processDetails(id){
 const n=openDialog("命令记录",true);
 async function load(){
  if(n!==modalRevision||!dialog.open)return;
  const p=await api("process.status",{id});if(n!==modalRevision)return;
  body.replaceChildren(node("strong","",p.program),node("p","muted",processSummary(p)+" · "+p.id));
  outputBlock(body,p);
  const f=foot(btn("返回列表",processes,"left","btn"));body.append(f);
  if(["queued","running"].includes(p.status)){
   f.append(btn("停止命令",()=>confirmAction("停止命令",p.program+"\n"+id,"确认停止",async()=>{await api("process.cancel",{id});await processDetails(id)}),"square","btn danger"));
   setTimeout(()=>run(load),1250);
  }
 }
 await load();
}
async function verifyChecks(){
 const n=openDialog("项目验证",true);if(!requireHost())return;
 const [items,last]=await Promise.all([api("check.list"),api("check.latest")]);if(n!==modalRevision)return;
 const kinds={build:"构建",lint:"代码检查",test:"测试",typecheck:"类型检查",other:"其他"};
 if(!items.length)body.append(node("p","muted","尚未配置检查命令。请在 CodeAgent 主目录的 checks.json 中引用 integrations.json 内已信任的程序。"));
 const boxes=items.map(v=>{
  const box=check((kinds[v.kind]||v.kind)+" · "+v.name,true);
  body.append(box,node("small","muted",[v.program,...v.args].join(" ")));return box;
 });
 const retry=check("允许标记为可重复的失败检查重试一次",false),fast=check("首次失败后跳过剩余检查",false);
 const actions=foot(btn("返回",jobs,null,"btn"));
 if(items.length){
  body.append(retry,fast);
  actions.append(btn("运行选中项",async ev=>{
   const selected=items.filter((_,i)=>boxes[i].input.checked);
   if(!selected.length)throw Error("请至少选择一项检查。");
   ev.target.closest("button").disabled=true;
   const b=node("p","muted","正在运行 "+selected.length+" 项检查，可在后台命令中查看进度。");body.prepend(b);
   try{
    await api("check.run",{names:selected.map(s=>s.name),retries:retry.input.checked?1:0,fail_fast:fast.input.checked});
    if(n===modalRevision)await verifyChecks();
   }catch(e){if(n===modalRevision){b.remove();for(const elem of actions.children)elem.disabled=false;}throw e;}
  },"bolt","primary"));
 }
 body.append(actions);
 if(last){
  body.append(node("h3","","最近验证 · "+age(last.finished_ms)),node("p","muted",last.passed+" 通过 · "+last.failed+" 失败 · "+last.skipped+" 跳过"));
  for(const r of last.checks){
   const row=node("section","section");row.append(node("strong","",r.name+" · "+processSummary(r)));
   for(const [i,p] of r.attempts.entries()){
    row.append(node("p","muted","第 "+(i+1)+" 次 · "+processSummary(p)));outputBlock(row,p);
   }
   body.append(row);
  }
 }
}
function scopeReview(ticket,previous,accept){
 const scope=ticket.scope,fields=node("section","section"),paths=node("section","section"),steps=node("section","section");
 const n=openDialog("核对修复范围",true);
 fields.append(node("h3","",scope.goal),node("p","muted",scope.workspace),node("p","muted",[scope.model,scope.endpoint].filter(Boolean).join(" · ")));
 fields.append(node("p","",scope.max_tokens.toLocaleString()+" tokens · "+scope.max_tool_calls+" 次工具调用 · 每步 "+scope.timeout_secs+" 秒"+(scope.max_cost_usd?" · "+money(scope.max_cost_usd):"")));
 if(scope.due_utc)fields.append(node("p","muted","计划开始于 "+new Date(scope.due_utc*1000).toLocaleString()));
 paths.append(node("h3","","允许新增或修改的文件"));
 for(const [name,sha] of Object.entries(scope.versions)){
   const line=node("div","row");line.append(icon("files"),node("span","",name),node("small","end",sha?sha.slice(0,12):"新文件"));paths.append(line);
 }
 const repair=scope.steps.at(-1).repair;
 for(const rule of repair.rules){
   const kind={equals:"全文相等",line:"有完整一行",contains:"包含",excludes:"不含"}[rule.kind];
   paths.append(node("small","muted",rule.path+" · "+kind),node("pre","",rule.text));
 }
 if(scope.host_checks){
   paths.append(node("p","feedback","检查会在主机上运行，可能执行项目代码并修改其他文件。请核对命令，确保项目可信。"));
   for(const c of scope.checks)paths.append(node("pre","",pretty(c)));
 }
 steps.append(node("h3","","执行顺序"));
 for(const step of scope.steps)steps.append(node("p","",(step.repair?"修复":"调研")+" · "+step.prompt));
 for(const msg of scope.messages||[])steps.append(node("p","muted","补充 · "+msg));
 const raw=node("details","tool");raw.append(node("summary","","完整范围与文件版本"),node("pre","",pretty(scope)));
 const commit=btn(previous.id?"确认新范围":"确认创建",async ev=>{
    const b=ev.target.closest("button");b.disabled=true;
    try{await accept(ticket.approval_sha256,n);}finally{b.disabled=false;}
 },null,"primary");
 body.append(fields,paths,steps,node("p",scope.approval_required?"muted":"feedback",scope.approval_required?
   "运行时仍需在工作台确认相应操作。若版本、配置或检查发生变化，请重新核对。":"当前配置允许免审批运行。创建后，调度器可在上述范围内自行修改文件并执行所选检查。"),
   node("small","muted","失败后最多修正 "+repair.repair_attempts+" 次。此预览在 "+new Date(ticket.expires_utc*1000).toLocaleTimeString()+" 失效。"),
   raw,foot(btn("返回",previous.back,"left","btn"),commit));
}

async function repairForm(draft={}){
 const n=openDialog("创建修复目标",true);
 const c=state.cfg;
 if(!c.features.patch||!c.features.read||c.tools.execution!=="workspace_write"||c.isolation!=="unisolated"){
   body.append(node("p","muted","修复目标使用版本化编辑和检查点，需要允许修改、读取文件并启用版本化编辑。启用强制进程隔离时，可先创建只读任务。"),
      foot(btn("返回",jobs,null,"btn"),btn("查看设置",settings,"gear","primary")));
   return;
 }
 const goal=field("修复目标",draft.goal||"","area","描述需要完成的修改"),survey=field("前置调研 · 每行一个并行步骤",draft.survey||"","area","可选，例如检查依赖影响"),
   ttl=field("每步时间上限（秒）",draft.ttl||300,"number"),tokens=field("总 token 预算",draft.tokens||64000,"number"),
   calls=field("工具调用上限",draft.calls||16,"number"),price=field("费用上限（美元）",draft.price||"","number","可选"),
   due=field("计划开始时间（本地）",draft.due||"","datetime-local"),until=field("停止时间（本地）",draft.until||"","datetime-local");
 goal.input.rows=2;survey.input.rows=2;
 const intro=node("p","muted","按文件和验收条件执行一次修复。每次保存都会生成检查点，预算用尽或未通过检查时停止。");
 const cols=node("div","fields");cols.append(tokens,calls);
 const extra=node("details","tool"),timing=node("div","fields");timing.append(ttl,price,due,until);
 extra.append(node("summary","","前置调研、时间与费用"),survey,timing,node("small","muted","定时运行需在本项目保持 codeagent job serve 在线。逐次审批的修复步骤需要在工作台手动启动。"));
 body.append(intro,goal,cols);
 const configure=await completionConditions(n,draft.conditions||{repair_attempts:1},true);
 if(!configure||n!==modalRevision)return;
 body.append(extra,foot(btn("返回",jobs,"left","btn"),btn("核对修复范围",async ev=>{
    const values={};for(const [key,f] of Object.entries({goal,survey,ttl,tokens,calls,price,due,until}))values[key]=f.input.value.trim();
    if(!values.goal)throw Error("请填写修复目标。");
    const conditions={max_tool_calls:+values.calls};configure(conditions);
    const files=conditions.require_changes||[],rules=conditions.file_rules||[],checks=conditions.require_checks||[];
    if(!files.length)throw Error("请指定要修改的文件。");
    if(!checks.length&&files.some(p=>!rules.some(r=>r.path===p)))throw Error("请为每个文件添加文本条件，或选择可运行的检查。");
    if(![values.tokens,values.calls,values.ttl].every(v=>Number.isSafeInteger(+v)&&+v>0)||+values.ttl>3600||+values.calls>2048)throw Error("请填写正整数预算，每步最长 3600 秒，工具调用最多 2048 次。");
    const steps=values.survey.split("\n").map(s=>s.trim()).filter(Boolean).map((prompt,i)=>({name:"read-"+(i+1),prompt}));
    if(steps.length>63)throw Error("请减少前置调研步骤。");
    const needs=steps.map(s=>s.name);
    steps.push({name:"repair",prompt:values.goal,needs,repair:{files,rules,checks,repair_attempts:conditions.repair_attempts||0}});
    const plan={goal:values.goal,steps,max_runs:steps.length+1,timeout_secs:+values.ttl,parallelism:Math.min(4,Math.max(1,needs.length)),
       max_tokens:+values.tokens,max_tool_calls:+values.calls,notify:"all"};
    if(values.price)plan.max_cost_usd=+values.price;
    if(values.until)plan.stop_after_utc=Math.floor(new Date(values.until).getTime()/1000);
    const req={plan,due_utc:values.due?Math.floor(new Date(values.due).getTime()/1000):0};
    const b=ev.target.closest("button");b.disabled=true;
    try{
      const v=await api("job.preview",req);if(n!==modalRevision)return;
      scopeReview(v.repair,{back:()=>repairForm({...values,conditions})},async(approve,rev)=>{
         const r=await api("job.create",{...req,approve});if(rev===modalRevision)await jobDetails(r.id);
      });
    }finally{b.disabled=false;}
 },null,"primary")));
}

function newJob(){
 openDialog("创建只读任务");
 const prompt=field("每行一个步骤","","area","查找受影响的模块\n列出建议测试用例"),
 max=field("最多执行步骤数",8,"number"),ttl=field("每步时间上限（秒）",120,"number"),
 due=field("首次运行时间（本地）","","datetime-local"),interval=field("重复间隔（分钟）","","number","不重复");
 const kind=select("执行顺序",{chain:"按顺序依赖",parallel:"独立并行",merge:"并行后由最后一步汇总"},"chain"),
 parallel=field("最多并行步骤（1–4）",2,"number"),goal=field("共同目标"),expect=field("最后一步必须包含的文本"),stop=field("停止时间（本地）","","datetime-local"),
 tokens=field("总 token 预算","","number"),cost=field("费用上限（美元）","","number"),calls=field("工具调用上限","","number");
 const fields=node("div","fields");fields.append(kind,parallel,max,ttl,due,interval);
 const options=node("details","tool"),more=node("div","fields");more.append(tokens,cost,calls,stop);
 options.append(node("summary","","目标、验收条件与预算"),goal,expect,more);
 const calendar=node("details","tool"),calendarGrid=node("div","fields");
 const zone=field("IANA 时区",Intl.DateTimeFormat().resolvedOptions().timeZone||"UTC");
 const localAt=field("当地时间","","time");
 const days=select("星期",{"all":"每天","week":"工作日（周一至周五）","weekend":"周末","custom":"自选"},"all");
 const customDays=field("星期编号 · 周一为 1","","text","1,3,5");
 const notify=select("应用内通知",{off:"关闭",failures:"仅异常",all:"完成和异常"},"failures");
 const hint=node("small","muted","指定当地时间后按时区重复。夏令时缺失时刻跳过，重复时刻只执行一次。首次运行时间作为起始下限。");
 const sample=node("p","muted","");
 const preview=btn("预览时间",async()=>{
   const v=await api("job.preview",build());
   sample.textContent=v.timezone+" · "+(v.slots.map(o=>o.local.replace("T"," ")).join("，")||"预算或期限内没有完整周期");
 },null,"btn");
 const refresh=()=>{
   customDays.hidden=days.input.value!=="custom";
   const clock=!!localAt.input.value;
   interval.input.disabled=clock;days.input.disabled=!clock;zone.input.disabled=!clock;
   if(clock)interval.input.value="";
   sample.textContent="";
 };
 days.input.onchange=refresh;localAt.input.oninput=refresh;refresh();
 calendarGrid.append(localAt,zone,days,customDays,notify);
 calendar.append(node("summary","","按当地时间重复与通知"),calendarGrid,hint,foot(preview),sample);
 const build=()=>{

  const steps=prompt.input.value.split("\n").map(t=>t.trim()).filter(Boolean).map((t,i)=>({name:"step-"+(i+1),prompt:t,needs:kind.input.value==="chain"&&i?["step-"+i]:[]}));
  if(!steps.length||+max.input.value<steps.length)throw Error("请检查步骤内容和执行上限。");
  if(kind.input.value==="merge")steps.at(-1).needs=steps.slice(0,-1).map(s=>s.name);
  if(expect.input.value.trim())steps.at(-1).expect=expect.input.value.trim();
  const plan={steps,goal:goal.input.value,max_runs:Number(max.input.value),timeout_secs:Number(ttl.input.value),
    parallelism:kind.input.value==="chain"?1:Number(parallel.input.value),timezone:Intl.DateTimeFormat().resolvedOptions().timeZone};
  if(stop.input.value)plan.stop_after_utc=Math.floor(new Date(stop.input.value).getTime()/1000);
  for(const [key,f] of [["max_tokens",tokens],["max_cost_usd",cost],["max_tool_calls",calls]]){
    if(f.input.value)plan[key]=Number(f.input.value);
  }
  if(interval.input.value)plan.repeat_secs=Number(interval.input.value)*60;
  plan.notify=notify.input.value;
  if(localAt.input.value){
     const weekdays=days.input.value==="custom"?[...new Set(customDays.input.value.split(/[,，\s]+/).filter(Boolean).map(Number))]:({week:[1,2,3,4,5],weekend:[6,7],all:[]})[days.input.value];
     if(days.input.value==="custom"&&(!weekdays.length||weekdays.some(d=>!Number.isInteger(d)||d<1||d>7)))throw Error("请输入 1 到 7 之间的星期编号。");
     plan.timezone=zone.input.value.trim();plan.calendar={at:localAt.input.value,weekdays};
  }
  return {plan,due_utc:due.input.value?Math.floor(new Date(due.input.value).getTime()/1000):0};
 };
 body.append(prompt,fields,calendar,options,foot(btn("返回",jobs,null,"btn"),btn("创建",async()=>{
  const created=await api("job.create",build());await jobDetails(created.id);
 },null,"primary")));
}
async function jobDetails(id){
 const before=modalRevision;
 const j=await api("job.status",{id});if(before!==modalRevision)return;
 const n=openDialog("任务详情",true);
 const manage=async(a,text)=>{await api("job."+a,{id,text});return jobDetails(id);};
 const now=Math.floor(Date.now()/1000),running=j.worker_active||j.worker?.status==="running";
 const repair=j.plan.steps.find(s=>s.repair)?.repair;
 const phase=j.cancelled?"已取消":j.paused?"已暂停":running?"运行中":j.last_status==="blocked"?"已阻塞":j.config_changed?"需要授权":j.last_status==="expired"?"已过期":statuses[j.last_status]||"就绪";
 body.append(node("p","muted",j.id),node("p","",j.attempts+" / "+j.plan.max_runs+" 步 · "+(j.due_utc>now?new Date(j.due_utc*1000).toLocaleString():"已到期")+" · "+phase));
 if(j.plan.calendar)body.append(node("p","muted",j.plan.timezone+" · "+j.plan.calendar.at+" · "+(j.plan.calendar.weekdays.length?"周 "+j.plan.calendar.weekdays.join("、"):"每天")));
 if(j.plan.goal)body.append(node("h3","",j.plan.goal));
 body.append(node("small","muted","并发 "+j.plan.parallelism+" · "+j.usage.tokens+" tokens"+(j.usage.unknown_tokens?"（含未知用量）":"")+" · "+j.usage.tools+" 次工具调用 · "+money(j.usage.unknown_cost?null:j.usage.usd)));
 if(repair){
   if(j.config_changed&&!running&&!j.cancelled&&Object.values(j.states).includes("pending")&&!Object.values(j.states).some(v=>["running","unknown"].includes(v))){
      body.append(node("p","feedback","旧授权已失效。请核对文件版本、配置和检查。"),btn("重新核对范围",async()=>{
        const ticket=await api("job.scope",{id});if(n!==modalRevision)return;
        scopeReview(ticket,{id,back:()=>jobDetails(id)},async(approve,rev)=>{
          await api("job.authorize",{id,approve});if(rev===modalRevision)await jobDetails(id);
        });
      },"shield","btn"));
   }
   if(j.live_id&&running){
      body.append(foot(btn("查看执行与审批",async()=>{
         const run=(await api("run.list")).find(r=>r.id===j.live_id);
         if(!run)throw Error("当前运行已结束，请刷新。");
         closeDialog();await switchRun(run);
      },"scan","primary")));
   }else if(!running&&j.grant?.approval_required&&Object.values(j.states).includes("pending")){
      body.append(node("p","muted","修复时需要逐次确认。开始执行后，请打开运行会话查看差异并审批。"));
   }
 }
 if(!repair&&j.config_changed&&!running)body.append(btn("核对当前配置并授权",()=>confirmAction("重新授权只读任务",pretty({model:state.cfg.provider.model,url:state.cfg.provider.base_url,roles:state.cfg.roles,tools:state.cfg.tools}),"授权",()=>manage("authorize")),"shield","btn"));
 if(j.worker?.error)body.append(node("div","feedback",j.worker.error));
 if(running&&j.paused)body.append(node("p","muted","当前步骤结束后暂停。若需要立即中断，请取消任务。"));
 for(const step of j.plan.steps){
   const row=node("section","section"),s=j.states[step.name];
   row.append(node("strong","",step.name+" · "+(statuses[s]||s)),node("p","",step.prompt));
   if(step.needs.length)row.append(node("small","muted","依赖 "+step.needs.join("、")));
   if(step.expect)row.append(node("p","muted","验收文本 · "+step.expect));
   const last=j.history.findLast(e=>e.step===step.name&&e.action==="result");
   if(step.repair){
      row.append(node("p","muted","指定文件 · "+step.repair.files.join("、")+" · "+step.repair.rules.length+" 项文本条件 · "+step.repair.checks.length+" 项检查"));
      if(last?.verification){
         const a=last.verification;
         row.append(node("p",a.status==="passed"?"muted":"feedback",(a.status==="passed"?"验收通过":a.status==="missing_changes"?"缺少实质性改动":a.status==="text_mismatch"?"文本条件未通过":"检查未通过")+" · 第 "+a.attempt+" 次"));
         const record=node("details","tool");record.append(node("summary","","查看验收记录"),node("pre","",pretty(a)));row.append(record);
      }
      for(const key of last?.checkpoints||[])row.append(btn("检查点 "+key.slice(0,8),()=>{closeDialog();return checkpoint(key)},"diff","btn"));
   }
   if(last?.error)row.append(node("p","feedback",last.error));
   if(last?.thread_id)row.append(btn("查看步骤会话",()=>{closeDialog();return openSession(last.thread_id)},"message","btn"));
   if(j.reports[step.name])row.append(node("pre","",j.reports[step.name]));
   if(s==="failed"&&!j.cancelled&&j.attempts<j.plan.max_runs)row.append(btn("重新排队",()=>manage("retry",step.name),"refresh","btn"));
   if(s==="unknown"||s==="running"&&!running)row.append(btn("核实结果",()=>confirmAction("核实结果",step.prompt+"\n确认本次操作仍未完成后，可将它标记为失败。","标记失败",()=>manage("reconcile",step.name)),"scan","btn"));
   body.append(row);
 }
 const text=field("补充给后续步骤的消息");
 const canMessage=!j.cancelled&&!j.live_id&&Object.values(j.states).includes("pending");
 if(canMessage)body.append(text);
 for(const msg of j.messages)body.append(node("p","muted","已发送 · "+msg));
 const actions=foot(btn("列表",jobs,"left","btn"));
 if(canMessage)actions.append(btn("发送消息",()=>manage("message",text.input.value),null,"btn"));
 if(!j.cancelled&&(running||Object.values(j.states).includes("pending")))actions.append(btn(j.paused?"恢复":"暂停",()=>manage(j.paused?"resume":"pause"),null,"btn"));
 if(!j.cancelled&&(running||Object.values(j.states).includes("pending")))actions.append(btn("取消任务",()=>confirmAction("取消任务","已记录的报告会保留，取消后不可恢复。","确认取消",()=>manage("cancel")),"square","btn danger"));
 if(!running&&!j.config_changed&&!j.cancelled&&!j.paused&&j.due_utc<=now&&j.plan.steps.some(step=>j.states[step.name]==="pending"&&step.needs.every(k=>j.states[k]==="done"))&&!["expired","budget_exceeded","unknown"].includes(j.last_status))actions.append(btn("开始执行",()=>manage("run"),"bolt","primary"));
 else actions.append(btn("刷新",()=>jobDetails(id),"refresh","btn"));
 body.append(actions);
 if(running)setTimeout(()=>{if(dialog.open&&modalRevision===n&&!text.input.value&&document.activeElement!==text.input)run(jobDetails,id)},j.live_id?2300:850);
}
function stripAnsi(s){
 return s.replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/g,"").replace(/\x1b\[[0-?]*[ -/]*[@-~]/g,"").replace(/[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/g,"");
}
function dimensions(){
 return {cols:Math.max(16,Math.min(550,Math.floor($("#terminalText").clientWidth/8))),rows:Math.max(3,Math.min(300,Math.floor($("#terminalText").clientHeight/21)))};
}
function resizeTerminal(){if(state.terminal&&!state.terminal.finished&&!$("#terminal").hidden)run(api,"terminal.resize",{id:state.terminal.id,...dimensions()});}
function useTerminal(t){
 state.terminal=t;state.termSeq=0;$("#terminalText").textContent="";clearTimeout(termTimer);run(readTerminal,t.id);
}
async function readTerminal(id){
 const page=await api("terminal.events",{id,after:state.termSeq});
 if(id!==state.terminal?.id)return;
 state.termSeq=page.cursor;state.terminal=page;
 const pre=$("#terminalText");
 if(page.output){pre.textContent=(pre.textContent+(page.truncated?"\n… 早期输出已移出窗口 …\n":"")+stripAnsi(page.output)).slice(-260000);pre.scrollTop=pre.scrollHeight;}
 $("#terminalLabel").textContent=page.program+" · "+(page.finished?(page.error||"已退出 "+page.exit):"运行中");
 $("#terminalLine input").disabled=page.finished;
 if(page.artifact)$("#terminalLabel").title="完整输出 · codeagent artifact get "+page.artifact;
 if(!page.finished&&!$("#terminal").hidden)termTimer=setTimeout(()=>run(readTerminal,id),320);
}
async function terminalNew(){
 if(!state.cfg.host_exec){$("#terminalText").textContent="此项目未允许主机命令。请在设置中核对执行权限和隔离环境。";$("#terminalLine input").disabled=true;return}
 const all=await api("terminal.list");const n=openDialog("本机终端");
 for(const t of all)body.append(btn(t.program+" · "+t.id.slice(0,8)+(t.finished?"（已退出）":""),()=>{closeDialog();useTerminal(t)},"term"));
 body.append(node("p","muted","终端会以当前用户权限在 "+state.cfg.workspace+" 中运行，关闭终端面板不会停止进程。"));
 body.append(foot(btn("取消",closeDialog,null,"btn"),btn("启动终端",async()=>{
   const t=await api("terminal.start",dimensions());if(n!==modalRevision)return;closeDialog();useTerminal(t);$("#terminalLine input").disabled=false;$("#terminalLine input").focus();
 },"term","primary")));
}
async function terminal(){
 const box=$("#terminal");box.hidden=!box.hidden;clearTimeout(termTimer);
 $('[data-act="terminal"]').classList.toggle("active",!box.hidden);
 if(!box.hidden){if(state.terminal){resizeTerminal();await readTerminal(state.terminal.id);}else await terminalNew();}
}
$("#terminalLine").onsubmit=e=>{
 e.preventDefault();const input=$("#terminalLine input");
 if(!state.terminal||state.terminal.finished)return;
 const text=input.value;input.value="";run(api,"terminal.input",{id:state.terminal.id,text:text+"\r"});
};
$("#terminalLine input").onkeydown=e=>{
 if(e.ctrlKey&&e.key==="c"&&state.terminal&&!window.getSelection()?.toString()){e.preventDefault();run(api,"terminal.input",{id:state.terminal.id,text:"\x03"});}
};
function commands(){
 return [["/review",()=>reviewRange(),"scan","选择 Git 审查范围"],["/pr",()=>pullForm(),"git","准备 GitHub 或 Gitea 合并请求"],["/context",showContext,"layers","查看上下文和压缩记录"],["/audit",auditPanel,"shield","团队策略与审计"],["/goal",()=>repairForm(),"bolt","创建修复目标"],["/jobs",jobs,"timer","自动化任务"],["/brief",showPlan,"list","查看会话计划"],["/plan",()=>updateMode("plan"),"list","只读计划"],["/review-mode",()=>updateMode("review"),"scan","审查"],["/work",()=>updateMode("work"),"robot","执行"],["/compact",()=>submit(true),"layers","压缩会话"],["/fork",forkSession,"branch","分叉"],["/memory",memory,"brain","项目记忆"],["/skills",library,"boxes","技能"],["/find",()=>localInference(),"search","语义查找"],["/voice",()=>localInference("speech"),"pen","语音转写"],["/flow",workflows,"list","项目工作流"],["/ssh",()=>transfers("ssh"),"term","SSH 远程运行"],["/media",()=>transfers("media"),"image","文档与媒体"],["/browser",browserPlans,"scan","浏览器验证"],["/diff",showDiff,"diff","变更"],["/patch",patchEditor,"pen","应用补丁"],["/terminal",terminal,"term","终端"],["/new",newChat,"pen","新建对话"]];
}
async function commandMenu(){
 const n=openDialog("快捷命令");if(n!==modalRevision)return;
 for(const [name,fn,ic,desc] of commands()){
   const b=btn(name,()=>{closeDialog();promptBox.value=promptBox.value.replace(/\/$/,"");updateSend();return fn();},ic);
   b.append(node("small","end",desc));body.append(b);
 }
 libraryCache=await api("skills");if(n!==modalRevision)return;
 if(libraryCache.length)body.append(node("h3","","技能与模板"));
 for(const x of libraryCache.filter(x=>x.activation.user_invocable)){
   const b=btn("/"+x.name,()=>{promptBox.value=promptBox.value.replace(/\/$/,"");attach(x);updateSend();},"boxes");
   b.title=x.description;if(x.activation.argument_hint)b.append(node("small","end",x.activation.argument_hint));body.append(b);
 }
}
const actions={
 rail:toggleRail,new:newChat,search:searchSessions,settings,library,memory,jobs,terminal,
 "terminal-new":terminalNew,"terminal-stop":()=>state.terminal&&!state.terminal.finished?api("terminal.stop",{id:state.terminal.id}):null,
 archive:async()=>{state.archived=!state.archived;state.historyLimit=100;$(".historyHead span").textContent=state.archived?"已归档":"会话";const b=$('[data-act="archive"]');b.classList.toggle("active",state.archived);b.title=state.archived?"查看当前会话":"查看已归档会话";await refreshHistory();},
 collapse:()=>{$("#history").hidden=!$("#history").hidden;$("#expander").classList.toggle("closed",$("#history").hidden);},
 session:sessionMenu,limits,git:gitInfo,send:()=>submit(),stop,enqueue,
 files:()=>state.panel==="files"?closePane():showFiles(),diff:()=>state.panel==="diff"?closePane():showDiff(),
 "close-pane":closePane,"dialog-close":closeDialog,
 mode:()=>menu($("#mode"),Object.entries(modes).map(([key,[name,ic]])=>[name,()=>updateMode(key),ic,state.mode===key?"当前":key==="work"?"按配置权限":"只读"])),
 attach:()=>menu($('[data-act="attach"]'),[["项目文件与图片",showFiles,"files","@"],["语义查找",()=>localInference(),"search"],["语音转写",()=>localInference("speech"),"pen"],["输出文件",artifacts,"archive"],["引用技能",library,"boxes"],["快捷命令",commandMenu,"bolt","/"]]),
 overview:()=>fill("请梳理这个项目的目录结构和主要入口，说明如何运行与测试，并标注关键文件。","plan"),
 "suggest-review":()=>fill("审查工作区变更，列出有证据的问题、文件位置和验证步骤。","review"),
 tests:()=>fill("检查最近的变更，找出缺失的边界测试，补充测试并运行验证。","work")
};
document.addEventListener("click",ev=>{
 const b=ev.target.closest("[data-act]");if(b&&!b.disabled&&actions[b.dataset.act])run(actions[b.dataset.act]);
});
promptBox.addEventListener("compositionstart",()=>composing=true);
promptBox.addEventListener("compositionend",()=>{composing=false;updateSend();});
promptBox.addEventListener("input",e=>{
 inputRevision++;
 updateSend();if(composing||e.isComposing||active(state.run))return;
 if(e.data==="@"&&/(^|\s)@$/.test(promptBox.value)){
   promptBox.value=promptBox.value.slice(0,-1);updateSend();run(showFiles);
 }else if(e.data==="/"&&promptBox.value==="/"){commandMenu();}
});
promptBox.addEventListener("keydown",ev=>{
 if(ev.key==="Enter"&&!ev.shiftKey&&!ev.isComposing&&!composing&&ev.keyCode!==229&&(!mobile()||ev.ctrlKey||ev.metaKey)){
   ev.preventDefault();if(!$("#send").disabled)run(submit);
 }
});
document.addEventListener("keydown",ev=>{
 if($("#app").inert)return;
 if(ev.key==="Escape"){
   if(!popup.hidden){ev.preventDefault();hidePopup();}
   else if(!dialog.open){closeRail();closePane();}
 }
 if(!popup.hidden&&["ArrowDown","ArrowUp"].includes(ev.key)){ev.preventDefault();const list=$$("#popup button");list[(list.indexOf(document.activeElement)+(ev.key==="ArrowDown"?1:-1)+list.length)%list.length]?.focus();}
 if(dialog.open||ev.isComposing)return;
 if(ev.ctrlKey||ev.metaKey){
  if(ev.key.toLowerCase()==="k"){ev.preventDefault();run(searchSessions);}
  if(ev.key.toLowerCase()==="n"){ev.preventDefault();newChat();}
  if(ev.key==="`"){ev.preventDefault();run(terminal);}
 }
});
async function boot(){
 if(pref("collapsed")==="true")$("#app").classList.add("collapsed");
 await config();await refreshHistory();
 const saved=await drafts.load();
 if(saved){
   state.drafts=new Map(saved.entries);
   state.limits=selectedKeys(saved.limits,shared);
 }
 let last,submitted;
 try{submitted=JSON.parse(sessionStorage.getItem("ca.submitting")||"null");}
 catch{sessionStorage.removeItem("ca.submitting");}
 try {last=JSON.parse(sessionStorage.getItem("ca.active")||"null");}
 catch {sessionStorage.removeItem("ca.active");}
 if(submitted?.id){
   const accepted=state.runs.find(r=>r.id===submitted.id);
   if(accepted){
     const before=state.drafts.get(submitted.origin);
     if(before&&!submitted.compact&&before.text.trim()===accepted.prompt){
       state.drafts.delete(submitted.origin);
       if(!submitted.work&&Object.keys(before.task).length){
         state.drafts.set(accepted.thread_id||"run:"+accepted.id,{...before,text:"",files:[],fork:false,forkAfter:null});
       }
     }
     if(before&&!submitted.compact&&accepted.thread_id&&before.text.trim()!==accepted.prompt&&!state.drafts.has(accepted.thread_id)){
       state.drafts.delete(submitted.origin);
       state.drafts.set(accepted.thread_id,{...before,files:[],task:submitted.work?{}:before.task,fork:false,forkAfter:null});
     }
     last={run:accepted.id,thread:accepted.thread_id};
     sessionStorage.setItem("ca.active",JSON.stringify(last));
     sessionStorage.removeItem("ca.submitting");
   }else{
     inform("上次发送还没有确认。请检查运行记录再决定是否重发。");
   }
 }
 if(!submitted?.id&&state.cfg.desktop_owner&&(nativeLink.run||nativeLink.thread)){
   last=nativeLink;
   sessionStorage.setItem("ca.active",JSON.stringify(last));
 }
 const existing=state.runs.find(r=>r.id===last?.run);
 if(existing?.next_run)await follow(existing.next_run,revision);else if(active(existing)||existing&&!existing.thread_id)await switchRun(existing);else if(existing?.thread_id)await openSession(existing.thread_id);else if(last?.thread){try{await openSession(last.thread)}catch(e){newChat();inform(errMsg(e));}}
 if(existing?.next_run||(!state.run&&!state.sel))restoreDraft();
 restoring=false;drafts.enable();flushDraft(true);
 $("#startup").hidden=true;
 promptBox.disabled=false;
 $("#app").inert=false;
 $("#app").setAttribute("aria-busy","false");
 if(!mobile()&&!dialog.open)promptBox.focus();
 api("job.list").then(j=>$("#jobCount").textContent=j.length||"").catch(()=>{});
 setInterval(async()=>{
  if(document.hidden)return;
  try{const runs=await api("run.list");
   const key=a=>a.map(r=>r.id+r.status+(r.thread_id||"")+(r.queue_length||0)).join("/");
   if(key(runs)!==key(state.runs))await refreshHistory();
  }catch{}
 },3500);
}
async function startWorkbench(){
 const bar=$("#startup");
 bar.classList.remove("error");
 bar.replaceChildren(node("span","","正在打开工作区…"));
 try{await boot();}catch(e){
   bar.classList.add("error");
   bar.replaceChildren(node("span","",errMsg(e)==="Failed to fetch"?"暂时无法连接工作台，请确认本机服务仍在运行。":errMsg(e)),
    btn("重试",startWorkbench,null,"btn"));
 }
}
startWorkbench();
