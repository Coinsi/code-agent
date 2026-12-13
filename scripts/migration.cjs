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
 page.setDefaultTimeout(24000);
 const dialog=page.locator("dialog");
 const button=name=>dialog.getByRole("button",{name,exact:true});
 await page.goto(root);
 await page.waitForLoadState("networkidle");
 await page.locator('[data-act="memory"]').click();
 await button("备份与恢复").click();
 await button("备份当前记忆").click();
 await button("检查恢复条件").click();
 await dialog.getByText("当前文件与备份一致。").waitFor();
 assert(!(await dialog.innerText()).includes("PRIVATE_CANARY"));
 await button("升级预览").click();
 await button("备份并升级").waitFor();
 assert.equal(calls.filter(x=>x==="memory.migrate").length,1);
 await page.screenshot({path:path.join(dir,"preview.png")});
 await button("备份并升级").click();
 await dialog.getByText(/当前版本 · 3 条记忆/).waitFor();
 await page.setViewportSize({width:390,height:844});
 await button("检查恢复条件").waitFor();
 assert.equal(await button("检查恢复条件").count(),1);
 assert(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
 await page.screenshot({path:path.join(dir,"mobile.png")});
 await button("检查恢复条件").click();
 await button("确认恢复").click();
 await dialog.getByText("ORIGINAL_PRIVATE_CANARY",{exact:true}).first().waitFor();
 await button("备份与恢复").click();
 await button("删除备份").click();
 await dialog.getByText("删除本机备份",{exact:true}).waitFor();
 await button("删除备份").click();
 await dialog.getByText("还没有备份。").waitFor();
 for(const method of ["memory.migrate","memory.restore","memory.remove-backup"]){
   assert.equal(calls.filter(x=>x===method).length,method==="memory.restore"?3:2);
 }
 assert.equal(calls.filter(x=>x.startsWith("run.start")).length,0);
 assert.deepEqual(errors,[]);
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
