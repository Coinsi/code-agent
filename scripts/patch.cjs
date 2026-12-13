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
const text=()=>fs.readFileSync(path.join(project,"a.txt"),"utf8");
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
 let initialConfig;
 const loading=new Promise(resolve=>initialConfig=resolve);
 let allowReady;
 const blocked=new Promise(resolve=>allowReady=resolve);
 page.on("pageerror",e=>pageErrors.push(e.message));
 page.on("console",m=>{if(m.type()==="error")pageErrors.push(m.text().replaceAll(root,"[local]"));});
 await context.route("**/*",async route=>{
   const u=new URL(route.request().url());
   if(u.origin!==new URL(root).origin){pageErrors.push("unexpected network origin "+u.hostname);return route.abort();}
   if(u.pathname==="/api" && route.request().method()==="POST"){
     initialConfig();await blocked;
   }
   return route.continue();
 });
 try{
  await page.goto(root);
  await loading;
  try{
    assert.equal(await page.locator("#app").getAttribute("aria-busy"),"true");
    assert.equal(await page.locator("#prompt").isDisabled(),true);
  }finally{allowReady();}
  await page.locator("#prompt").fill("/patch");
  assert.equal(await page.locator("#app").getAttribute("aria-busy"),"false");
  await page.locator("#prompt").press("Enter");
  const input=dlg.getByLabel("补丁内容");
  const source="*** Begin Patch\n*** Update File: a.txt\n@@\n-old\n+patched\n*** Add File: draft.md\n+# 项目说明\n*** End Patch";
  await input.fill(source);
  await click("预览变更",dlg);
  await dlg.getByText("+patched",{exact:true}).waitFor();
  assert.equal(text(),original);
  await shot("preview");
  await input.fill(source.replace("patched","new"));
  assert.equal(await dlg.getByRole("button",{name:"确认写入"}).count(),0);
  await click("预览变更",dlg);
  await dlg.getByText("+new",{exact:true}).waitFor();
  await page.setViewportSize({width:390,height:844});
  await dlg.getByRole("button",{name:"确认写入"}).scrollIntoViewIfNeeded();
  await shot("mobile");
  await click("确认写入",dlg);
  await page.locator("#pane").getByText("+new",{exact:true}).waitFor();
  assert.equal(text(),"new\n");
  assert.equal(fs.readFileSync(path.join(project,"draft.md"),"utf8"),"# 项目说明\n");
  await shot("applied");
  await click("回退这些文件");
  await click("确认回退",dlg);
  await visible("已从工作区回退");
  assert.equal(text(),original);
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
