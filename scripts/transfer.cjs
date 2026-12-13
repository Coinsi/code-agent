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
 page.setDefaultTimeout(60000);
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
 page.on("response",async r=>{if(!r.ok()){const msg=await r.json().catch(()=>({}));pageErrors.push("HTTP "+r.status()+" "+String(msg.error).slice(0,220));}});
 page.on("pageerror",e=>pageErrors.push(e.message));
 page.on("console",m=>{if(m.type()==="error")pageErrors.push(m.text().replaceAll(root,"[local]"));});
 await context.route("**/*",route=>{
   const u=new URL(route.request().url());
   if(u.origin!==new URL(root).origin){pageErrors.push("unexpected network origin "+u.hostname);return route.abort();}
   return route.continue();
 });
 try{
  await page.goto(root);
  await page.locator('[data-act="library"]').first().waitFor();
  const run=async (name,file,confirm=true)=>{
    await page.locator("#prompt").fill("/media");
    if(page.viewportSize().width<700)await page.locator("#send").click();
    else await page.locator("#prompt").press("Enter");
    const method=dlg.getByRole("combobox");
    await method.selectOption(name);
    await dlg.getByLabel("项目内的输入文件").fill(file);
    await click("核对任务",dlg);
    await dlg.getByText("确认本次操作",{exact:true}).waitFor();
    if(confirm)await click("确认并转换",dlg);
  };
  await run("pdf","notes.txt");
  await visible("pdf · 已完成");
  await shot("document");
  await click("result.pdf",dlg);
  const event=page.waitForEvent("download");
  await click("下载文件");
  const download=await event;
  assert.equal(download.suggestedFilename(),"result.pdf");
  const data=fs.readFileSync(await download.path());
  assert.equal(data.slice(0,5).toString(),"%PDF-");
  await run("video","frame.png");
  await visible("video · 已完成");
  await click("result.mp4",dlg);
  await page.waitForFunction(()=>document.querySelector("#pane video")?.videoWidth===480);
  await shot("video");
  await page.setViewportSize({width:390,height:844});
  await page.keyboard.press("Escape");
  await run("waiting","notes.txt",false);
  await visible("单次上限 $0.05");
  await shot("mobile");
  await click("确认并发送",dlg);
  await visible("正在执行");
  await click("停止任务",dlg);
  await visible("waiting · 已取消");
  await visible("服务回报 $0.000103");
  await shot("stopped");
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
