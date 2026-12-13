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
  await act("git");
  await click("新建合并请求");
  await dlg.getByLabel("标题",{exact:true}).fill("正文展示");
  await dlg.getByLabel("说明",{exact:true}).fill("检查格式和单元测试。\n\n保留标题中的中文和数字。");
  assert.equal(await dlg.getByLabel("源分支").inputValue(),"fix/format");
  const service=dlg.getByLabel("目标仓库与分支");
  await service.selectOption("onsite");
  assert(await dlg.getByLabel("创建为草稿").isChecked());
  await click("预览合并请求",dlg);
  await dlg.getByText("WIP: 正文展示",{exact:true}).waitFor();
  await dlg.getByText("Gitea · local/test · 草稿",{exact:true}).waitFor();
  await dlg.getByText("/api/v1/repos/local/test",{exact:false}).waitFor();
  await dlg.getByRole("button",{name:"确认创建草稿",exact:true}).waitFor();
  await shot("gitea");
  await click("返回编辑",dlg);
  await service.selectOption("official");
  const acknowledge=dlg.getByLabel("我已核对目标服务，准备发起正式请求");
  assert(!(await acknowledge.isChecked()));
  assert(!(await dlg.getByLabel("创建为草稿").isVisible()));
  await acknowledge.check();
  await click("预览合并请求",dlg);
  await dlg.getByText("Gitea · local/test · 正式请求",{exact:true}).waitFor();
  await dlg.getByRole("button",{name:"确认创建合并请求",exact:true}).waitFor();
  await click("返回编辑",dlg);
  assert(!(await acknowledge.isChecked()));
  await service.selectOption("editor");
  assert(await dlg.getByLabel("创建为草稿").isChecked());
  await click("预览合并请求",dlg);
  await dlg.getByText("核对合并请求",{exact:true}).waitFor();
  await shot("desktop");
  await click("返回编辑",dlg);
  assert.equal(await dlg.getByLabel("标题",{exact:true}).inputValue(),"正文展示");
  await click("预览合并请求",dlg);
  await dlg.getByText("核对合并请求",{exact:true}).waitFor();
  await page.setViewportSize({width:390,height:844});
  await shot("mobile");
  await click("确认创建草稿",dlg);
  await dlg.getByText("已创建合并请求",{exact:true}).waitFor();
  await shot("receipt");
  await click("核对远程状态",dlg);
  await dlg.getByText("暂未找到匹配请求。").waitFor();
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
