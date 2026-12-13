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
  async function openJobs(){
    if(!await page.locator("#rail").isVisible() || page.viewportSize().width<720)await page.locator("#expand").click();
    await act("jobs");await dlg.getByRole("button",{name:"修复目标",exact:true}).waitFor();
  }
  const launch=async (target,mobile=false)=>{
    await openJobs();await click("修复目标",dlg);
    await dlg.getByLabel("修复目标",{exact:true}).fill("将标记更新到 "+target);
    await dlg.getByLabel("必须有实质改动的文件",{exact:false}).fill("calc.py");
    await click("添加文本条件",dlg);
    await dlg.getByLabel("匹配文本",{exact:true}).fill("marker_alpha = "+target);
    if(!mobile)await shot("goal-form");
    await click("核对修复范围",dlg);await dlg.getByText("允许新增或修改的文件",{exact:true}).waitFor();
    if(!mobile){
      await click("返回",dlg);
      assert.equal(await dlg.getByLabel("匹配文本",{exact:true}).inputValue(),"marker_alpha = "+target);
      await click("核对修复范围",dlg);await dlg.getByText("允许新增或修改的文件",{exact:true}).waitFor();
    }
    await shot(mobile?"goal-mobile":"goal-preview");
    await click("确认创建",dlg);await click("开始执行",dlg);await click("查看执行与审批",dlg);
    await page.locator("#pending").getByText("允许修改 calc.py？",{exact:true}).waitFor();
    await shot(mobile?"goal-decline":"goal-approval");
  };
  await launch(42);
  assert.equal(text().trim(),"marker_alpha = 41");
  await click("允许一次",page.locator("#pending"));await visible("done");
  await openJobs();await dlg.getByRole("button",{name:/将标记更新到 42/}).last().click();
  await dlg.getByText("验收通过",{exact:false}).waitFor();
  await shot("verified");assert.equal(text().trim(),"marker_alpha = 42");
  await act("dialog-close");await page.setViewportSize({width:390,height:844});
  await launch(44,true);
  await click("拒绝",page.locator("#pending"));await visible("Repair stopped");
  assert.equal(text().trim(),"marker_alpha = 42");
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
