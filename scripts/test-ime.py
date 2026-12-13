"""Real IBus / libpinyin, GTK VTE and product TUI, only in the disposable Xvfb test container."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import time

def check(binary,out):
    assert Path("/.dockerenv").exists() and os.geteuid()!=0
    assert os.environ.get("CODEAGENT_ISOLATED_XVFB")=="1" and os.environ["DISPLAY"].startswith(":")
    assert set(os.listdir("/sys/class/net"))=={"lo"}
    assert os.environ["GTK_IM_MODULE"]=="ibus"
    import gi
    gi.require_version("Gtk","3.0")
    gi.require_version("Gdk","3.0")
    gi.require_version("Vte","2.91")
    from gi.repository import Gdk, GLib, Gtk, Vte, Pango
    spec=importlib.util.spec_from_file_location("base",Path(__file__).with_name("test-mainstream.py"))
    base=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(base)
    out.mkdir(parents=True,exist_ok=False)
    s=base.Suite(binary,out,"")
    s.config("patch=true","workspace_write",strict=True)
    args=[str(binary),"--home",str(s.home),"-C",str(s.workspace),"tui"]
    win=Gtk.Window(title="CodeAgent Input Test")
    terminal=Vte.Terminal()
    terminal.set_font(Pango.FontDescription("DejaVu Sans Mono 13"))
    terminal.set_size(105,31)
    win.add(terminal)
    win.set_default_size(1150,750)
    win.move(35,20)
    win.show_all()
    terminal.grab_focus()
    status=[]
    terminal.connect("child-exited",lambda _,code:status.append(code))
    with binary.open("rb") as f:
        report={"schema":1,"binary_sha256":hashlib.file_digest(f,"sha256").hexdigest(),
                "ime":"libpinyin","terminal":"gtk3-vte","model":"scripted","tests":[]}
    def cmd(*args):
        return subprocess.check_output(args,timeout=15,text=True).strip()
    def wait(seconds):
        end=time.monotonic()+seconds
        while time.monotonic()<end:
            while Gtk.events_pending():Gtk.main_iteration_do(False)
            time.sleep(.009)
    def until(fn,seconds=16):
        end=time.monotonic()+seconds
        while not fn():
            wait(.08)
            if time.monotonic()>=end:raise RuntimeError("terminal condition timeout")
    def text():return terminal.get_text(None,None)[0]
    def shot(name):
        wait(.3)
        cmd("import","-window","root",str(out/(name+".png")))
    def keys(*items):
        cmd("xdotool","key","--delay","98",*items)
        wait(.4)
    def passed(label):
        print("PASS",label,flush=True)
        report["tests"].append(label)
        base.write(out/"ime.json",report)
    try:
        ok,pid=terminal.spawn_sync(Vte.PtyFlags.DEFAULT,str(s.workspace),args,None,GLib.SpawnFlags.DEFAULT,None,None,None)
        assert ok
        until(lambda:"/help" in text())
        xid=win.get_window().get_xid()
        cmd("xdotool","windowfocus",str(xid))
        wait(.3)
        before=cmd("ibus","engine")
        if before!="libpinyin":
            with subprocess.Popen(["ibus","engine","libpinyin"]) as change:
                until(lambda:change.poll() is not None,22)
        wait(.5)
        engine=cmd("ibus","engine")
        print("IME engine",before,"->",engine,flush=True)
        assert engine=="libpinyin"
        report["versions"]=cmd("dpkg-query","-W","ibus","ibus-libpinyin","libvte-2.91-0")
        s.model.steps=["IME_REPLY_完成"]
        keys(*"zhongwen")
        shot("candidates")
        assert not s.model.requests
        keys("space")
        shot("committed")
        until(lambda:"中文" in text(),5)
        assert "zhongwen" not in text() and not s.model.requests
        passed("real Pinyin preedit and space to select Chinese without submitting the turn")
        keys(*"shuru")
        keys("Escape")
        shot("cancelled")
        assert "中文" in text() and "shuru" not in text() and "输入" not in text().split("中文")[-1].split("\n")[0]
        assert not s.model.requests
        passed("cancelling a second composition keeps the committed prefix and sends nothing")
        # Passing through paste never requires an input method or engine switch.
        wait(.3)
        clipboard=Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD)
        clipboard.set_text("路径：目录/工具.py\n版本 Ω42",-1)
        terminal.paste_clipboard()
        until(lambda:"版本 Ω42" in text())
        win.resize(362,344)
        wait(.8)
        assert terminal.get_column_count()<45,terminal.get_column_count()
        report["narrow_columns"]=terminal.get_column_count()
        shot("narrow")
        win.resize(1150,750)
        until(lambda:terminal.get_column_count()>90 and "版本 Ω42" in text())
        assert not s.model.requests
        passed("bracketed clipboard paste and narrow window resize with no premature submit")
        keys("Return")
        until(lambda:"IME_REPLY_完成" in text(),34)
        assert len(s.model.requests)==1 and not s.model.steps
        request=json.dumps(s.model.requests[0]["input"],ensure_ascii=False)
        assert "中文路径：目录/工具.py\\n版本 Ω42" in request and "zhongwen" not in request,request[-310:]
        shot("answered")
        passed("one Enter produces exactly one request with the committed Unicode text and newline")
        keys("ctrl+d")
        until(lambda:bool(status))
        assert status==[0],status
        passed("terminal exits with status zero after the confirmed reply")
    except Exception:
        print("terminal screen",text()[-520:],flush=True)
        shot("failure")
        raise
    finally:
        win.destroy()
        s.server.shutdown()
        s.server.server_close()

if __name__=="__main__":
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--evidence",type=Path,required=True)
    a=p.parse_args()
    check(a.binary.resolve(),a.evidence.resolve())
