param(
    [string]$OutputRoot = (Join-Path $PSScriptRoot '..\evals\runs\m0-platform')
)

# Windows platform spike, independent of the product binary and model credentials.
# PowerShell 7 is required for ProcessStartInfo.ArgumentList / Environment.
$ErrorActionPreference = 'Stop'
if ($PSVersionTable.PSVersion.Major -lt 7 -or -not $IsWindows) {
    throw 'Run this probe with PowerShell 7 on Windows.'
}
$runId = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssfffZ')
$runDir = [IO.Path]::GetFullPath((Join-Path $OutputRoot $runId))
$fixtureDir = Join-Path $runDir 'fixtures-中文 空格'
[IO.Directory]::CreateDirectory($fixtureDir) | Out-Null
[IO.File]::Copy($PSCommandPath, (Join-Path $runDir 'probe-platform.ps1'), $false)
$utf8 = [Text.UTF8Encoding]::new($false)
$utf8Bom = [Text.UTF8Encoding]::new($true)
$checks = [Collections.Generic.List[object]]::new()
$started = [DateTime]::UtcNow
$shell = (Get-Process -Id $PID).Path
# Values are never written to the evidence. This is deliberately an allowlist.
$allowedEnv = @('SystemRoot', 'WINDIR', 'COMSPEC', 'PATH', 'PATHEXT', 'TEMP', 'TMP',
    'USERPROFILE', 'LOCALAPPDATA', 'APPDATA', 'NUMBER_OF_PROCESSORS', 'PROCESSOR_ARCHITECTURE')
