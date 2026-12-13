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
const [, , dir,executablePath, code, color] = process.argv;
(async()=>{
 const browser=await chromium.launch({headless:true,executablePath,args:["--disable-background-networking","--no-first-run"]});
 try{
  const page=await browser.newPage({viewport:{width:768,height:432},locale:"zh-CN"});
  await page.route("**/*",r=>r.abort());
  await page.setContent('<html><meta charset="utf-8"><style>body{margin:0;font:32px Arial;display:grid;height:100vh;place-items:center;background:#eef0f1}section{padding:32px;background:white;border:1px solid #b0b6b8;box-shadow:0px 2px 6px #dce0e3;border-radius:18px;width:580px}header{display:flex;gap:20px;align-items:center;color:#525a62}i{width:54px;height:54px;background:'+color+';border-radius:50%}strong{display:block;font-size:110px;margin:30px 0 10px;letter-spacing:8px;text-align:center;color:#25333d}</style><section><header><i></i>BUILD NUMBER</header><strong>'+code+'</strong></section></html>');
  await page.screenshot({path:path.join(dir,"screen.png")});
 } finally {await browser.close();}
})().catch(e=>{console.error(e.message);process.exitCode=1;});
