"""Keep bounded tails of child streams, including while a test is timing out."""
import subprocess,threading,collections
def bounded(cmd,*,data,cwd=None,timeout,limit=8192):
    buffers=[collections.deque(maxlen=4),collections.deque(maxlen=4)]
    failed=[]
    def receive(pipe,tail):
        try:
            while chunk:=pipe.read1(limit):
                if tail and len(tail[-1])<limit:
                    chunk=tail.pop()+chunk
                tail.extend(chunk[i:i+limit]for i in range(0,len(chunk),limit))
        except OSError as exc:failed.append(exc)
        finally:pipe.close()
    def transmit(pipe):
        try:pipe.write(data)
        except BrokenPipeError:pass
        finally:
            try:pipe.close()
            except BrokenPipeError:pass
    with subprocess.Popen(cmd,cwd=cwd,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE) as proc:
        threads=[threading.Thread(target=receive,args=(pipe,tail),daemon=True) for pipe,tail in zip((proc.stdout,proc.stderr),buffers)]
        threads.append(threading.Thread(target=transmit,args=(proc.stdin,),daemon=True))
        for th in threads:th.start()
        try:proc.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            proc.kill();proc.wait(8);raise
        finally:
            for th in threads:th.join(2)
        if any(th.is_alive()for th in threads): raise RuntimeError("container output not closed")
        if failed:raise failed[0]
        return subprocess.CompletedProcess(cmd,proc.returncode,*(b"".join(buf)[-limit:]for buf in buffers))
