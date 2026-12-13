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
  await act("settings");
  const model=dlg.getByLabel("模型 ID");
  await model.waitFor();assert.equal(await model.inputValue(),"inspect-only");assert(await model.isDisabled());
  assert.equal(await dlg.getByText("保存更改",{exact:true}).count(),0);
  await click("权限与工具",dlg);
  assert.equal(await dlg.getByLabel("执行权限").inputValue(),"read_only");
  assert(!(await dlg.getByLabel("版本化编辑").isChecked()));
  assert(await dlg.getByLabel("版本化编辑").isDisabled());
  const applied=dlg.locator(".policyOverrides").first();
  assert.match(await applied.innerText(),/策略限制了当前项目的权限/);
  assert.match(await applied.innerText(),/命令执行\s+开启 → 关闭/);
  await shot("policy");
  await page.setViewportSize({width:390,height:844});await shot("policy-mobile");
  await page.setViewportSize({width:1440,height:900});
  await click("配置来源",dlg);
  const detail=dlg.locator("details").filter({hasText:"版本与构建信息"});
  await detail.locator("summary").click();
  const content=await detail.innerText();
  assert.match(content,/产品源码\s+[0-9a-f]{64}/);
  assert.match(content,/上游提交\s+[0-9a-f]{40}/);
  await shot("build");
  await detail.locator("summary").click();
  await click("检查全部配置档",dlg);
  await visible("已核对 3 份配置");await visible("quiet");await shot("profile");
  await page.setViewportSize({width:390,height:844});await shot("profile-mobile");
  assert(await dlg.locator("#dialogBody").evaluate(x=>x.scrollWidth<=x.clientWidth+1));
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
