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
 const context=await browser.newContext({viewport:{width:1440,height:920},locale:"zh-CN"});
 const page=await context.newPage();
 const errors=[],calls=[];
 page.on("pageerror",e=>errors.push(e.message));
 await page.route("**/*",route=>{
    const r=route.request(),u=new URL(r.url());
    if(u.origin!==new URL(root).origin){errors.push(u.origin);return route.abort();}
    if(r.method()==="POST")calls.push(r.postDataJSON().method);
    return route.continue();
 });
 page.setDefaultTimeout(30000);
 const dialog=page.locator("dialog");
 const button=name=>dialog.getByRole("button",{name,exact:true});
 await page.goto(root);
 await page.waitForLoadState("networkidle");
 const act=key=>page.locator('[data-act="'+key+'"]').first().click();
 const shot=async name=>{
    await page.waitForTimeout(190);
    await page.screenshot({path:path.join(dir,name+".png"),animations:"disabled"});
    assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=document.documentElement.clientWidth));
 };
 await act("settings");
 await button("权限与工具").click();
 await dialog.getByLabel(/Windows AppContainer/).check();
 assert.equal(await dialog.getByLabel("系统原生隔离").isChecked(),true);
 assert.equal(await dialog.getByLabel("允许执行环境联网").isChecked(),false);
 await shot("permission");
 await button("保存更改").click();
 await button("确认保存").click();
 await dialog.waitFor({state:"hidden"});
 await page.locator("#scope").getByText(/隔离/).waitFor();
 await act("settings");await button("权限与工具").click();
 await dialog.getByText("检查当前命令隔离",{exact:true}).click();
 const info=dialog.locator(".isolationDetails");
 await info.getByText("应用容器及进程树回收").waitFor();
 assert((await info.innerText()).includes("只读副本")&&(await info.innerText()).includes("无网络能力授权"));
 await button("运行只读探测").click();
 await info.getByText("隔离环境启动检查通过",{exact:true}).waitFor();
 assert.equal(calls.filter(x=>x==="settings.isolation").length,1);
 await info.scrollIntoViewIfNeeded();await shot("isolation");
 await page.keyboard.press("Escape");await dialog.waitFor({state:"hidden"});
 const ask=async(text,action,answer,callback)=>{
    await page.locator("#stop").waitFor({state:"hidden"});
    await page.locator("#prompt").fill(text);
    await page.getByRole("button",{name:"发送",exact:true}).click();
    const yes=page.locator("#pending").getByRole("button",{name:action});
    await yes.waitFor({state:"visible"}).catch(async e=>{await shot("unexpected");throw e;});
    assert.match(await page.locator("#pending").innerText(),/离线 cmd.exe · 只读副本/);
    if(callback)await callback();
    await yes.click();
    await page.getByText(answer,{exact:true}).first().waitFor().catch(async e=>{await shot("no-answer");throw e;});
    await page.locator("#stop").waitFor({state:"hidden"});
    await page.locator("#pending").waitFor({state:"hidden"});
 };
 await ask("测试拒绝权限","拒绝","已拒绝本次命令",()=>shot("approval"));
 await ask("命令等待期间更改文件","允许一次","已拦截过期的副本",async()=>{
   fs.writeFileSync(path.join(dir,"测试 副本","calc.py"),"marker_alpha = 105\n");
 });
 await page.setViewportSize({width:390,height:844});
 await ask("读取新的标记","允许一次","完成本机验证",()=>shot("phone"));
 assert.deepEqual(errors,[]);
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
