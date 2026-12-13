"use strict";
const vscode=require("vscode");
const path=require("node:path");
const {randomUUID}=require("node:crypto");
const {Client}=require("./client");
const sidebar=require("./history");
let history;
const zh=vscode.env.language.toLowerCase().startsWith("zh");
const label=(cn,en)=>zh?cn:en;
const virtual=new Map();
let running;
let output;

function snapshotUri(file,text) {
  const uri=vscode.Uri.from({scheme:"codeagent-preview",path:"/"+randomUUID()+"/"+path.basename(file)});
  virtual.set(uri.toString(),text);
  return uri;
}
async function showProposal(file) {
  if(!file.preview){
    const doc=await vscode.workspace.openTextDocument({language:"diff",content:file.unified||JSON.stringify(file,null,2)});
    await vscode.window.showTextDocument(doc,{preview:true,viewColumn:vscode.ViewColumn.Beside});
    return;
  }
  const a=snapshotUri(file.path,file.preview.original);
  const b=snapshotUri(file.path,file.preview.modified);
  await vscode.commands.executeCommand("vscode.diff",a,b,"CodeAgent · "+file.path,{preview:true,viewColumn:vscode.ViewColumn.Beside});
}
async function interactive(request,abort){
  const d=request.data;
  if(request.kind==="approval"){
    const approve=label("允许一次","Allow once"),deny=label("拒绝","Deny");
    const proposals=d.proposed||[];
    if(proposals.length)await showProposal(proposals[0]);
    const details=JSON.stringify({...d,proposed:proposals.map(f=>({path:f.path,before:f.before,after:f.after}))},null,2);
    output.appendLine(details);
    while(!abort.signal.aborted){
      const affected=proposals.map(p=>p.path).join(", ");
      const inspect=label("查看差异","View changes");
      const buttons=proposals.length?[inspect,approve,deny]:[approve,deny];
      const message=label("允许 CodeAgent 执行此次操作？","Allow this CodeAgent operation?");
      const selected=await vscode.window.showWarningMessage(message,{modal:true,
        detail:[d.worktree,d.workspace,affected,details.slice(0,2200),details.length>2200?label("完整参数见 CodeAgent 输出。","See CodeAgent output for full parameters."):""].filter(Boolean).join("\n")},...buttons);
      if(selected!==inspect)return selected===approve?"yes":"no";
      const file=await vscode.window.showQuickPick(proposals.map(f=>({label:f.path,file:f})),{title:inspect});
      if(file)await showProposal(file.file);
    }
    return null;
  }
  const title=d.question||d.header||"CodeAgent";
  if(d.options?.length){
    const other=label("其他回答…","Other…");
    const options=d.options.map(o=>({label:o.label,description:o.description}));
    if(d.is_other)options.push({label:other,isOther:true});
    const picked=await vscode.window.showQuickPick(options,{title,ignoreFocusOut:true});
    if(!picked||!picked.isOther)return picked?.label;
  }
  return vscode.window.showInputBox({prompt:title,ignoreFocusOut:true});
}
function getFolder(editor) {
  return (editor&&vscode.workspace.getWorkspaceFolder(editor.document.uri))
    ||(vscode.workspace.workspaceFolders?.length===1?vscode.workspace.workspaceFolders[0]:null);
}
async function reference(client,folder,editor,diagnostics=false){
  const doc=editor.document;
  if(doc.isDirty||doc.uri.scheme!=="file")throw new Error(label("请先保存当前文件。","Save this document before sharing it."));
  const rel=path.relative(folder.uri.fsPath,doc.uri.fsPath);
  const version=doc.version;
  const selection=editor.selection;
  const file=await client.request("preview",{path:rel});
  if(file.kind!=="text"||doc.isDirty||doc.version!==version||file.text.replace(/\r\n/g,"\n")!==doc.getText().replace(/\r\n/g,"\n"))
    throw new Error(label("文件已变化，请核对后再试。","Document changed or mismatched. Review before continuing."));
  const ref={path:rel,sha256:file.sha256};
  if(!selection.isEmpty){
    if(Buffer.byteLength(doc.getText(selection))>65536)throw new Error(label("选区上限为 64 KiB。","Select at most 64 KiB."));
    Object.assign(ref,{start:selection.start.line+1,end:selection.end.line+1,start_character:selection.start.character,end_character:selection.end.character});
  }
  if(diagnostics){
    const all=vscode.languages.getDiagnostics(doc.uri);
    ref.diagnostics=all.filter(x=>selection.isEmpty||selection.intersection(x.range)).slice(0,48).map(d=>({
      severity:["error","warning","information","hint"][d.severity]||"information",
      line:d.range.start.line+1,character:d.range.start.character,message:d.message.slice(0,900)
    }));
    if(!ref.diagnostics.length)throw new Error(label("当前文件或选区没有诊断。","No diagnostics in this file or selection."));
  }
  return ref;
}
async function execute(action,providedPrompt,selected){
  if(!vscode.workspace.isTrusted)throw new Error(label("请先确认工作区可信。","A trusted workspace is required."));
  if(action==="cancel"){running?.abort.abort();return;}
  if(action==="steer"){
    const task=running;
    if(!task?.id)throw new Error(label("没有运行中的任务。","No active run."));
    const prompt=await vscode.window.showInputBox({prompt:label("向正在执行的任务补充要求","Steer the active turn")});
    if(prompt?.trim())await task.client.steer(task.id,prompt);
    return;
  }
  if(running)throw new Error(label("请等待当前任务完成，或使用取消和补充要求命令。","Another turn is active. Cancel or steer it first."));
  const editor=vscode.window.activeTextEditor;
  const folder=selected?.folder||getFolder(editor)||await vscode.window.showWorkspaceFolderPick();
  if(!folder||folder.uri.scheme!=="file")throw new Error(label("请选择本地工作区。","Choose a local workspace folder."));
  const binary=sidebar.executable();
  let client;
  const abort=new AbortController();
  if(running)throw new Error(label("已有任务在运行。","A task is already running."));
  const task=running={abort};
  try{
    const params={mode:({review:"review",plan:"plan",compact:"compact",diagnose:"investigate"})[action]||"work"};
    if(action==="resume"||action==="compact")params.session=selected?.thread||"last";
    if(action==="sessions"){
      const recent=new Client(binary,folder.uri.fsPath);
      let sessions;
      try{await recent.hello();sessions=await recent.request("session.list");}
      finally{await recent.close();}
      const choice=await vscode.window.showQuickPick(sessions.map(s=>({label:s.title||s.id,description:s.id})),{title:label("选择要继续的会话","Select a conversation to continue")});
      if(!choice)return;
      params.session=choice.description;
    }
    if(action==="compact")params.prompt="";
    else if(action==="review")params.prompt=label("审查当前变更，说明问题、位置和依据。","Review the current changes with evidence and locations.");
    else if(action==="diagnose")params.prompt=label("根据选定的代码和诊断分析问题，给出修改建议。","Investigate these diagnostics and propose a fix.");
    else{
      params.prompt=providedPrompt||await vscode.window.showInputBox({prompt:action==="plan"?label("需要规划哪些改动？","What change should CodeAgent plan?"):label("需要完成什么任务？","What should CodeAgent work on?"),ignoreFocusOut:true});
      if(!params.prompt?.trim())return;
    }
    const local=!selected&&editor&&vscode.workspace.getWorkspaceFolder(editor.document.uri)?.uri.toString()===folder.uri.toString();
    if(action==="diagnose"&&!local)throw new Error(label("请选择项目内文件。","Open a project file."));
    const attach=!["review","compact"].includes(action)&&local;
    const selectedAtSend=attach&&{version:editor.document.version,selection:editor.selection};
    const managed=sidebar.localModel();
    return await vscode.window.withProgress({location:vscode.ProgressLocation.Notification,title:"CodeAgent",cancellable:true},async(progress,cancel)=>{
      const sub=cancel.onCancellationRequested(()=>abort.abort());
      if(cancel.isCancellationRequested)abort.abort();
      try {
        if(abort.signal.aborted)return;
        if(managed)progress.report({message:label("正在校验本机模型并启动服务…","Loading the local model…")});
        client=task.client=new Client(binary,folder.uri.fsPath,{local:managed});
        const stopStartup=()=>{if(!task.id)void client.close();};
        abort.signal.addEventListener("abort",stopStartup,{once:true});
        try{
          await client.hello();
          if(attach){
            if(editor.document.version!==selectedAtSend.version||!editor.selection.isEqual(selectedAtSend.selection))
              throw new Error(label("等待期间文件或选区已变化，请重新确认。","The document or selection has changed. Confirm it again."));
            params.references=[await reference(client,folder,editor,action==="diagnose")];
          }
        }catch(e){
          if(abort.signal.aborted)return;
          throw e;
        }finally{abort.signal.removeEventListener("abort",stopStartup);}
        if(abort.signal.aborted)return;
        progress.report({message:managed?label("本机模型","Local GGUF"):params.mode});
        output.appendLine("\nCodeAgent · "+params.mode+" · "+folder.name+(managed?" · GGUF":""));
        const result=await client.run(params,{
          signal:abort.signal,onStart:run=>{task.id=run.id;},
          onGap:()=>output.appendLine(label("部分事件已过期，可从会话记录恢复。","Event buffer advanced. Use session history to recover.")),
          onEvent:e=>{
            if(e.thread_id&&!task.thread){task.thread=e.thread_id;output.appendLine("Thread "+task.thread);}
            if(e.kind==="upstream.agent_message_content_delta"||e.kind==="upstream.agent_message_delta")output.append(e.data.delta||"");
            if(e.kind==="tool.started"||e.kind==="upstream.dynamic_tool_call_request"){
              progress.report({message:e.data.tool});output.appendLine("\n"+e.data.tool);
            }
          },
          onInput:request=>interactive(request,abort)
        });
        if(abort.signal.aborted||result.status==="cancelled")return;
        if(result.status!=="completed")throw new Error(result.error?.message||result.status);
        const doc=await vscode.workspace.openTextDocument({content:result.message||label("任务已完成。","Turn complete."),language:"markdown"});
        await vscode.window.showTextDocument(doc,{preview:true,viewColumn:vscode.ViewColumn.Beside});
        return result;
      }finally{sub.dispose();}
    });
  }finally{
    if(task===running)running=undefined;
    history?.refresh();
    if(client)await client.close();
  }
}
function activate(context){
  output=vscode.window.createOutputChannel("CodeAgent");
  history=sidebar.create(context,node=>execute("resume",null,node),()=>output.show(true));
  context.subscriptions.push(output,vscode.workspace.registerTextDocumentContentProvider("codeagent-preview",{
    provideTextDocumentContent:uri=>virtual.get(uri.toString())||""
  }),vscode.workspace.onDidCloseTextDocument(d=>virtual.delete(d.uri.toString())));
  for(const action of ["ask","plan","review","resume","sessions","diagnose","steer","cancel","compact"]){
    context.subscriptions.push(vscode.commands.registerCommand("codeagent."+action,async()=>{
      try{return await execute(action);}
      catch(e){
        if(e instanceof vscode.CancellationError)return;
        void vscode.window.showErrorMessage("CodeAgent · "+e.message);
        throw e;
      }
    }));
  }
  return {reference,showProposal,history:history.provider};
}
function deactivate(){running?.abort.abort();virtual.clear();}
module.exports={activate,deactivate,execute};

