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
const {link,thread,run}=JSON.parse(fs.readFileSync(0,"utf8"));
(async()=>{
 const browser=await chromium.launch({headless:true,executablePath,args:["--disable-background-networking","--no-first-run"]});
 const errors=[];
 try{
  async function create(viewport,label){
   const context=await browser.newContext({viewport,locale:"zh-CN"});
   await context.route("**/*",route=>{
    if(new URL(route.request().url()).origin!==new URL(link).origin){
      errors.push("external network");return route.abort();
    }
    return route.continue();
   });
   const page=await context.newPage();
   page.setDefaultTimeout(18000);
   page.on("pageerror",e=>errors.push(e.message));
   await page.goto(link+"~thread~"+thread+"~run~"+run);
   assert.equal(await page.evaluate(()=>location.hash),"");
   await page.locator("#pending").waitFor({state:"visible"});
   assert.match(await page.locator("#pending").innerText(),/calc\.py/);
   assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
   await page.screenshot({path:path.join(dir,label+".png")});
   return page;
  }
  const [a,b]=await Promise.all([create({width:1440,height:900},"web"),create({width:390,height:844},"phone")]);
  await a.locator("#sessionMenu").click();
  await a.getByText("在桌面查看",{exact:true}).click();
  await b.getByRole("button",{name:"允许一次",exact:true}).click();
  for (const page of [a,b]){
   await page.locator("#pending").waitFor({state:"hidden"});
   await page.getByText("修改已确认 · SHARED_42",{exact:true}).first().waitFor();
   assert.equal(await page.locator("#messages").getByText("修改已确认 · SHARED_42",{exact:true}).count(),1);
  }
  await a.locator("#model").click();
  await a.getByText("外观",{exact:true}).click();
  await a.getByText("断开网页工作台",{exact:true}).waitFor();
  await a.screenshot({path:path.join(dir,"settings.png")});
  assert.deepEqual(errors,[]);
  console.log("PASS");
 }finally{await browser.close();}
})().catch(e=>{console.error(e.stack.replaceAll(link,"[link]"));process.exitCode=1;});
