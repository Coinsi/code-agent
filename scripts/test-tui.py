"""Drive the actual alternate-screen UI in ConPTY or an OS pseudoterminal."""
import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import threading
import time

HERE=Path(__file__).resolve().parent
spec=importlib.util.spec_from_file_location("base", HERE/"test-mainstream.py")
base=importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
ESCAPE=re.compile(r"\x1b(?:\][^\x07]*(?:\x07|\x1b\\)|\[[0-?]*[ -/]*[@-~]|[@-Z\\-_])")
WIN=os.name=="nt"


class Terminal:
    def __init__(self,cmd,file):
        self.data=""
        self.file=file
        self.ended=False
        self.at=0
        self.errors=[]
        if WIN:
            import winpty
            self.child=winpty.PtyProcess.spawn(cmd,dimensions=(32,112),backend=winpty.Backend.ConPTY)
            self.write=self.child.write
            self.resize=self.child.setwinsize
            self.read=lambda:self.child.read(16384)
            self.alive=self.child.isalive
        else:
            import pty,fcntl,termios,struct,codecs
            master,slave=pty.openpty()
            def resize(rows,cols):
                fcntl.ioctl(master,termios.TIOCSWINSZ,struct.pack("HHHH",rows,cols,0,0))
            resize(32,112)
            self.master=master
            self.child=subprocess.Popen(cmd,stdin=slave,stdout=slave,stderr=slave,
                close_fds=True,start_new_session=True,env=dict(os.environ,TERM="xterm-256color",LANG="C.UTF-8"))
            os.close(slave)
            decode=codecs.getincrementaldecoder("utf8")(errors="replace")
            self.read=lambda:decode.decode(os.read(master,16384))
            self.write=lambda s:os.write(master,s.encode())
            self.resize=resize
            self.alive=lambda:self.child.poll() is None
        self.thread=threading.Thread(target=self.reader,daemon=True)
        self.thread.start()
    def reader(self):
        try:
            while True:
                d=self.read()
                if d:self.data+=d
                elif not self.alive():break
                else:time.sleep(.02)
        except (EOFError,OSError):
            pass
        except Exception as e:self.errors.append(repr(e))
        finally:self.ended=True
    def visible(self,part,sec=45):
        deadline=time.monotonic()+sec
        while True:
            data=ESCAPE.sub("",self.data[self.at:])
            if part in data:return
            if time.monotonic()>deadline or self.ended:
                raise AssertionError((part,data[-540:],self.ended,self.errors))
            time.sleep(.06)
    def final(self,answer,sec=45):
        # A redraw while the command is being typed still includes the
        # previous status. Require completion after this response's marker.
        deadline=time.monotonic()+sec
        while True:
            data=ESCAPE.sub("",self.data[self.at:])
            seen,sep,rest=data.partition(answer)
            if sep and "已完成" in rest:return
            if time.monotonic()>deadline or self.ended:
                raise AssertionError((answer,"missing final status",data[-500:]))
            time.sleep(.07)
    def send(self,data):
        self.at=len(self.data)
        self.write(data)
    def enter(self,data):
        self.send(data+"\r")
    def exit(self):
        self.send("/exit\r")
        deadline=time.monotonic()+25
        while self.alive() and time.monotonic()<deadline:time.sleep(.1)
        assert not self.alive()
        self.thread.join(4)
        assert not self.errors,self.errors
        assert "panicked at" not in self.data
        status=self.child.exitstatus if WIN else self.child.returncode
        assert status==0,status
    def close(self):
        if WIN:self.child.close(force=True)
        else:
            if self.alive():self.child.terminate();self.child.wait(10)
            os.close(self.master)
        self.file.write_text(ESCAPE.sub("",self.data).replace("\x1b","").replace("\x07","")[-96000:],encoding="utf8")