$childEnv = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::OrdinalIgnoreCase)
foreach ($name in $allowedEnv) {
    $value = [Environment]::GetEnvironmentVariable($name)
    if ($null -ne $value) { $childEnv[$name] = $value }
}
function Add-Check([string]$Name, [string]$Status, $Evidence) {
    $checks.Add([ordered]@{ name = $Name; status = $Status; evidence = $Evidence })
}
function Invoke-Isolated([string]$Program, [string[]]$Arguments, [string]$Cwd = $fixtureDir) {
    $psi = [Diagnostics.ProcessStartInfo]::new($Program)
    $psi.WorkingDirectory = $Cwd
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = $utf8
    $psi.StandardErrorEncoding = $utf8
    $psi.Environment.Clear()
    foreach ($entry in $childEnv.GetEnumerator()) { $psi.Environment[$entry.Key] = $entry.Value }
    foreach ($argument in $Arguments) { $psi.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $psi
    try {
        [void]$process.Start()
        $out = $process.StandardOutput.ReadToEndAsync()
        $err = $process.StandardError.ReadToEndAsync()
        if (-not $process.WaitForExit(15000)) {
            $process.Kill($true)
            throw "Probe process timed out: $Program"
        }
        return [ordered]@{ exit_code = $process.ExitCode; stdout = $out.GetAwaiter().GetResult(); stderr = $err.GetAwaiter().GetResult() }
    } finally { $process.Dispose() }
}

$os = Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber, OSArchitecture
$inventory = [ordered]@{}
foreach ($name in @('cargo', 'rustc', 'rustup', 'git', 'cl', 'link', 'cmake', 'ninja', 'python', 'pwsh', 'powershell', 'wsl')) {
    $command = Get-Command $name -ErrorAction SilentlyContinue | Select-Object -First 1
    $inventory[$name] = if ($command) { $command.Source } else { $null }
}
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vc = if (Test-Path -LiteralPath $vswhere) {
    @(& $vswhere -all -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath)
} else { @() }
$toolsets = @($vc | ForEach-Object {
    $toolsetRoot = Join-Path $_ 'VC\Tools\MSVC'
    if (Test-Path -LiteralPath $toolsetRoot) {
        Get-ChildItem -LiteralPath $toolsetRoot -Directory | ForEach-Object {
            [ordered]@{ version = $_.Name; cl_x64 = Test-Path -LiteralPath (Join-Path $_.FullName 'bin\Hostx64\x64\cl.exe'); link_x64 = Test-Path -LiteralPath (Join-Path $_.FullName 'bin\Hostx64\x64\link.exe') }
        }
    }
})
$sdkRoot = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\Lib'
$sdkVersions = if (Test-Path -LiteralPath $sdkRoot) { @(Get-ChildItem -LiteralPath $sdkRoot -Directory | Select-Object -ExpandProperty Name) } else { @() }
Add-Check 'build_inventory' 'observed' ([ordered]@{
    commands = $inventory; vc_installations = $vc; msvc_toolsets = $toolsets; windows_sdk_versions = $sdkVersions
    user_cargo_exists = Test-Path -LiteralPath (Join-Path $env:USERPROFILE '.cargo')
    user_rustup_exists = Test-Path -LiteralPath (Join-Path $env:USERPROFILE '.rustup')
    note = 'PATH visibility and installed files only; compilation is a separate check.'
})

$echoScript = @'
param([string]$First, [string]$Second)
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$OutputEncoding = [Text.UTF8Encoding]::new($false)
[ordered]@{
    text = '中文输出'; cwd = (Get-Location).Path; first = $First; second = $Second
    sentinel_visible = $null -ne [Environment]::GetEnvironmentVariable('CODEAGENT_PROBE_SECRET')
    environment_names = @([Environment]::GetEnvironmentVariables().Keys | Sort-Object)
} | ConvertTo-Json -Compress
'@
$echoPath = Join-Path $fixtureDir 'echo-中文.ps1'
[IO.File]::WriteAllText($echoPath, $echoScript, $utf8Bom)
$previousSentinel = [Environment]::GetEnvironmentVariable('CODEAGENT_PROBE_SECRET')
try {
    [Environment]::SetEnvironmentVariable('CODEAGENT_PROBE_SECRET', 'fake-test-secret-do-not-propagate')
    foreach ($targetShell in @($shell, (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'))) {
        $result = Invoke-Isolated $targetShell @('-NoLogo', '-NoProfile', '-NonInteractive', '-File', $echoPath, '空 格', 'quote"test')
        $invocation = 'File + explicit argv'
        if ($result.exit_code -ne 0 -and $result.stderr -match 'UnauthorizedAccess') {
            Add-Check ('script_execution_policy_' + [IO.Path]::GetFileName($targetShell)) 'blocked' ([ordered]@{ shell = $targetShell; exit_code = $result.exit_code; error_id = 'UnauthorizedAccess'; policy_changed = $false; note = 'File invocation was rejected by the existing execution policy. Test inline command separately; do not change machine or process policy.' })
            $inline = '& {' + $echoScript + "`n} '空 格' 'quote`"test'"
            $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($inline))
            $result = Invoke-Isolated $targetShell @('-NoLogo', '-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded)
            $invocation = 'UTF-16LE encoded inline command; file execution remains blocked'
        }
        $parsed = $result.stdout | ConvertFrom-Json
        $ok = $result.exit_code -eq 0 -and $parsed.text -eq '中文输出' -and $parsed.first -eq '空 格' -and $parsed.second -eq 'quote"test' -and -not $parsed.sentinel_visible
        Add-Check ('unicode_arguments_env_' + [IO.Path]::GetFileName($targetShell)) $(if ($ok) { 'pass' } else { 'fail' }) ([ordered]@{ shell = $targetShell; invocation = $invocation; child = $parsed; exit_code = $result.exit_code; stderr = $result.stderr })
    }
} finally { [Environment]::SetEnvironmentVariable('CODEAGENT_PROBE_SECRET', $previousSentinel) }

# P/Invoke fixtures exercise APIs on this host, without installing a sandbox or service.
$native = @'
using System;
using System.IO;
using System.Text;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class CodeAgentPlatformProbe {
  [StructLayout(LayoutKind.Sequential)] struct STARTUPINFO {
    public int cb; public IntPtr lpReserved,lpDesktop,lpTitle; public int x,y,xSize,ySize,xChars,yChars,fill,flags; public short show,reserved; public IntPtr reserved2,inHandle,outHandle,errHandle;
  }
  [StructLayout(LayoutKind.Sequential)] struct STARTUPINFOEX { public STARTUPINFO si; public IntPtr attributes; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr process,thread; public uint pid,tid; }
  [StructLayout(LayoutKind.Sequential)] struct BASICLIMIT { public long perProcess,perJob; public uint flags; public UIntPtr minWorking,maxWorking; public uint active; public UIntPtr affinity; public uint priority,scheduling; }
  [StructLayout(LayoutKind.Sequential)] struct IOCOUNTERS { public ulong readOps,writeOps,otherOps,readBytes,writeBytes,otherBytes; }
  [StructLayout(LayoutKind.Sequential)] struct EXTLIMIT { public BASICLIMIT basic; public IOCOUNTERS io; public UIntPtr processMem,jobMem,peakProcessMem,peakJobMem; }
  [StructLayout(LayoutKind.Sequential)] struct COORD { public short x,y; public COORD(short x,short y) { this.x=x; this.y=y; } }
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern IntPtr CreateJobObject(IntPtr sa,string name);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job,int cls,ref EXTLIMIT info,uint length);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job,IntPtr process);
  [DllImport("kernel32.dll",CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcess(string app,StringBuilder cmd,IntPtr pa,IntPtr ta,bool inherit,uint flags,IntPtr env,string cwd,ref STARTUPINFOEX si,out PI pi);
  [DllImport("kernel32.dll",SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
  [DllImport("kernel32.dll",SetLastError=true)] static extern uint WaitForSingleObject(IntPtr handle,uint timeout);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool CloseHandle(IntPtr handle);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool TerminateProcess(IntPtr handle,uint code);
  [DllImport("kernel32.dll",SetLastError=true)] static extern IntPtr OpenProcess(uint access,bool inherit,uint pid);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool CreatePipe(out IntPtr read,out IntPtr write,IntPtr sa,int size);
  [DllImport("kernel32.dll")] static extern int CreatePseudoConsole(COORD size,IntPtr input,IntPtr output,uint flags,out IntPtr pc);
  [DllImport("kernel32.dll")] static extern void ClosePseudoConsole(IntPtr pc);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool InitializeProcThreadAttributeList(IntPtr list,int count,uint flags,ref IntPtr size);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool UpdateProcThreadAttribute(IntPtr list,uint flags,IntPtr attribute,IntPtr value,IntPtr size,IntPtr prev,IntPtr returnSize);
  [DllImport("kernel32.dll")] static extern void DeleteProcThreadAttributeList(IntPtr list);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool ReadFile(IntPtr file,byte[] buffer,uint count,out uint read,IntPtr overlapped);
  [DllImport("kernel32.dll",SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process,out uint code);
  static void Require(bool value,string operation) { if(!value) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error(),operation); }
  static IntPtr Env(Dictionary<string,string> env) { return Marshal.StringToHGlobalUni(string.Join("\0",env.OrderBy(p=>p.Key,StringComparer.OrdinalIgnoreCase).Select(p=>p.Key+"="+p.Value))+"\0\0"); }
  public static object JobTree(string app,string command,string cwd,Dictionary<string,string> environment) {
    IntPtr job=IntPtr.Zero,env=IntPtr.Zero; PI pi=new PI(); var handles=new List<IntPtr>(); var pids=new List<uint>();
    try {
      job=CreateJobObject(IntPtr.Zero,null); Require(job!=IntPtr.Zero,"CreateJobObject");
      var info=new EXTLIMIT(); info.basic.flags=0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
      Require(SetInformationJobObject(job,9,ref info,(uint)Marshal.SizeOf<EXTLIMIT>()),"SetInformationJobObject");
      env=Env(environment); var si=new STARTUPINFOEX(); si.si.cb=Marshal.SizeOf<STARTUPINFO>();
      Require(CreateProcess(app,new StringBuilder(command),IntPtr.Zero,IntPtr.Zero,false,0x00000404,env,cwd,ref si,out pi),"CreateProcess suspended");
      Require(AssignProcessToJobObject(job,pi.process),"AssignProcessToJobObject before resume");
      Require(ResumeThread(pi.thread)!=0xffffffff,"ResumeThread");
      var deadline=DateTime.UtcNow.AddSeconds(15);
      while(Directory.GetFiles(cwd,"pid-*.txt").Length<3 && DateTime.UtcNow<deadline) Thread.Sleep(50);
      foreach(var path in Directory.GetFiles(cwd,"pid-*.txt")) { uint pid=uint.Parse(File.ReadAllText(path).Trim()); var h=OpenProcess(0x00100001,false,pid); Require(h!=IntPtr.Zero,"OpenProcess identity handle"); pids.Add(pid); handles.Add(h); }
      if(handles.Count!=3) throw new Exception("Expected root, child and grandchild readiness; got "+handles.Count);
      CloseHandle(job); job=IntPtr.Zero;
      bool[] exited=handles.Select(h=>WaitForSingleObject(h,5000)==0).ToArray();
      return new { pass=exited.All(x=>x), process_count=handles.Count, pids=pids.ToArray(), exited=exited, creation="suspended -> assign job -> resume", close_policy="KILL_ON_JOB_CLOSE", identity="held process handles; no PID-only cleanup" };
    } finally {
      if(job!=IntPtr.Zero) CloseHandle(job);
      foreach(var h in handles) { if(WaitForSingleObject(h,0)!=0) TerminateProcess(h,1); CloseHandle(h); }
      if(pi.process!=IntPtr.Zero) { if(WaitForSingleObject(pi.process,0)!=0) TerminateProcess(pi.process,1); CloseHandle(pi.process); }
      if(pi.thread!=IntPtr.Zero) CloseHandle(pi.thread);
      if(env!=IntPtr.Zero) Marshal.FreeHGlobal(env);
    }
  }
  public static object ConPty(string app,string command,string cwd,Dictionary<string,string> environment) {
    IntPtr inputRead=IntPtr.Zero,inputWrite=IntPtr.Zero,outputRead=IntPtr.Zero,outputWrite=IntPtr.Zero,pc=IntPtr.Zero,list=IntPtr.Zero,env=IntPtr.Zero; PI pi=new PI(); Task<byte[]> reader=null;
    try {
      Require(CreatePipe(out inputRead,out inputWrite,IntPtr.Zero,0),"CreatePipe input");
      Require(CreatePipe(out outputRead,out outputWrite,IntPtr.Zero,0),"CreatePipe output");
      int hr=CreatePseudoConsole(new COORD(100,30),inputRead,outputWrite,0,out pc); if(hr!=0) Marshal.ThrowExceptionForHR(hr);
      CloseHandle(inputRead); inputRead=IntPtr.Zero; CloseHandle(outputWrite); outputWrite=IntPtr.Zero;
      IntPtr size=IntPtr.Zero; InitializeProcThreadAttributeList(IntPtr.Zero,1,0,ref size); list=Marshal.AllocHGlobal(size);
      Require(InitializeProcThreadAttributeList(list,1,0,ref size),"InitializeProcThreadAttributeList");
      Require(UpdateProcThreadAttribute(list,0,(IntPtr)0x00020016,pc,(IntPtr)IntPtr.Size,IntPtr.Zero,IntPtr.Zero),"UpdateProcThreadAttribute pseudoconsole");
      var si=new STARTUPINFOEX(); si.si.cb=Marshal.SizeOf<STARTUPINFOEX>(); si.attributes=list;
      // Prevent redirected host standard handles being duplicated into the PTY child.
      // See microsoft/terminal discussion 15814. Null handles are remade for ConPTY.
      si.si.flags=0x100; // STARTF_USESTDHANDLES
      env=Env(environment);
      Require(CreateProcess(app,new StringBuilder(command),IntPtr.Zero,IntPtr.Zero,false,0x00080400,env,cwd,ref si,out pi),"CreateProcess ConPTY");
      IntPtr output=outputRead;
      reader=Task.Run(()=>{ using(var stream=new MemoryStream()) { byte[] buffer=new byte[4096]; uint n; while(ReadFile(output,buffer,(uint)buffer.Length,out n,IntPtr.Zero) && n>0) stream.Write(buffer,0,(int)n); return stream.ToArray(); } });
      bool completed=WaitForSingleObject(pi.process,15000)==0; if(!completed) TerminateProcess(pi.process,1);
      uint code; GetExitCodeProcess(pi.process,out code);
      ClosePseudoConsole(pc); pc=IntPtr.Zero;
      bool drained=reader.Wait(5000); byte[] bytes=drained?reader.Result:Array.Empty<byte>(); string text=Encoding.UTF8.GetString(bytes);
      return new { pass=completed && drained && code==0 && text.Contains("CONPTY_OK") && text.Contains("中文终端"), exit_code=code, process_completed=completed, output_drained=drained, utf8_output=text, output_hex=Convert.ToHexString(bytes), note="stdout capture only; resize, input, timeout and product integration remain separate" };
    } finally {
      if(pi.process!=IntPtr.Zero) { if(WaitForSingleObject(pi.process,0)!=0) TerminateProcess(pi.process,1); CloseHandle(pi.process); }
      if(pi.thread!=IntPtr.Zero) CloseHandle(pi.thread);
      if(pc!=IntPtr.Zero) ClosePseudoConsole(pc);
      if(list!=IntPtr.Zero) { DeleteProcThreadAttributeList(list); Marshal.FreeHGlobal(list); }
      foreach(var h in new[]{inputRead,inputWrite,outputRead,outputWrite}) if(h!=IntPtr.Zero) CloseHandle(h);
      if(env!=IntPtr.Zero) Marshal.FreeHGlobal(env);
    }
  }
}
'@
if (-not ('CodeAgentPlatformProbe' -as [type])) { Add-Type -TypeDefinition $native -Language CSharp }

$treeScript = @'
param([int]$Depth = 2)
$ErrorActionPreference = 'Stop'
if ($Depth -gt 0) {
    $psi = [Diagnostics.ProcessStartInfo]::new((Get-Process -Id $PID).Path)
    $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
    foreach ($a in @('-NoLogo','-NoProfile','-NonInteractive','-File',$PSCommandPath,'-Depth',($Depth-1).ToString())) { $psi.ArgumentList.Add($a) }
    $child = [Diagnostics.Process]::Start($psi)
    $child.Dispose()
}
[IO.File]::WriteAllText((Join-Path (Get-Location).Path "pid-$Depth.txt"), $PID.ToString())
Start-Sleep -Seconds 60
'@
$treePath = Join-Path $fixtureDir 'tree.ps1'
[IO.File]::WriteAllText($treePath, $treeScript, $utf8Bom)
try {
    $tree = [CodeAgentPlatformProbe]::JobTree($shell, ('"' + $shell + '" -NoLogo -NoProfile -NonInteractive -File "' + $treePath + '"'), $fixtureDir, $childEnv)
    Add-Check 'job_object_root_child_grandchild' $(if ($tree.pass) { 'pass' } else { 'fail' }) $tree
} catch { Add-Check 'job_object_root_child_grandchild' 'fail' $_.Exception.ToString() }

$ptyScript = "[Console]::OutputEncoding=[Text.UTF8Encoding]::new(`$false); Write-Output 'CONPTY_OK 中文终端'"
$ptyEncoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($ptyScript))
try {
    $pty = [CodeAgentPlatformProbe]::ConPty($shell, ('"' + $shell + '" -NoLogo -NoProfile -NonInteractive -EncodedCommand ' + $ptyEncoded), $fixtureDir, $childEnv)
    Add-Check 'conpty_utf8_output' $(if ($pty.pass) { 'pass' } else { 'fail' }) $pty
} catch { Add-Check 'conpty_utf8_output' 'fail' $_.Exception.ToString() }

Add-Check 'filesystem_network_sandbox' 'not_tested' ([ordered]@{
    reason = 'No product Windows sandbox backend has been built/configured in this probe. Job Objects are process lifecycle controls, not filesystem/network isolation.'
    required_behavior = 'sandbox.required=true must fail closed until a backend passes read/write/network escape tests; do not infer support from OS edition or API presence.'
})
$report = [ordered]@{
    schema_version = 1; run_id = $runId; suite_id = 'm0-windows-platform'; date_utc = $started.ToString('o')
    duration_ms = [math]::Round(([DateTime]::UtcNow - $started).TotalMilliseconds)
    os = $os; powershell = $PSVersionTable.PSVersion.ToString(); shell = $shell
    probe_sha256 = (Get-FileHash -LiteralPath $PSCommandPath -Algorithm SHA256).Hash.ToLowerInvariant()
    product_binary_tested = $false; model_calls = 0; provider_credentials_read = $false
    inherited_environment_allowlist = $allowedEnv; checks = $checks.ToArray()
}
$upstreamLock = Join-Path $PSScriptRoot '..\upstream.lock.json'
if (Test-Path -LiteralPath $upstreamLock) {
    $report.upstream_lock_sha256 = (Get-FileHash -LiteralPath $upstreamLock -Algorithm SHA256).Hash.ToLowerInvariant()
    $report.upstream_commit = (Get-Content -Raw -LiteralPath $upstreamLock | ConvertFrom-Json).commit
}
$reportPath = Join-Path $runDir 'result.json'
[IO.File]::WriteAllText($reportPath, ($report | ConvertTo-Json -Depth 12), $utf8)
[ordered]@{ run_id = $runId; report = $reportPath; checks = @($checks | ForEach-Object { [ordered]@{ name = $_.name; status = $_.status } }) } | ConvertTo-Json -Depth 5
if (@($checks | Where-Object status -EQ 'fail').Count -gt 0) { exit 1 }
