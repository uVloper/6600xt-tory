using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;

public sealed class VictoryThreadCpu : IDisposable
{
    private const uint Query = 0x0840;
    private const uint SetName = 0x0400;
    private const int StartAddress = 9;

    [DllImport("kernel32.dll")] private static extern IntPtr OpenThread(uint rights, bool inherit, uint id);
    [DllImport("kernel32.dll")] private static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] private static extern uint GetProcessIdOfThread(IntPtr thread);
    [DllImport("kernel32.dll")] private static extern IntPtr LocalFree(IntPtr address);
    [DllImport("kernel32.dll")] private static extern int GetThreadDescription(IntPtr thread, out IntPtr name);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern int SetThreadDescription(IntPtr thread, string name);
    [DllImport("kernel32.dll")] private static extern bool GetThreadTimes(IntPtr thread, out long birth, out long exit, out long kernel, out long user);
    [DllImport("ntdll.dll")] private static extern int NtQueryInformationThread(IntPtr thread, int kind, out IntPtr start, uint size, IntPtr returned);

    private readonly Dictionary<uint, Entry> active = new Dictionary<uint, Entry>();
    private readonly Process process;
    private readonly StreamWriter output;
    private readonly bool nameUnnamed;
    private bool closed;
    private sealed class Entry {
        public IntPtr Handle, Start;
        public long Birth;
        public string Description, Module;
    }

    public VictoryThreadCpu(Process process, string file, bool nameUnnamed)
    {
        this.process = process;
        this.nameUnnamed = nameUnnamed;
        output = new StreamWriter(new FileStream(file, FileMode.CreateNew, FileAccess.Write, FileShare.Read));
        output.AutoFlush = true;
        output.WriteLine("qpc,thread_id,created_filetime,description,start_module,start_address,user_100ns,kernel_100ns,exited");
    }

    private static string Quote(string value) {
        return "\"" + value.Replace("\"", "\"\"").Replace("\r", " ").Replace("\n", " ") + "\"";
    }

    private static string Description(IntPtr handle)
    {
        IntPtr value;
        if (GetThreadDescription(handle, out value) < 0 || value == IntPtr.Zero) return "";
        try { return Marshal.PtrToStringUni(value) ?? ""; }
        finally { LocalFree(value); }
    }

    private string Module(IntPtr address)
    {
        long at = address.ToInt64();
        try {
            foreach (ProcessModule module in process.Modules) {
                long start = module.BaseAddress.ToInt64();
                if (start <= at && at - start < module.ModuleMemorySize) return module.ModuleName;
            }
        } catch (InvalidOperationException) { }
          catch (System.ComponentModel.Win32Exception) { }
        return "";
    }

    private void Add(uint id)
    {
        IntPtr handle = OpenThread(Query | (nameUnnamed ? SetName : 0), false, id);
        bool canName = handle != IntPtr.Zero && nameUnnamed;
        if (handle == IntPtr.Zero && nameUnnamed) handle = OpenThread(Query, false, id);
        if (handle == IntPtr.Zero) return;
        if (GetProcessIdOfThread(handle) != (uint)process.Id) {
            CloseHandle(handle);
            return;
        }
        long birth, exit, kernel, user;
        if (!GetThreadTimes(handle, out birth, out exit, out kernel, out user)) {
            CloseHandle(handle);
            return;
        }
        IntPtr start;
        if (NtQueryInformationThread(handle, StartAddress, out start, (uint)IntPtr.Size, IntPtr.Zero) != 0)
            start = IntPtr.Zero;
        string module = Module(start);
        string description = Description(handle);
        if (canName && String.IsNullOrWhiteSpace(description)) {
            string label = module.Length == 0 ? "unnamed-" + id : module + "-thread-" + id;
            if (SetThreadDescription(handle, label) >= 0) description = label;
        }
        active.Add(id, new Entry { Handle = handle, Birth = birth, Start = start,
                                   Module = module, Description = description });
    }

    public void Sample()
    {
        process.Refresh();
        if (!process.HasExited) {
            try {
                foreach (ProcessThread thread in process.Threads)
                    if (!active.ContainsKey((uint)thread.Id)) Add((uint)thread.Id);
            } catch (InvalidOperationException) { }
              catch (System.ComponentModel.Win32Exception) { }
        }
        long at = Stopwatch.GetTimestamp();
        try {
            output.WriteLine(String.Format(CultureInfo.InvariantCulture, "{0},0,0,\"process\",\"victory.exe\",0x0,{1},{2},0",
                at, process.UserProcessorTime.Ticks, process.PrivilegedProcessorTime.Ticks));
        } catch (InvalidOperationException) { }
          catch (System.ComponentModel.Win32Exception) { }
        var ended = new List<uint>();
        foreach (var pair in active) {
            var e = pair.Value;
            long birth, exit, kernel, user;
            if (!GetThreadTimes(e.Handle, out birth, out exit, out kernel, out user)) continue;
            string actual = Description(e.Handle);
            if (actual.Length != 0) e.Description = actual;
            output.WriteLine(String.Format(CultureInfo.InvariantCulture, "{0},{1},{2},{3},{4},0x{5:x},{6},{7},{8}",
                at, pair.Key, e.Birth, Quote(e.Description), Quote(e.Module), e.Start.ToInt64(), user, kernel, exit != 0 ? 1 : 0));
            if (exit != 0) ended.Add(pair.Key);
        }
        foreach (uint id in ended) {
            CloseHandle(active[id].Handle);
            active.Remove(id);
        }
    }

    public void Dispose()
    {
        if (closed) return;
        closed = true;
        foreach (var e in active.Values) CloseHandle(e.Handle);
        active.Clear();
        output.Dispose();
    }
}
