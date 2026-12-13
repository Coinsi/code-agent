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
 page.setDefaultTimeout(22000);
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
 let completeState;
 const deferred = new Promise(resolve => {completeState=resolve;});
 let sawFirst;
 const requested = new Promise(resolve => {sawFirst=resolve;});
 await context.route("**/*",async route=>{
   const u=new URL(route.request().url());
   if(u.origin!==new URL(root).origin){pageErrors.push("unexpected network origin "+u.hostname);return route.abort();}
   if(route.request().method()==="POST" && route.request().postDataJSON().method==="state"){sawFirst();await deferred;}
   return route.continue();
 });
 try{
  await page.goto(root);
  await requested;
  assert.ok(await page.locator("#app").evaluate(e=>e.inert));
  await page.keyboard.press("Control+k");
  assert.equal(await dlg.isVisible(),false);
  completeState();
  await page.locator("#startup").waitFor({state:"hidden"});
  assert.ok(!await page.locator("#app").evaluate(e=>e.inert));
  await act("library");await click("本地插件",dlg);await click("检查安装包",dlg);
  await dlg.getByRole("combobox",{name:"来源",exact:true}).selectOption("catalog");
  await dlg.getByRole("combobox",{name:"选择插件",exact:true}).selectOption("stable");
  await click("检查内容",dlg);await dlg.getByText("安装并启用").waitFor();
  const compatibility=dlg.locator(".pluginCompatibility");
  const row=async(key,value)=>assert.equal(await compatibility.locator("dt").filter({hasText:key}).locator("+ dd").innerText(),value);
  await row("postinstall","不支持");await row("name","支持");await row("SessionStart","需本机绑定");await row("Unknown","不支持");
  assert((await compatibility.innerText()).includes("session_end"));
  assert(!((await dlg.innerText()).includes("echo FAIL")));
  await compatibility.locator("summary").click();
  assert.match(await compatibility.locator("pre").innerText(),/manifest_sha256/);
  await compatibility.locator("summary").click();
  await compatibility.scrollIntoViewIfNeeded();
  await shot("catalog-desktop");
  await page.setViewportSize({width:390,height:844});
  await compatibility.scrollIntoViewIfNeeded();
  assert(await compatibility.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
  await shot("catalog-mobile");
  await click("安装并启用",dlg);await dlg.getByText("目录条目 stable",{exact:false}).waitFor();
  await shot("installed");assert.deepEqual(pageErrors,[]);
  await click("卸载",dlg);await click("确认",dlg);await dlg.getByText("已卸载",{exact:true}).waitFor();
  await click("预览清理",dlg);await dlg.getByText("确认清理").waitFor();
  assert.match(await dlg.innerText(),/plugin\.json/);
  await shot("cleanup-mobile");
  await click("返回插件",dlg);await click("预览清理",dlg);await click("确认清理",dlg);
  await dlg.getByText("尚未安装托管插件。",{exact:false}).waitFor();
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
