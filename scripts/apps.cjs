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
 const page=await browser.newPage({viewport:{width:1440,height:900},locale:"zh-CN"});
 const errors=[];
 page.setDefaultTimeout(42000);
 page.on("pageerror",e=>errors.push(e.message));
 page.on("console",ev=>{if(ev.type()==="error")console.error(ev.text().replaceAll(root,"[app]"))});
 const dlg=page.locator("dialog");
 const click=title=>dlg.getByRole("button",{name:title,exact:true}).click();
 try {
  await page.goto(root);
  await page.getByText("project",{exact:true}).first().waitFor();
  await page.locator('[data-act="library"]').click();
  await click("管理连接");
  await click("继续");await click("发送请求");await click("打开隔离界面");
  await click("继续");
  const frame=page.frameLocator("iframe.appView");
  await frame.getByText("已检查 5 项").waitFor();
  await frame.getByText("上层存储已隔离").waitFor();
  await frame.locator('body[data-denied=yes][data-link=denied]').waitFor();
  const src=await page.locator("iframe.appView").getAttribute("src");
  assert.equal(await page.locator("iframe.appView").getAttribute("sandbox"),"allow-scripts");
  assert.equal((await page.request.get(new URL(src,root).href,{headers:{"sec-fetch-site":"same-origin","sec-fetch-dest":"iframe"}})).status(),404);
  await frame.locator("#update").click();
  await click("拒绝");await frame.getByText("已拒绝").waitFor();
  await frame.locator("#update").click();
  await dlg.getByText(/确认调用 counter/).waitFor();
  await page.screenshot({path:path.join(dir,"approval.png")});
  await click("批准一次");await frame.getByText("已检查 12 项").waitFor();
  await page.setViewportSize({width:390,height:844});
  await page.waitForTimeout(220);
  await page.screenshot({path:path.join(dir,"mobile.png")});
  assert(await dlg.evaluate(el=>el.scrollWidth<=el.clientWidth+2));
  assert.deepEqual(errors,[]);
 }catch(e){await page.screenshot({path:path.join(dir,"failure.png")});throw e;}
 finally{await browser.close()}
})().catch(e=>{console.error(String(e).replaceAll(root,"[app]"));process.exitCode=1});
