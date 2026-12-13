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
 await context.route("**/*",route=>{
   const u=new URL(route.request().url());
   if(u.origin!==new URL(root).origin){pageErrors.push("unexpected network origin "+u.hostname);return route.abort();}
   return route.continue();
 });
 try{
  await page.goto(root);
  await page.locator("#history").getByText("交接定价逻辑").click();
  await act("session");await click("导出会话包");
  const include=dlg.getByLabel("包含图片原始画面");
  assert(!await include.isChecked());
  await dlg.getByText("2 条消息 · 1 个附件").waitFor();
  await include.check();
  await dlg.getByText("2 条消息 · 2 个附件").waitFor();
  await shot("portable-desktop");
  const wait=page.waitForEvent("download");
  await click("下载会话包",dlg);
  const download=await wait;
  await download.saveAs(output("export.json"));
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+k");await click("导入记录",dlg);
  await page.setViewportSize({width:390,height:844});
  await dlg.locator("input[type=file]").setInputFiles(output("export.json"));
  const sendFiles=dlg.getByLabel("一并发送预览中的附件");
  await sendFiles.waitFor();assert(!await sendFiles.isChecked());
  await dlg.locator("details").last().locator("summary").click();
  await dlg.locator("img").first().waitFor();
  await dlg.locator("details").first().locator("summary").click();
  const pre=dlg.locator(".bundleText").last();
  assert.match(await pre.textContent(),/LAST_SECTION/);assert.equal(await pre.locator("img").count(),0);
  await sendFiles.check();
  await shot("portable-mobile");
  await click("附加到新对话",dlg);
  await page.locator("#chips").getByText("含附件").waitFor();
  await page.locator("#prompt").fill("检查附件内容");await act("send");
  await visible("已整理历史材料");assert.deepEqual(pageErrors,[]);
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
