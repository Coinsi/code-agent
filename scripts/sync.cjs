// Browser acceptance of the actual executable. The URL arrives via stdin, never test logs.
const path = require("path");
const fs = require("fs");
const os = require("os");
const cp = require("child_process");
const assert = require("assert").strict;
const {chromium} = (() => {
  try {return require("playwright");}catch {
    return require(path.join(os.homedir(),".cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright"));
  }
})();
const [dir,executablePath]=process.argv.slice(2);
const root=fs.readFileSync(0,"utf8").trim();
const project=path.join(dir,"project");
const text=()=>fs.readFileSync(path.join(project,"calc.py"),"utf8");
const original=text();
const pageErrors=[];
(async()=>{
 const browser=await chromium.launch({headless:true,executablePath,args:["--disable-background-networking","--no-first-run"]});
 const context=await browser.newContext({viewport:{width:1440,height:900},colorScheme:"light",deviceScaleFactor:1,locale:"zh-CN"});
 const page=await context.newPage();
 page.setDefaultTimeout(40000);
 const output=name=>path.join(dir,name);
 const shot=async name=>{
   await page.waitForTimeout(210);
   await page.screenshot({path:output(name+".png"),animations:"disabled"});
   const layout=await page.evaluate(()=>({width:document.documentElement.clientWidth,scrollWidth:document.documentElement.scrollWidth,form:document.querySelector("#composer").getBoundingClientRect().toJSON()}));
   assert.equal(layout.width,layout.scrollWidth);
   console.log("SCREEN",name,JSON.stringify(layout));
 };
 const act=name=>page.locator('[data-act="'+name+'"]').first().click();
 const click=(title,parent=page)=>parent.getByRole("button",{name:title,exact:true}).or(parent.getByRole("menuitem",{name:title,exact:true})).first().click();
 const visible=text=>page.getByText(text,{exact:false}).first().waitFor({state:"visible"});
 const dlg=page.locator("dialog");
 page.on("pageerror",e=>pageErrors.push(e.message));
 page.on("console",m=>{if(m.type()==="error")pageErrors.push(m.text().replaceAll(root,"[local]"));});
 // Hold the first list request until the receipt button has been exercised.
 // A real Git read can take longer than the user's next click.
 let releaseList,startedList;
 const waitingForList=new Promise(resolve=>{startedList=resolve;});
 const listGate=new Promise(resolve=>{releaseList=resolve;});
 const reads=[];
 await context.route("**/*",async route=>{
   const u=new URL(route.request().url());
   if(u.origin!==new URL(root).origin){pageErrors.push("unexpected network origin "+u.hostname);return route.abort();}
   const request=route.request();
   if(u.pathname==="/api"&&request.method()==="POST"){
     const payload=request.postDataJSON();
     if(payload?.method==="worktree"&&["receipts","list"].includes(payload.params.action)){
       reads.push(payload.params.action);
       if(reads.length===2&&payload.params.action==="list"){
         startedList();await listGate;
       }
       // A different checkout client can still own the lease after this
       // tab finishes loading. Only the explicit reload may retry this read.
       if(reads.length===3&&payload.params.action==="receipts"){
         return route.fulfill({status:422,json:{error:"workspace_busy: another operation owns this workspace resource"}});
       }
     }
   }
   return route.continue();
 });
 try{
  await page.goto(root);
  await act("git");await click("工作树");
  await visible("上次写入结果尚未确认");
  assert.equal(await dlg.getByRole("button",{name:"创建本地工作树"}).count(),0);
  const receiptButton=dlg.getByRole("button",{name:"工作树操作记录",exact:true});
  try{
    await Promise.race([waitingForList,page.waitForTimeout(8000).then(()=>{throw Error("Missing worktree list request")})]);
    assert(await receiptButton.isDisabled(),"receipt lookup must wait for the worktree list to release its lease");
    await receiptButton.evaluate(b=>b.click());
    assert.deepEqual(reads,["receipts","list"]);
    assert.equal(await page.locator("#dialogTitle").textContent(),"独立工作树");
  }finally{releaseList();}
  await click("工作树操作记录",dlg);
  await dlg.getByRole("alert").filter({hasText:"工作区正在使用中"}).waitFor();
  assert.deepEqual(reads,["receipts","list","receipts"]);
  assert.equal(pageErrors.length,1);assert.match(pageErrors.pop(),/422/);
  await click("重新加载",dlg);await visible("结果待核对");
  assert.deepEqual(reads,["receipts","list","receipts","receipts"]);
  console.log("PASS receipt lookup waits for a pending list without replaying a write");
  await page.setViewportSize({width:390,height:844});
  await shot("receipt-mobile");
  assert(await dlg.locator("#dialogBody").evaluate(x=>x.scrollWidth<=x.clientWidth+1));
  await click("已生效",dlg);await click("确认记录",dlg);
  await visible("已核对 · 生效");await click("全部工作树",dlg);
  await page.setViewportSize({width:1440,height:900});
  const file="结算 说明.txt";
  const dest=JSON.parse(fs.readFileSync(output("target.json"),"utf8")).path;
  const current=()=>fs.readFileSync(path.join(project,file),"utf8").replace(/\r\n/g,"\n");
  const final="订单结算\n保留发票和优惠\n";
  await dlg.getByText("codeagent/summary",{exact:true}).click();
  await click("预览同步",dlg);
  await visible("需要解决 1 个冲突");await shot("plan");
  await click("同步到工作树",dlg);await click("确认同步",dlg);
  await click(file,dlg);
  const editor=dlg.getByLabel("合并结果",{exact:true});
  const save=dlg.getByRole("button",{name:"保存合并结果"});
  await editor.waitFor();
  assert(await save.isDisabled());await shot("conflict");
  await click("采用主目录版本",dlg);assert.equal(await editor.inputValue(),"订单结算\n保留发票\n");
  await click("采用工作树版本",dlg);assert.equal(await editor.inputValue(),"订单结算\n保留优惠\n");
  await click("恢复原稿",dlg);assert(await save.isDisabled());
  await editor.fill(final);fs.writeFileSync(dest,"手工修改\n");
  const [denied]=await Promise.all([page.waitForResponse(r=>r.url()===new URL("/api",root).href&&r.request().postDataJSON()?.method==="worktree"),save.click()]);
  assert.equal(denied.status(),422);assert.match((await denied.json()).error,/worktree_changed/);
  await dlg.getByRole("alert").filter({hasText:"冲突文件已更改"}).waitFor();
  assert.equal(pageErrors.length,1);assert.match(pageErrors.pop(),/422/);
  assert.equal(await editor.inputValue(),final);assert.equal(fs.readFileSync(dest,"utf8"),"手工修改\n");
  await click("对照最新文件",dlg);
  await dlg.getByText("手工修改",{exact:false}).first().waitFor();
  assert.equal(await editor.inputValue(),final);
  await shot("recovered");
  await dlg.locator(".ancestor[open] summary").click();
  await page.setViewportSize({width:390,height:844});
  await shot("resolve-phone");assert(await dlg.locator("#dialogBody").evaluate(x=>x.scrollWidth<=x.clientWidth+1));
  await save.click();await visible("已保存到工作树");
  assert.equal(current(),"订单结算\n保留发票\n");
  assert.equal(fs.readFileSync(dest,"utf8").replace(/\r\n/g,"\n"),final);
  await click("暂存此文件",dlg);await click("确认暂存",dlg);
  await dlg.getByLabel("提交说明").fill("人工合并结算说明");
  await click("提交已暂存变更",dlg);await click("确认提交",dlg);
  await dlg.getByLabel("验证程序").fill("sanity");await click("验证分支",dlg);await click("确认验证",dlg);
  await visible("当前提交已通过验证");await shot("verified-phone");
  await click("快进合并",dlg);await click("确认合并",dlg);
  await visible("已合并并通过验证");
  assert.equal(current(),final);
  assert.deepEqual(pageErrors,[]);
  const closed=await context.request.post(new URL("/api",root).href,{
   headers:{Authorization:"Bearer "+new URL(root).hash.slice(1)},data:{version:1,method:"shutdown",params:{}}});
  assert(closed.ok());
 }catch(e){
  await page.screenshot({path:output("failed.png")}).catch(()=>{});
  console.error("PAGE ERRORS",pageErrors);console.error((await page.locator("body").innerText()).slice(-1700));
  throw e;
 }finally{await browser.close();}
})().catch(e=>{console.error(String(e).replaceAll(root,"[local]"));process.exitCode=1;});
async function clickWait(page,name){await page.getByRole("button",{name,exact:true}).first().waitFor({state:"visible"});}
