"""Ephemeral integration fixture. Only the public client key enters stdin."""
from pathlib import Path
import json,os,re,subprocess,sys

os.umask(0o077)
raw=sys.stdin.buffer.readline(1024).decode("ascii").strip().split()
if len(raw)<2 or raw[0]!="ssh-ed25519" or not re.fullmatch("[A-Za-z0-9+/=]{60,130}",raw[1]):
    raise ValueError("expected ephemeral client key")
d=Path("/run/sshd")
d.mkdir(exist_ok=True)
d.chmod(0o755)
subprocess.run(["ssh-keygen","-C","fixture","-t","ed25519","-N","","-q","-f","/run/key"],check=True)
auth=Path("/run/fixture_key.pub")
auth.write_text(" ".join(raw[:2])+"\n")
auth.chmod(0o644)
Path("/run/server.conf").write_text("""Port 2222
ListenAddress 0.0.0.0
HostKey /run/key
PidFile /run/sshd.pid
UsePAM no
UseDNS no
AuthenticationMethods publickey
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin no
AllowUsers project
AuthorizedKeysFile /run/fixture_key.pub
PermitEmptyPasswords no
AllowAgentForwarding no
AllowTcpForwarding local
PermitOpen 127.0.0.1:17531
X11Forwarding no
PermitTunnel no
AllowStreamLocalForwarding no
PermitTTY no
MaxSessions 4
""")
print(json.dumps({"key":Path("/run/key.pub").read_text().strip()}),flush=True)
os.execv("/usr/sbin/sshd",["/usr/sbin/sshd","-e","-D","-f","/run/server.conf"])
