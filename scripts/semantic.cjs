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
 page.setDefaultTimeout(95000);
 const dialog=page.locator("dialog");
 const button=name=>dialog.getByRole("button",{name,exact:true});
 await page.goto(root);
 await page.waitForLoadState("networkidle");
 await page.locator('[data-act="memory"]').click();
 const input=dialog.getByLabel("查找记忆");
 await input.fill("收到坏掉的商品应该怎样退钱");
 await dialog.getByText("没有找到相同文字。").waitFor();
 await button("按含义查找").click();
 await button("查找相关记忆").click();
 await dialog.getByText(/相关记忆 · 4/).waitFor();
 const titles=dialog.locator(".noteList .section:visible strong");
 assert.equal(await titles.first().innerText(),"refunds");
 for(const [name,width,height]of [["results",1440,920],["phone",390,844]]){
    await page.setViewportSize({width,height});
    await page.waitForTimeout(160);
    await page.screenshot({path:path.join(dir,name+".png")});
    assert.ok(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1));
    assert.ok(await page.locator("#dialogBody").evaluate(e=>e.scrollWidth<=e.clientWidth+1));
 }
 await button("返回文字筛选").click();
 await input.fill("validation");
 assert.deepEqual(await titles.allTextContents(),["validation"]);
 await input.clear();
 assert.equal(await titles.count(),4);
 assert.equal(calls.filter(x=>x==="memory.semantic").length,1);
 assert.equal(calls.filter(x=>x.startsWith("run.start")).length,0);
 assert.deepEqual(errors,[]);
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
