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

(async()=>{
 const browser=await chromium.launch({headless:true,executablePath,args:["--disable-background-networking","--no-first-run"]});
 try{
  const main=await browser.newContext({viewport:{width:1440,height:900},locale:"zh-CN"});
  const ctx=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,locale:"zh-CN"});
  const owner=await main.newPage(),phone=await ctx.newPage(),errors=[];
  for(const p of [owner,phone]){
   p.on("pageerror",e=>errors.push(e.message));
   p.setDefaultTimeout(17000);
  }
  const shot=(page,name)=>page.screenshot({path:path.join(dir,name+".png"),animations:"disabled"});
  const button=(page,label)=>page.getByRole("button",{name:label,exact:true}).or(page.getByRole("menuitem",{name:label,exact:true})).first();
  await owner.goto(root);
  await owner.locator("#history").getByText("检查计算逻辑的边界条件").first().click();
  await owner.locator("#sessionMenu").click();
  await button(owner,"连接设备").click();
  await owner.getByText("还没有连接的设备。").waitFor();
  await shot(owner,"owner");
  await button(owner,"创建一次性链接").click();
  const field=owner.locator("#dialogBody input[readonly]");
  await field.waitFor();
  const url=await field.inputValue();
  assert(new URL(url).pathname==="/companion");
  const replies=[];
  phone.on("response",r=>replies.push([new URL(r.url()).pathname,r.status()]));
  await phone.goto(url);
  await phone.locator("#stream").waitFor();
  assert(replies.some(([route,status])=>route==="/companion-api" && status===200));
  await phone.getByRole("heading",{name:"已完成",exact:true}).waitFor();
  assert.equal(new URL(phone.url()).hash,"");
  assert.equal(await phone.evaluate(()=>sessionStorage.getItem("codeagent.access")),null);
  assert(!(await phone.locator("body").innerText()).includes("calc.py"));
  assert(await phone.locator("#actions").isHidden());
  assert(await phone.evaluate(()=>document.documentElement.scrollWidth===document.documentElement.clientWidth));
  const qty=await phone.locator("#feed li").count();
  assert(qty>=5);
  await shot(phone,"device");
  await phone.reload();
  await phone.locator("#feed li").first().waitFor();
  assert.equal(await phone.locator("#feed li").count(),qty);
  await ctx.setOffline(true);
  await phone.getByRole("heading",{name:"电脑暂时离线"}).waitFor();
  await shot(phone,"offline");
  await ctx.setOffline(false);
  await phone.getByRole("heading",{name:"已完成"}).waitFor();
  assert.equal(await phone.locator("#feed li").count(),qty);
  await button(owner.locator("#dialogBody"),"刷新").click();
  await owner.locator("#dialogBody").getByText("已连接 · 只读",{exact:false}).waitFor();
  await button(owner,"撤销").click();
  await phone.getByRole("heading",{name:"连接已失效"}).waitFor();
  assert.equal(await phone.locator("#feed li").count(),0);
  assert.equal(await phone.evaluate(()=>sessionStorage.getItem("codeagent.device")),null);
  await shot(phone,"revoked");
  assert.deepEqual(errors,[]);
 }finally{await browser.close()}
})().catch(e=>{console.error(e.stack);process.exitCode=1})
