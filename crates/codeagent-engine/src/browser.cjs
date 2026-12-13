"use strict";
// The host passes a validated action list. Never evaluate a string from that list as script.
const fs=require("node:fs");
const spec=JSON.parse(fs.readFileSync("plan.json","utf8"));
const {chromium}=require(spec.playwright);
const report={steps:[],console:[],blocked:[],errors:[],status:"running"};
function keep(list, text) {if(list.length<48)list.push(String(text).slice(0,1024))}
function label(raw) {
 try {const u=new URL(raw);return u.origin===spec.origin?u.pathname:u.origin}
 catch{return "invalid URL"}
}
function permitted(raw){
 try{const u=new URL(raw);return u.origin===spec.origin&&!u.username&&!u.password}
 catch{return false}
}
async function main() {
 const browser=await chromium.launch({executablePath:spec.browser,headless:true,chromiumSandbox:true,
   args:["--disable-sync","--disable-extensions","--disable-background-networking","--disable-component-update","--no-first-run"]});
 try{
  const ctx=await browser.newContext({viewport:spec.viewport,acceptDownloads:false,serviceWorkers:"block",permissions:[]});
  ctx.setDefaultTimeout(spec.timeout_ms);
  await ctx.route("**/*",async route=>{
    const r=route.request();
    if(!permitted(r.url())||(!spec.localServer&&!["GET","HEAD"].includes(r.method()))){
     keep(report.blocked,label(r.url()));
     return route.abort("blockedbyclient");
    }
    // Fetch one hop. Every redirect must go through the origin check.
    try{
     if(!spec.localServer){
      const key=new URL(r.url()).pathname;
      if(!Object.hasOwn(spec.assets,key)){
        keep(report.blocked,key);return route.fulfill({status:404,body:"File not declared"});
      }
      const asset=spec.assets[key];
      return route.fulfill({status:200,headers:{"content-type":asset.mime,"x-content-type-options":"nosniff",
        "content-security-policy":"default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'self'; frame-src 'none'; object-src 'none'; worker-src 'none'; form-action 'self'"},body:Buffer.from(asset.data,"base64")});
     }
     const result=await route.fetch({maxRedirects:0,timeout:spec.timeout_ms});
     const location=result.headers().location;
     if(result.status()>=300&&result.status()<400&&location){
      const destination=new URL(location,r.url());
      if(!permitted(destination.href)){keep(report.blocked,label(destination.href));return route.abort("blockedbyclient");}
     }
     const headers=result.headers();
     delete headers["content-length"];delete headers["content-encoding"];
     const csp="default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'self'; frame-src 'none'; object-src 'none'; worker-src 'none'; form-action 'self'";
     headers["content-security-policy"]=[headers["content-security-policy"],csp].filter(Boolean).join(", ");
     return await route.fulfill({response:result,headers});
    } catch {return route.abort("failed").catch(()=>{})}
  });
  if(ctx.routeWebSocket)await ctx.routeWebSocket(/.*/,ws=>ws.close());
  const page=await ctx.newPage();
  ctx.on("page",p=>{if(p!==page)p.close().catch(()=>{})});
  page.on("console",msg=>keep(report.console,msg.type()+" "+msg.text()));
  page.on("pageerror",e=>keep(report.errors,e.message));
  page.on("dialog",d=>d.dismiss().catch(()=>{}));
  try{
    const response=await page.goto(spec.url,{waitUntil:"domcontentloaded"});
    if(!response?.ok())throw Error("entry failed");
    for(const step of spec.steps){
      const row={op:step.op,ok:false};
      report.steps.push(row);
      const locator=step.selector?page.locator("css="+step.selector):null;
      switch(step.op){
       case "click":await locator.click();break;
       case "fill":
         if(await locator.evaluate(e=>e.type==="password"||e.autocomplete==="one-time-code"))throw Error("use manual login for credentials");
         await locator.fill(step.value);break;
       case "check":await locator.setChecked(step.checked);break;
       case "select":await locator.selectOption({value:step.value});break;
       case "press":await locator.press(step.value);break;
       case "visible":await locator.waitFor({state:"visible"});break;
       case "text":{
        const handle=await locator.elementHandle();
        await page.waitForFunction(({e,value})=>e.textContent.includes(value),{e:handle,value:step.value});
        row.text=(await locator.innerText()).slice(0,2048);
        break;
       }
       case "path":await page.waitForURL(u=>u.origin===spec.origin&&u.pathname===step.value,{waitUntil:"domcontentloaded"});break;
       case "back":await page.goBack({waitUntil:"domcontentloaded"});break;
       default:throw Error("invalid step")
      }
      if(!permitted(page.url()))throw Error("disallowed navigation");
      row.ok=true;row.path=label(page.url());
    }
    report.status="completed";
  } catch(e){
    report.status="failed";
    report.failure=String(e.message).split("\n")[0].slice(0,512);
  }
  if(permitted(page.url())){
    await page.screenshot({path:"view.png",animations:"disabled",mask:[page.locator('input[type=password],input[autocomplete="one-time-code"]')]});
    report.path=label(page.url());
    report.title=(await page.title()).slice(0,512);
    report.text=(await page.locator("body").innerText()).slice(0,8192);
  }
  await ctx.close();
 }finally{await browser.close()}
 process.stdout.write(JSON.stringify(report));
}
main().catch(e=>{process.stderr.write(String(e.message).split("\n")[0].slice(0,512));process.exitCode=1});
