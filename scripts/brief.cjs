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
  await page.locator("#history button").first().waitFor();
  assert.equal(await page.evaluate(()=>location.hash),"");
  const pane=page.locator("#pane");
  await page.locator("#history").getByText("准备构建版本").click();
  await act("session");await click("会话计划");
  await pane.getByText("完成条件已通过",{exact:false}).waitFor();
  await pane.getByText("更新 BUILD",{exact:true}).waitFor();
  await shot("plan");
  await click("编辑",pane);
  await dlg.getByLabel("目标",{exact:true}).fill("准备构建记录");
  await dlg.getByLabel("固定值 · 每行一项").fill("EMBER-1572\nALPHA_31");
  await click("添加步骤",dlg);
  await dlg.getByLabel("步骤",{exact:true}).last().fill("检查测试结果");
  await click("保存计划",dlg);
  await pane.getByText("检查测试结果").waitFor();
  await act("session");await click("上下文");
  await pane.getByText("固定值核对").waitFor();
  await pane.getByText("ALPHA_31").waitFor();
  await pane.locator(".checkpointDetails summary").first().click();
  await pane.getByText("handoff missing the original literal").first().waitFor();
  await shot("context");
  await page.setViewportSize({width:390,height:844});
  await shot("context-mobile");
  await click("会话计划",pane);
  await pane.getByText("检查测试结果").waitFor();
  await shot("mobile");
  await click("设置完成条件",pane);
  await dlg.getByText("本次执行的完成条件").click();
  await dlg.getByLabel("必须有实质改动的文件",{exact:false}).fill("BUILD");
  await click("添加文本条件",dlg);
  await dlg.getByLabel("匹配文本",{exact:true}).fill("EMBER-1572");
  await shot("condition");
  await click("应用",dlg);
  await click("设置完成条件",pane);
  assert.equal(await dlg.getByLabel("匹配文本",{exact:true}).inputValue(),"EMBER-1572");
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
