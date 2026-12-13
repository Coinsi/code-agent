// Browser acceptance of the actual executable. The URL arrives via stdin, never test logs.
const path = require("path");
const fs = require("fs");
const os = require("os");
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
 page.setDefaultTimeout(120000);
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
  await visible("本机 · ");
  assert.equal(await page.evaluate(()=>location.hash),"");
  await shot("start");
  await page.locator("#model").click();
  await visible("模型与运行器指纹");await shot("model");
  assert.equal(await dlg.getByText("保存更改").count(),0);
  await page.setViewportSize({width:390,height:844});
  await click("访问权限",dlg);await visible("可编辑 · 每次确认");await shot("permissions");
  await click("关闭",dlg);await page.setViewportSize({width:1440,height:900});
  await page.locator("#prompt").fill("修复 calc.py 里的 add 函数。先读取文件，再用 edit_file 的 splice 把 a - b 改成 a + b。只改这一个表达式。完成后简短回复。请记住本次工单号 CA-7814。");
  await act("send");await page.getByRole("button",{name:"允许一次",exact:true}).waitFor();
  assert.equal(text(),original);
  const proof=await page.locator("#pending").innerText();
  assert.match(proof,/calc\.py/);assert.match(proof,/a \+ b/);assert.match(proof,/a - b/);
  await shot("approval");
  await click("允许一次");
  await page.locator("#stop").waitFor({state:"hidden"});
  assert.equal(text(),original.replace("a - b","a + b"));
  await shot("repaired");
  assert.deepEqual(pageErrors,[]);
 } catch(e){
  await page.screenshot({path:output("failed.png")}).catch(()=>{});
  throw e;
 } finally {await browser.close();}
})().catch(e=>{console.error(e.stack.replaceAll(root,"[local]"));process.exitCode=1;});
