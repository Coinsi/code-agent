// Browser acceptance of the actual executable. The URL arrives via stdin, never test logs.
const path = require("path");
const fs = require("fs");
const os = require("os");
const assert = require("assert").strict;
const {chromium} = (() => {
  try {return require("playwright");}catch {
    return require(path.join(os.homedir(),".cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright"));
  }
})();
const [dir,executablePath]=process.argv.slice(2);
const root=fs.readFileSync(0,"utf8").trim();

(async()=>{
 const browser=await chromium.launch({headless:true,executablePath,args:["--disable-background-networking","--no-first-run"]});
 try{
 const context=await browser.newContext({viewport:{width:1440,height:920},locale:"zh-CN"});
 const page=await context.newPage();
 const errors=[],calls=[];
 let pauseFirst=true,ready,release,pauseRefresh=false,accepted,drop;
 const beforeReload=new Promise(resolve=>{accepted=resolve});
 const afterReload=new Promise(resolve=>{drop=resolve});
 const started=new Promise(resolve=>{ready=resolve});
 const proceed=new Promise(resolve=>{release=resolve});
 page.on("pageerror",e=>errors.push(e.message));
 await page.route("**/*",route=>{
    const r=route.request(),u=new URL(r.url());
    if(u.origin!==new URL(root).origin){errors.push(u.origin);return route.abort();}
    if(r.method()==="POST")calls.push(r.postDataJSON().method);
    if(pauseRefresh&&r.method()==="POST"&&r.postDataJSON().method==="run.start"){
       pauseRefresh=false;
       return route.fetch().then(async response=>{
         assert.equal(response.status(),200);
         accepted();await afterReload;
         await route.abort("aborted").catch(()=>{});
       });
    }
    if(pauseFirst&&r.method()==="POST"&&r.postDataJSON().method==="run.start"){
       pauseFirst=false;
       return route.fetch().then(async response=>{
          ready();await proceed;return route.fulfill({response});
       });
    }
    return route.continue();
 });
 page.setDefaultTimeout(30000);
 const dialog=page.locator("dialog");
 const button=name=>dialog.getByRole("button",{name,exact:true});
 await page.goto(root);
 await page.waitForLoadState("networkidle");
 const act=key=>page.locator('[data-act="'+key+'"]').first().click();
 const shot=async name=>{
    await page.waitForTimeout(190);
    await page.screenshot({path:path.join(dir,name+".png"),animations:"disabled"});
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=document.documentElement.clientWidth));
 };

 const prompt=page.locator("#prompt"),stop=page.locator("#stop"),bar=page.locator("#nextTurns"),feed=page.locator("#messages");
 const fromHistory=page.locator("#history");
 const held="保留给下一轮的提醒，不要改文件";
 const add=async text=>{
   await prompt.fill(text);
   await page.getByRole("button",{name:"排到下一轮"}).click();
   await page.waitForFunction(()=>document.querySelector("#prompt").value==="");
 };
 const say=async text=>{
   await stop.waitFor({state:"hidden"});
   await prompt.fill(text);
   await page.getByRole("button",{name:"发送",exact:true}).click();
 };
 const verifyWidth=async()=>assert.ok(await page.locator("#controls").evaluate(el=>el.scrollWidth<=el.clientWidth+1));
 const view=n=>bar.getByText(new RegExp(n)).waitFor();
 try{
   await say("核对结算函数中空列表的返回值");
   await started;
   const late="发送还在等待确认时输入的下一条";
   await prompt.fill(late);release();
   await stop.waitFor({state:"visible"});
   assert.equal(await prompt.inputValue(),late);
   await add("先根据现有代码写一份测试清单");
   await add("这一条撤回，不要执行");
   await add("补充边界情况，并给出简短结论");
   await view("排队中 · 3 条");
   await shot("queue");
   await page.reload();
   await view("排队中 · 3 条");
   await bar.locator(".queueOpen").click();
   await dialog.getByText("这一条撤回，不要执行",{exact:true}).waitFor();
   await button("移除第 2 条").click();
   await dialog.getByText("这一条撤回，不要执行",{exact:true}).waitFor({state:"detached"});
   await dialog.getByText("补充边界情况，并给出简短结论",{exact:true}).waitFor();
   await shot("withdraw");await act("dialog-close");
   await view("排队中 · 2 条");
   await prompt.fill("我的草稿不应被下一轮清空");
   fs.writeFileSync(path.join(dir,"advance.one"),"ok");
   await view("排队中 · 1 条");
   assert.equal(await prompt.inputValue(),"我的草稿不应被下一轮清空");
   await feed.getByText("先根据现有代码写一份测试清单",{exact:true}).waitFor();
   assert.equal(await feed.getByText("第一轮的回复",{exact:true}).count(),1);
   await page.setViewportSize({width:390,height:844});
   await verifyWidth();await shot("phone");
   await bar.locator(".queueOpen").click();
   await dialog.getByText("补充边界情况，并给出简短结论",{exact:true}).waitFor();
   await shot("phone-list");
   await act("dialog-close");
   fs.writeFileSync(path.join(dir,"advance.two"),"ok");
   await feed.getByText("最后一轮已结束",{exact:true}).waitFor();
   await stop.waitFor({state:"hidden"});
   assert.equal(await prompt.inputValue(),"我的草稿不应被下一轮清空");
   assert.deepEqual(await feed.locator(".message.user").allTextContents(),["核对结算函数中空列表的返回值","先根据现有代码写一份测试清单","补充边界情况，并给出简短结论"]);
   assert.deepEqual(await feed.locator(".message.agent").allTextContents(),["第一轮的回复","清单已核对","最后一轮已结束"]);
   await shot("completed");
   await say("把空列表的结果调整为 0");
   const no=page.locator("#pending").getByRole("button",{name:"拒绝",exact:true});
   await no.waitFor();
   await add(held);await view("排队中 · 1 条");
   await verifyWidth();await shot("while-pending");
   await no.click();
   await view("已暂停 · 1 条");
   await stop.waitFor({state:"hidden"});
   await page.setViewportSize({width:1440,height:920});
   await page.reload();
   await fromHistory.getByText(/已暂停 1 条 · 把空列表/).waitFor();
   await fromHistory.getByText(/已暂停 1 条 · 把空列表/).click();
   await dialog.getByText(held,{exact:true}).waitFor();
   await button("取回编辑").click();
   await dialog.waitFor({state:"hidden"});
   assert.equal(await prompt.inputValue(),held);
   await shot("recovered");
   assert.equal(calls.filter(k=>k==="run.queue").length,4);
   assert.equal(calls.filter(k=>k==="run.dequeue").length,2);
   assert.equal(calls.filter(k=>k==="run.steer").length,0);
   // Refresh in the window after the server accepted the turn but the
   // browser has not yet received its acknowledgement.
   const text="刷新后只保留一次该请求";
   const sent=calls.filter(k=>k==="run.start").length;
   await prompt.fill(text);
   await page.getByText("草稿已存",{exact:true}).waitFor();
   pauseRefresh=true;
   await page.getByRole("button",{name:"发送",exact:true}).click();
   await Promise.race([beforeReload,page.waitForTimeout(20000).then(()=>{throw Error("no accepted turn")})]);
   const storage=()=>page.evaluate(()=>[sessionStorage.getItem("ca.submitting"),JSON.stringify(sessionStorage),JSON.stringify(localStorage)]);
   const [marker,session,local]=await storage();
   assert.ok(JSON.parse(marker).id);
   assert.ok(!session.includes(text)&&!local.includes(text));
   try{await page.reload({waitUntil:"domcontentloaded"});}finally{drop();}
   await stop.waitFor({state:"visible"});
   await feed.getByText(text,{exact:true}).waitFor();
   assert.equal(await prompt.inputValue(),"");
   assert.equal((await storage())[0],null);
   fs.writeFileSync(path.join(dir,"advance.three"),"ok");
   await feed.getByText("已经收到，只有一次",{exact:true}).waitFor();
   await stop.waitFor({state:"hidden"});
   assert.equal(calls.filter(k=>k==="run.start").length,sent+1);
   assert.equal(await feed.getByText(text,{exact:true}).count(),1);
   assert.equal(await prompt.inputValue(),"");
   await shot("accepted-once");
   assert.deepEqual(errors,[]);
 }catch(e){await shot("failure");throw e}
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
