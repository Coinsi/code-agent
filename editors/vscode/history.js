"use strict";
// Native VS Code tree and read-only plain-text documents. No workspace
// scripts, HTML, command URIs or other extension-provided actions are run.
const vscode=require("vscode");
const path=require("node:path");
const fs=require("node:fs");
const {randomUUID}=require("node:crypto");
const {Client}=require("./client");
const zh=vscode.env.language.toLowerCase().startsWith("zh");
const label=(cn,en)=>zh?cn:en;
const folders=()=>vscode.workspace.workspaceFolders?.filter(f=>f.uri.scheme==="file")||[];

// Never take the executable, weights, permission flag or enable switch
// from workspace settings, even after workspace trust has been granted.
function machine(key,fallback){
  const setting=vscode.workspace.getConfiguration("codeagent").inspect(key);
  return setting?.globalValue??fallback;
}
function localModel(){
  const mode=machine("local.mode","configured");
  if(mode==="configured")return undefined;
  if(mode!=="gguf")throw new Error(label("未知的模型模式。","Unknown local model mode."));
  return Object.fromEntries(["server","model","projector","device","context","reasoningBudget","edit"].map(key=>[key,machine("local."+key)]));
}

function executable(){
  const value=machine("executable","codeagent").trim();
  if(path.isAbsolute(value))return value;
  if(!/^[\w.-]+$/.test(value)||value.startsWith("."))throw new Error(label("请配置程序绝对路径。","Configure an absolute binary path."));
  const name=process.platform==="win32"&&!value.toLowerCase().endsWith(".exe")?value+".exe":value;
  for(const entry of (process.env.PATH||"").split(path.delimiter)){
    const root=entry.replace(/^"(.*)"$/,"$1");
    if(!path.isAbsolute(root))continue;
    const file=path.join(root,name);
    try{
      fs.accessSync(file,fs.constants.X_OK);
      if(fs.statSync(file).isFile())return file;
    }catch{}
  }
  throw new Error(label("在设置中指定 codeagent.executable 绝对路径后刷新。","Set the absolute codeagent.executable path and refresh."));
}

