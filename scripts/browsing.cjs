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
 page.setDefaultTimeout(15000);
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
  const history=page.locator("#history");
  const more=history.getByText("加载更多",{exact:true});
  await more.click();await more.click();
  await page.waitForFunction(()=>document.querySelectorAll("#history .nav").length===228);
  assert.equal(await more.count(),0);
  const last=history.locator(".nav").last();
  const text=await last.locator("span").first().innerText();
  await last.click();await page.locator("#messages article").first().waitFor();
  const expected=await page.locator("#messages").innerText();
  await page.reload();
  await page.locator("#messages article").first().waitFor();
  assert.equal(await page.locator("#messages").innerText(),expected);
  await page.getByText(text,{exact:true}).last().waitFor();
  await act("search");await dlg.locator("input").first().fill("本地会话");
  await click("加载更多结果",dlg);await page.waitForFunction(()=>document.querySelectorAll("dialog button.nav:not(.more)").length===100);
  await dlg.locator("input").first().fill("answer 138 completed");
  await dlg.getByText("本地会话 0227",{exact:false}).first().click();
  await visible("answer 143 completed");
  const messages=page.locator("#messages article");
  assert.equal(await messages.count(),64);
  const earlier=page.getByRole("button",{name:/加载更早的消息/});
  await page.locator("#feed").evaluate(el=>el.scrollTop=0);
  const anchor=await messages.first().innerText();
  const top=await messages.first().evaluate(el=>el.getBoundingClientRect().top);
  await shot("earlier");await earlier.click();
  await page.waitForFunction(()=>document.querySelectorAll("#messages article").length===128);
  const pos=await messages.nth(64).evaluate(el=>el.getBoundingClientRect().top);
  assert.ok(Math.abs(pos-top)<4,[pos,top]);
  assert.equal(await messages.nth(64).innerText(),anchor);
  await page.setViewportSize({width:390,height:844});
  await page.locator("#feed").evaluate(el=>el.scrollTop=0);
  await shot("earlier-phone");
  await earlier.click();await earlier.click();await earlier.click();
  await page.waitForFunction(()=>document.querySelectorAll("#messages article").length===286);
  await earlier.waitFor({state:"hidden"});
  assert.equal(await messages.first().innerText(),"本地会话 0227 检查第 1 轮");
  assert.equal(await messages.last().innerText(),"answer 143 completed");
  assert.equal(await page.locator('[title="从第 143 轮分叉"]').count(),1);
  await page.locator("#expand").click();await act("new");
  await page.locator("#prompt").fill("验证中文增量显示");await act("send");
  await page.locator("#messages .agent").getByText("先显示这行文字",{exact:true}).first().waitFor();
  assert.ok(!/然后再结束/.test(await page.locator("#messages").innerText()));
  await shot("live-early");
  fs.writeFileSync(output("rendered"),"visible\n",{flag:"wx"});
  await visible("先显示这行文字，然后再结束本轮。");
  await visible("已完成");
  assert.equal(await page.locator("#messages .agent").count(),1);
  assert.deepEqual(pageErrors,[]);
 }catch(e){
  await page.screenshot({path:output("failed.png")}).catch(()=>{});
  console.error("PAGE ERRORS",pageErrors);console.error((await page.locator("body").innerText()).slice(-1700));
  throw e;
 }finally{await browser.close();}
})().catch(e=>{console.error(String(e).replaceAll(root,"[local]"));process.exitCode=1;});
async function clickWait(page,name){await page.getByRole("button",{name,exact:true}).first().waitFor({state:"visible"});}
