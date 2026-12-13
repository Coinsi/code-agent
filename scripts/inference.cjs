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
 const menu=async title=>{
    await page.locator('[data-act="attach"]').click();
    await page.locator("#popup").getByText(title,{exact:true}).click();
 };
 const button=name=>page.locator("dialog").getByRole("button",{name,exact:true});
 const shot=async name=>{
   await page.waitForTimeout(150);
   await page.screenshot({path:path.join(dir,name+".png")});
   assert.ok(await page.evaluate(()=>document.documentElement.clientWidth>=document.documentElement.scrollWidth));
 };
 await page.goto(root);
 const prompt=page.locator("#prompt");
 await page.waitForLoadState("networkidle");
 await prompt.fill("Check the code.");
 await menu("语音转写");
 await page.getByLabel("识别语言").selectOption("en");
 await page.getByLabel("项目内的音频").fill("command.wav");
 await button("开始转写").click();
 const text=page.getByLabel(/转写结果/);
 await text.waitFor({state:"visible"});
 assert.ok((await text.inputValue()).length>=6);
 await shot("voice");
 await button("开始转写").click();
 await page.locator("dialog").getByText(/已复用模型/).waitFor();
 await text.waitFor({state:"visible"});
 await button("释放模型").click();
 await page.locator("dialog").getByText(/已释放本地模型/).waitFor();
 assert.ok((await text.inputValue()).length>=6);
 await text.fill("Please verify the settings.");
 await button("放入输入框").click();
 assert.equal(await prompt.inputValue(),"Check the code.\nPlease verify the settings.");
 await page.setViewportSize({width:390,height:844});
 await menu("语义查找");
 await page.getByLabel("想找什么").fill("草地上有一只小狗在追球");
 await page.getByLabel(/查找范围/).fill("food.md\ntravel.md\n宠物.md");
 await button("查找").click();
 await button("引用这些行").first().waitFor({state:"visible"});
 assert.match(await page.locator("dialog section strong").first().innerText(),/宠物.md/);
 await button("查找").click();
 await page.locator("dialog").getByText(/已复用模型/).waitFor();
 await button("引用这些行").first().scrollIntoViewIfNeeded();
 await shot("mobile-find");
 await button("引用这些行").first().click();
 assert.match(await page.locator("#chips").innerText(),/宠物.md/);
 assert.equal(calls.filter(k=>k==="run.start").length,0);
 assert.equal(calls.filter(k=>k==="model.release").length,1);
 assert.deepEqual(errors,[]);
 }finally{await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1;});
