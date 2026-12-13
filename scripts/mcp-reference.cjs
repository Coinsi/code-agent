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
  await act("library");await click("管理连接",dlg);
  await click("可用工具",dlg);await visible("请求已完成");
  const data=await dlg.innerText();
  assert(data.includes("read_text_file")&&!data.includes("read_media_file"));await shot("discovery");
  await click("返回连接",dlg);
  await dlg.getByLabel("已允许的工具").selectOption("read_text_file");
  await dlg.getByLabel("工具参数（JSON 对象）").fill(JSON.stringify({path:"current.txt"}));
  await page.setViewportSize({width:390,height:844});await shot("request");
  await click("继续",dlg);await dlg.getByText("current.txt",{exact:false}).waitFor();
  await click("发送请求",dlg);await visible("NW-5021");await shot("receipt");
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
