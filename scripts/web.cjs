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
  await click("权限与工具",dlg);
  await dlg.getByText("网页搜索与读取",{exact:true}).click();
  const origins=dlg.getByLabel("允许读取的来源",{exact:false});
  const origin=(await origins.inputValue()).split("\n")[0];
  await origins.fill(origin);
  await dlg.getByLabel("总超时（毫秒）").fill("9000");
  await dlg.getByLabel("正文上限（字节）").fill("49152");
  await page.setViewportSize({width:390,height:844});
  await dlg.getByLabel("正文上限（字节）").scrollIntoViewIfNeeded();
  await shot("settings-mobile");
  assert(await dlg.locator("#dialogBody").evaluate(x=>x.scrollWidth<=x.clientWidth+1));
  await click("保存更改",dlg);
  await click("确认保存",dlg);
  await dlg.waitFor({state:"hidden"});
  await page.setViewportSize({width:1440,height:900});
  await page.locator("#prompt").fill("查找项目说明并读取对应页面。");
  await page.locator("#prompt").press("Enter");
  await visible("已核对两处来源。");
  const tools=page.locator("#messages details.tool");
  await tools.last().waitFor();
  assert.equal(await tools.count(),2);
  for (let i=0;i<2;i++)await tools.nth(i).locator(":scope > summary").click();
  assert.equal(await tools.locator(".webSource").count(),3);
  assert.equal(await tools.locator(".webSource img, .webSource a").count(),0);
  assert.equal(await tools.locator(".webSource").last().locator("span").innerText(),origin+"/document");
  assert.ok((await tools.last().locator(".webReceipt").innerText()).includes("302 → 307 → 200"));
  assert.equal(await tools.getByLabel("复制来源地址").count(),3);
  const details=tools.last().locator(".webDetails");
  assert.equal(await details.locator("pre").isVisible(),false);
  await details.locator("summary").click();
  assert.equal(await details.locator("pre").isVisible(),true);
  await details.locator("summary").click();
  await tools.last().scrollIntoViewIfNeeded();await shot("sources");
  await page.setViewportSize({width:390,height:844});
  await tools.first().locator(".webReceipt").scrollIntoViewIfNeeded();
  await shot("sources-mobile");
  assert(await page.locator("#feed").evaluate(x=>x.scrollWidth<=x.clientWidth+1));
  assert.deepEqual(pageErrors,[]);
 }catch(e){
  await page.screenshot({path:output("failed.png")}).catch(()=>{});
  console.error("PAGE ERRORS",pageErrors);
  throw e;
 }finally{await browser.close();}
})().catch(e=>{console.error(String(e).replaceAll(root,"[local]"));process.exitCode=1;});