def main(a):
    binary=a.binary.resolve()
    d=a.evidence.resolve()
    d.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,d,"")
    s.config("patch=true","workspace_write",strict=True)
    args=[str(binary),"--home",str(s.home),"-C",str(s.workspace)]
    results=[]
    with binary.open("rb") as f:
        report={"binary":hashlib.file_digest(f,"sha256").hexdigest(),"terminal":"ConPTY" if WIN else "unix-pty","platform":sys.platform,"tests":results}
    def passed(name):
        print("PASS",name,flush=True)
        results.append(name)
        base.write(d/"result.json",report)
    @contextlib.contextmanager
    def opened(number,default=False):
        t=Terminal(args+([] if default else ["tui"]),d/f"terminal-{number}.txt")
        try:
            t.visible("CodeAgent")
            t.visible("/help")
            yield t
            t.exit()
        finally:t.close()
    try:
        def edit(name):
            return ("edit_file",{"path":name,"operation":"create","text":"TUI_FILE_TEST\n"})
        def answer(request,rid):
            assert "calc.py" in str(request["input"])
            return base.protocol.sse([base.protocol.event("response.created",response={"id":rid}),
               base.protocol.event("response.output_item.done",item={"type":"message","role":"assistant","id":rid+"-message",
                  "content":[{"type":"output_text","text":"TUI_READY_中文"}]}),base.protocol.completed(rid)])
        with opened(1,True) as t:
            t.send("/hel\t")
            t.visible("/help ")
            t.send("\r")
            t.visible("/compact")
            t.resize(12,37)
            time.sleep(.4)
            t.send("/pla\t")
            t.visible("/plan")
            t.send("\r")
            time.sleep(.25)
            t.resize(36,112)
            time.sleep(.35)
            t.enter("/work")
            t.visible("执行")
            passed("interactive default, completion, narrow screen, resize and mode switch")
            t.enter("/file calc.py")
            t.visible("calc.py")
            s.model.steps=[answer]
            sep="\x1b\r"
            if WIN:
                t.send("请查看项目"+sep+"输入历史")
            else:
                t.send("\x1b[200~请查看项目\n输入历史\x1b[201~")
            t.visible("输入历史")
            t.send("\r")
            t.final("TUI_READY_中文")
            assert not s.model.steps and len(s.model.requests)==1
            assert "请查看项目\\n输入历史" in json.dumps(s.model.requests[0]["input"],ensure_ascii=False),str(s.model.requests[0]["input"])[-260:]
            passed("Chinese multiline input, attachment, and response through the real model transport fixture")
            ack=threading.Event()
            s.model.steps=[base.streamed("EARLY_FRAGMENT_首段","_READY_TAIL",lambda:ack.wait(22))]
            t.enter("Show text while receiving")
            try:
                t.visible("EARLY_FRAGMENT_首段",18)
                assert "_READY_TAIL" not in t.data[t.at:]
            finally:ack.set()
            t.final("_READY_TAIL")
            passed("live streamed message displayed by the TUI before the final chunk is released")
            gate=threading.Event()
            s.model.steps=[base.streamed("DRAFT_START","_FINISH",lambda:gate.wait(38)),"FOLLOWUP_ACCEPTED"]
            t.enter("Queue test")
            try:
                t.visible("DRAFT_START",30)
                t.enter("/queue 不要执行这一条")
                t.visible("排队第 1 位",12)
                t.enter("/queue 核对上一条结果")
                t.visible("排队第 2 位",12)
                t.enter("/unqueue 1")
                t.visible("已移出队列",12)
            finally:gate.set()
            t.final("FOLLOWUP_ACCEPTED")
            request=json.dumps(s.model.requests[-1]["input"],ensure_ascii=False)
            assert not s.model.steps and "核对上一条结果" in request and "不要执行这一条" not in request
            passed("queue during streamed output, withdraw item one and start the second as its own turn")
            hold=threading.Event()
            def streamed_edit(request,rid):
                stream=base.streamed("PAUSE_START","_END",lambda:hold.wait(50))(request,rid)
                yield next(stream)
                result=next(stream)
                done=base.protocol.sse([base.protocol.completed(rid)])
                assert result.endswith(done)
                tool={"type":"function_call","name":"read_file","arguments":json.dumps({"path":"calc.py"}),"call_id":"read"+rid}
                yield result[:-len(done)]+base.protocol.sse([base.protocol.event("response.output_item.done",item=tool,output_index=1)])+done
            s.model.steps=[streamed_edit,edit("rejected-again.txt"),"HELD_AFTER_DECLINE"]
            t.enter("Test held followups")
            try:
                t.visible("PAUSE_START")
                t.enter("/queue 取回草稿不要执行")
                t.visible("排队第 1 位")
                t.enter("/new")
                t.visible("/help")
                t.enter("/runs")
                t.visible("/runs 序号")
                t.enter("/runs 1")
                t.visible("PAUSE_START")
                t.visible("Test held followups")
            finally:hold.set()
            t.visible("只允许此次操作")
            t.enter("n")
            t.visible("HELD_AFTER_DECLINE")
            t.visible("排队的输入已暂停")
            t.enter("/new")
            t.visible("/help")
            t.enter("/runs")
            t.visible("已暂停 1 条")
            t.enter("/runs 1")
            t.visible("排队内容已暂停")
            t.enter("/queue")
            t.visible("取回草稿不要执行")
            t.enter("/unqueue 1")
            t.visible("已移出队列")
            assert not (s.workspace/"rejected-again.txt").exists()
            assert not s.model.steps and "取回草稿不要执行" not in str(s.model.requests[-1])
            passed("return during streaming and recover paused queue after a rejected edit")
            t.enter("/budget 9000 3")
            t.visible("9000 tokens")
            t.enter("/only-edit declined.txt")
            t.visible("下次执行仅改")
            t.enter("/new")
            t.visible("/help")
            t.enter("/only-edit separate.txt")
            t.visible("下次执行仅改 · separate.txt")
            t.enter("/runs")
            t.visible("/runs 序号")
            t.enter("/runs 1")
            t.visible("下次执行仅改 · declined.txt")
            t.visible("9000 tokens")
            passed("per-thread file restrictions and shared budgets survive switching conversations")
            s.model.steps=[edit("denied-by-scope.txt"),edit("declined.txt"),"TUI_NO"]
            t.enter("Decline proposal")
            t.visible("只允许此次操作")
            t.visible("+TUI_FILE_TEST")
            t.enter("n")
            t.final("TUI_NO")
            assert not (s.workspace/"declined.txt").exists() and not (s.workspace/"denied-by-scope.txt").exists()
            assert "edit_scope_denied" in str(s.model.requests[-2])
            passed("TUI file allowlist denies unrelated file and expires after the selected work turn")
            s.model.steps=[edit("granted.txt"),"TUI_YES"]
            t.enter("Accept proposal")
            t.visible("只允许此次操作")
            t.enter("y")
            t.final("TUI_YES")
            assert (s.workspace/"granted.txt").read_text()=="TUI_FILE_TEST\n"
            passed("budget, unified diff, denial and one-use approval, actual file result")
            t.enter("/sessions")
            t.visible("请查看项目")
            t.enter("/rename 终端验证")
            t.visible("已更新会话")
        s.invoke("exec","password=discard-me-fixture","--format","json",steps=["complete"])
        with opened(2) as t:
            t.send("\x1b[A")
            t.visible("Accept proposal")
            assert "discard-me-fixture" not in t.data
            t.send("\x03")
            time.sleep(.3)
            t.enter("/sessions 终端验证")
            t.visible("终端验证")
            t.enter("/resume 1")
            t.visible("TUI_YES")
            t.enter("/stats")
            t.visible("已知用量")
            t.send("\x1b")
            time.sleep(.4)
            t.enter("/new")
            t.visible("/help")
        passed("normal exit, cross-restart non-secret history, search, selection and stats")
        mod=importlib.util.spec_from_file_location("latency",HERE/"test-latency.py")
        latency=importlib.util.module_from_spec(mod)
        mod.loader.exec_module(latency)
        tid,_=latency.seed(s,123,89)
        with opened(3) as t:
            t.enter("/sessions 本地会话")
            t.visible("/more 加载更多会话")
            t.enter("/more")
            t.visible("123  ")
            t.enter("/resume "+tid)
            t.visible("answer 89 completed")
            t.enter("/earlier")
            t.visible("answer 57 completed")
            t.visible("还剩 50 条早期消息")
            t.enter("/earlier")
            t.visible("answer 25 completed")
            t.visible("还剩 0 条早期消息")
            t.send("\x1b")
            time.sleep(.35)
        passed("page through over 100 sessions and earlier stable timeline pages in a real PTY")
    finally:
        s.server.shutdown()
        s.server.server_close()


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    main(p.parse_args())
