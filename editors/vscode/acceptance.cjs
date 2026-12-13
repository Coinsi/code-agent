const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const vscode = require("vscode");

async function check() {
    const extension = vscode.extensions.getExtension("codeagent-local.codeagent-local");
    assert.ok(extension, "extension discovered");
    const api=await extension.activate();
    const commands = await vscode.commands.getCommands(true);
    for (const name of ["ask","plan","review","resume","sessions","compact","diagnose","steer","cancel","refresh","openHistory","showOutput","toggleArchived","continueThread","openEarlier"]) assert.ok(commands.includes("codeagent." + name));
    const workspace = vscode.workspace.workspaceFolders[0].uri.fsPath;
    if(process.env.CA_TEST_MANAGED){
        assert.ok(path.relative(process.env.CA_TEST_EXTENSIONS,extension.extensionPath).split(path.sep)[0]!=="..");
        const source=await vscode.workspace.openTextDocument(vscode.Uri.file(path.join(workspace,"calc.py")));
        const editor=await vscode.window.showTextDocument(source);
        editor.selection=new vscode.Selection(new vscode.Position(1,0),new vscode.Position(1,16));
        const diagnostics=vscode.languages.createDiagnosticCollection("gguf-check");
        diagnostics.set(source.uri,[new vscode.Diagnostic(editor.selection,"Subtraction is wrong here. Addition is required.",vscode.DiagnosticSeverity.Error)]);
        try{
          const result=await vscode.commands.executeCommand("codeagent.diagnose");
          assert.ok(result?.thread_id&&result.status==="completed"&&result.message.length);
          const sessions=await api.history.getChildren();
          const node=sessions.find(r=>r.thread===result.thread_id);
          assert.ok(node);
          const record=await vscode.commands.executeCommand("codeagent.openHistory",node);
          assert.ok(record.getText().includes(result.message.slice(0,30)));
          await fs.writeFile(path.join(path.dirname(workspace),"editor-local.json"),JSON.stringify({
            installed:extension.extensionPath,thread_id:result.thread_id,message:result.message,
            usage:result.usage,status:result.status,history:true}));
        }finally{diagnostics.dispose();}
        return;
    }
    await vscode.commands.executeCommand("codeagent.review");
    const doc = vscode.workspace.textDocuments.find(d => d.languageId === "markdown" && d.getText() === "EDITOR_REVIEW_RESULT");
    assert.ok(doc, "response document opened");
    assert.equal(doc.languageId, "markdown");
    assert.equal(doc.getText(), "EDITOR_REVIEW_RESULT");
    const original=await vscode.workspace.openTextDocument(vscode.Uri.file(path.join(workspace,"unicode.txt")));
    const editor=await vscode.window.showTextDocument(original);
    editor.selection=new vscode.Selection(new vscode.Position(1,1),new vscode.Position(1,5));
    assert.equal(original.getText(editor.selection),"二行🔎");
    const diagnostics=vscode.languages.createDiagnosticCollection("offline-fixture");
    diagnostics.set(original.uri,[new vscode.Diagnostic(editor.selection,"EDITOR_DIAGNOSTIC",vscode.DiagnosticSeverity.Warning)]);
    const answer=await vscode.commands.executeCommand("codeagent.diagnose");
    diagnostics.dispose();
    assert.equal(answer.message,"EDITOR_DIAG_RESULT");
    await api.showProposal({path:"calc.py",preview:{original:"return 1\n",modified:"return 2\n"}});
    const snapshots=vscode.workspace.textDocuments.filter(d=>d.uri.scheme==="codeagent-preview");
    assert.ok(snapshots.some(d=>d.getText()==="return 1\n")&&snapshots.some(d=>d.getText()==="return 2\n"));
    let archived=false;
    const sessions=await api.history.getChildren();
    const thread=sessions.find(row=>row.thread===answer.thread_id);
    assert.ok(thread,JSON.stringify(sessions.map(r=>r.label)));
    const history=await vscode.commands.executeCommand("codeagent.openHistory",thread);
    assert.equal(history.uri.scheme,"codeagent-history");
    assert.ok(history.getText().includes("EDITOR_DIAG_RESULT"));
    assert.equal(history.languageId,"plaintext");
    if(process.env.CA_TEST_EXTENSIONS){
        assert.ok(path.relative(process.env.CA_TEST_EXTENSIONS,extension.extensionPath).split(path.sep)[0]!=="..");
        await vscode.commands.executeCommand("codeagent.toggleArchived");
        const rows=await api.history.getChildren();
        const other=rows.find(r=>r.thread&&r.archived);
        assert.ok(other);
        const past=await vscode.commands.executeCommand("codeagent.openHistory",other);
        assert.ok(past.getText().includes("SEPARATE_SESSION")&&!past.getText().includes("EDITOR_DIAG_RESULT"));
        archived=true;
    }
    await fs.writeFile(path.join(path.dirname(workspace),"editor-result.json"),
        JSON.stringify({extension:extension.id, workspace, command:"codeagent.review", result:doc.getText(),diagnostics:answer.message,diff:true,installed:extension.extensionPath,history:true,archived}));
}

async function run() {
    try { await check(); }
    catch (error) {
        const workspace = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
        if (workspace) await fs.writeFile(path.join(path.dirname(workspace),"editor-error.txt"), String(error.stack || error));
        throw error;
    }
}

module.exports = { run };