function create(context,continueThread,showOutput) {
  const valid=new WeakSet();
  const snapshots=new Map();
  const changes=new vscode.EventEmitter();
  let archived=false;
  const disposable=(...entries)=>context.subscriptions.push(...entries);
  const withClient=async(folder,work)=>{
    if(!vscode.workspace.isTrusted||!folders().some(v=>v.uri.toString()===folder.uri.toString()))
      throw new Error(label("请先打开原来的可信工作区。","Open the trusted source workspace first."));
    const client=new Client(executable(),folder.uri.fsPath);
    try{await client.hello();return await work(client);}
    finally{await client.close();}
  };
  const item=(title,type,fields,icon,command)=>{
    const node=new vscode.TreeItem(title,type==="folder"||type==="page"?vscode.TreeItemCollapsibleState.Collapsed:vscode.TreeItemCollapsibleState.None);
    Object.assign(node,{contextValue:"codeagent."+type,...fields});
    node.iconPath=new vscode.ThemeIcon(icon);
    if(command)node.command={command:"codeagent."+command,title,arguments:[node]};
    valid.add(node);
    return node;
  };
  const refresh=()=>changes.fire(undefined);
  const provider={
    onDidChangeTreeData:changes.event,
    getTreeItem:node=>node,
    async getChildren(parent){
      if(!vscode.workspace.isTrusted)return [];
      if(parent&&!valid.has(parent))return [];
      const all=folders();
      if(!parent&&all.length!==1)return all.map(f=>item(f.name,"folder",{folder:f},"folder"));
      if(parent&&!["codeagent.folder","codeagent.page"].includes(parent.contextValue))return [];
      const folder=parent?.folder||all[0];
      const offset=parent?.offset||0;
      const mode=archived;
      if(!folder)return [];
      try{
        const sessions=await withClient(folder,c=>c.request("session.list",{archived:mode,limit:41,offset}));
        if(mode!==archived)return [];
        const nodes=sessions.slice(0,40).map(row=>{
          const title=row.title||row.id.slice(0,12);
          const node=item(title,"thread",{folder,thread:row.id,archived:mode},"comment","openHistory");
          node.description=new Date(row.modified_ms).toLocaleString();
          node.tooltip=title+"\n"+folder.name+" · "+row.id;
          return node;
        });
        if(sessions.length>40)nodes.push(item(label("更多会话","More sessions"),"page",{folder,offset:offset+40},"chevron-down"));
        if(!nodes.length)nodes.push(item(mode?label("没有归档会话","No archived sessions"):label("暂无会话","No sessions yet"),"empty",{folder},"info"));
        return nodes;
      }catch(e){
        return [item(String(e.message||e).slice(0,300),"error",{folder},"warning","refresh")];
      }
    },
  };
  const tree=vscode.window.createTreeView("codeagent.history",{treeDataProvider:provider,showCollapseAll:true});
  const render=async(node,previous)=>{
    if(!valid.has(node)||node.contextValue!=="codeagent.thread")return;
    const params={id:node.thread,timeline:true,limit:80};
    if(previous)Object.assign(params,{before:previous.before,revision:previous.revision});
    const page=await withClient(node.folder,c=>c.request("session.history",params));
    const lang=label("消息","messages");
    const id=randomUUID();
    const title=node.thread.slice(0,8)+" · "+lang+" "+(page.before+1)+"–"+(page.before+page.messages.length);
    const uri=vscode.Uri.from({scheme:"codeagent-history",path:"/"+id+"/"+title+".txt"});
    const roles={user:label("你","You"),assistant:"CodeAgent",notice:label("记录","Notice")};
    const text=[node.label,node.thread,...page.messages.map(m=>(roles[m.role]||"")+"  ───\n"+m.text)].join("\n\n");
    const key=uri.toString();
    snapshots.set(key,{node,text,before:page.before,revision:page.revision});
    try{
      const doc=await vscode.workspace.openTextDocument(uri);
      await vscode.window.showTextDocument(doc,{preview:true,viewColumn:vscode.ViewColumn.Beside});
      return doc;
    }catch(e){snapshots.delete(key);throw e;}
  };
  const active=()=>snapshots.get(vscode.window.activeTextEditor?.document.uri.toString());
  const sync=()=>vscode.commands.executeCommand("setContext","codeagent.hasEarlier",!!active()?.before);
  void vscode.commands.executeCommand("setContext","codeagent.showArchived",false);
  const commands={
    refresh,showOutput,
    toggleArchived:()=>{archived=!archived;void vscode.commands.executeCommand("setContext","codeagent.showArchived",archived);tree.description=archived?label("归档","Archived"):undefined;refresh();},
    openHistory:node=>render(node),
    openEarlier:()=>{const snap=active();if(snap?.before)return render(snap.node,snap);},
    continueThread:node=>{
      node=node||active()?.node;
      if(valid.has(node)&&node.thread&&!node.archived&&folders().includes(node.folder))return continueThread(node);
    },
  };
  for(const [name,fn] of Object.entries(commands)){
    disposable(vscode.commands.registerCommand("codeagent."+name,async(...args)=>{
      try{return await fn(...args);}
      catch(e){void vscode.window.showErrorMessage("CodeAgent · "+e.message);throw e;}
    }));
  }
  disposable(tree,changes,
    vscode.workspace.registerTextDocumentContentProvider("codeagent-history",{provideTextDocumentContent:uri=>snapshots.get(uri.toString())?.text}),
    vscode.window.onDidChangeActiveTextEditor(sync),
    vscode.workspace.onDidCloseTextDocument(doc=>snapshots.delete(doc.uri.toString())),
    vscode.workspace.onDidChangeWorkspaceFolders(refresh),
    vscode.workspace.onDidChangeConfiguration(e=>{if(e.affectsConfiguration("codeagent.executable"))refresh();}),
    {dispose(){snapshots.clear();}}
  );
  return {refresh,provider};
}

module.exports={create,executable,localModel};
