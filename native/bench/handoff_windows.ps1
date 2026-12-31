# Run over SSH in session zero. Use cmd's native anonymous pipe without a
# PowerShell object or text adapter between the two child processes.
$ErrorActionPreference = 'Stop'
if ((Get-Process -Id $PID).SessionId -ne 0) { throw "Requires session zero" }
$dir = New-Item -Type Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid()))
Push-Location $dir
try {
Add-Type -OutputAssembly "$dir\probe.exe" -OutputType ConsoleApplication -TypeDefinition @'
using System;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Runtime.InteropServices;
using System.IO.MemoryMappedFiles;

class Probe {
    [DllImport("kernel32.dll")] static extern IntPtr GetStdHandle(int which);
    [DllImport("kernel32.dll")] static extern uint GetFileType(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError=true)]
    static extern bool GetFileInformationByHandleEx(IntPtr h, int kind, byte[] data, int size);
    [DllImport("ntdll.dll")]
    static extern int NtQueryInformationFile(IntPtr h, IntPtr[] status, out long index, int len, int kind);
    static int Main(string[] args) {
        bool writer = args[0] == "write";
        IntPtr pipe = GetStdHandle(writer ? -11 : -10);
        byte[] data = new byte[2048];
        if (GetFileType(pipe) != 3 || !GetFileInformationByHandleEx(pipe, 2, data, data.Length)) {
            Console.Error.WriteLine("No name: " + Marshal.GetLastWin32Error());
            return 1;
        }
        string id = Encoding.Unicode.GetString(data, 4, BitConverter.ToInt32(data, 0));
        Console.Error.WriteLine(args[0] + " " + id);
        if (String.IsNullOrEmpty(id)) {
            long index;
            int status = NtQueryInformationFile(pipe, new IntPtr[2], out index, 8, 6);
            Console.Error.WriteLine("index " + index + " status " + status);
            if (status != 0 || index == 0) return 2;
            id = index.ToString();
        }
        string channel = "recs-test-" + id.Replace('\\','-');
        if (writer) {
            using (var s = new NamedPipeClientStream(".", channel, PipeDirection.InOut)) {
                s.Connect(2000);
                s.WriteByte(1);
                if (s.ReadByte() != 2) return 3;
                using (var map = MemoryMappedFile.CreateNew(channel + "-slot", 4096))
                using (var view = map.CreateViewAccessor()) {
                    view.Write(0, 125);
                    s.WriteByte(3);
                    if (s.ReadByte() != 4) return 8;
                }
            }
            Console.WriteLine("ordinary");
        } else {
            using (var s = new NamedPipeServerStream(channel, PipeDirection.InOut, 1,
                       PipeTransmissionMode.Byte, PipeOptions.Asynchronous)) {
                var pending = s.BeginWaitForConnection(null, null);
                if (!pending.AsyncWaitHandle.WaitOne(3000)) return 4;
                s.EndWaitForConnection(pending);
                if (s.ReadByte() != 1) return 5;
                s.WriteByte(2);
                if (s.ReadByte() != 3) return 6;
                using (var map = MemoryMappedFile.OpenExisting(channel + "-slot", MemoryMappedFileRights.Read))
                using (var view = map.CreateViewAccessor(0, 4096, MemoryMappedFileAccess.Read)) {
                    if (view.ReadInt32(0) != 125) return 9;
                    s.WriteByte(4);
                }
            }
            if (Console.ReadLine() != "ordinary") return 7;
            Console.WriteLine("committed, shared slot 125 and stdio clean");
        }
        return 0;
    }
}
'@
1..3 | ForEach-Object {
    cmd.exe /d /c '.\probe.exe write | .\probe.exe read'
    if ($LASTEXITCODE) { throw "Probe failed $LASTEXITCODE" }
}
} finally {
    Pop-Location
    Remove-Item -Recurse -Force $dir
}
