using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class VictoryBenchMemory
{
    [StructLayout(LayoutKind.Sequential)]
    private struct PerformanceInfo
    {
        public uint Size;
        public UIntPtr CommitTotal, CommitLimit, CommitPeak, PhysicalTotal,
            PhysicalAvailable, SystemCache, KernelTotal, KernelPaged, KernelNonpaged, PageSize;
        public uint HandleCount, ProcessCount, ThreadCount;
    }

    [DllImport("psapi.dll", SetLastError = true)]
    private static extern bool GetPerformanceInfo(out PerformanceInfo info, uint size);

    public static ulong[] Read()
    {
        PerformanceInfo info;
        if (!GetPerformanceInfo(out info, (uint)Marshal.SizeOf(typeof(PerformanceInfo))))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        ulong page = info.PageSize.ToUInt64();
        return new ulong[] { info.CommitTotal.ToUInt64() * page,
            info.CommitLimit.ToUInt64() * page, info.PhysicalAvailable.ToUInt64() * page };
    }
}
